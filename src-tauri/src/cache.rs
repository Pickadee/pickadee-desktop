//! A small read-ahead cache (spec §8.3): values by key, most recently used first, loaded on
//! demand or ahead of time by background workers. A key a worker is already loading is waited
//! for, never loaded twice; while the photo on screen loads, workers don't start new loads.
//! Moving through photos (fast-events stage A §5.3): workers start nothing until the read-ahead
//! has stayed the same for `settle`, so a held arrow key starts no read; and a load whose key is
//! no longer wanted (`want`) is told so through the `keep_going` its loader gets, and returns
//! `Stopped`, which is never cached. A load for the screen (`get`) is wanted unless a `want` made
//! after it was asked for leaves its key out: the page's request can come before the `want` that
//! names it. A loader that panics leaves nothing behind: its key is no longer loading, and the
//! screen no longer counted.
//! A memory budget (plan 2026-12-15-raw-read-ahead): with `budget`, values are weighed and kept
//! within it. The last `want` ranks its keys, most urgent first; room is made from keys no longer
//! wanted (least recently used first), then from the least urgent. Workers stop reading ahead once
//! the next key would only push out a more urgent one.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

type Loader<K, V> = Arc<dyn Fn(&K, &dyn Fn() -> bool) -> anyhow::Result<V> + Send + Sync>;
type Shared<K, V> = Arc<(Mutex<State<K, V>>, Condvar)>;
type Weigh<V> = Arc<dyn Fn(&V) -> u64 + Send + Sync>;

thread_local! {
    static AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether this thread is a cache's read-ahead worker: a loader tells the screen's loads from them.
pub fn reading_ahead() -> bool {
    AHEAD.with(std::cell::Cell::get)
}

/// A load stopped because its key was no longer wanted: not cached, and no failure of the photo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped: the photo is no longer wanted")
    }
}

impl std::error::Error for Stopped {}

struct State<K, V> {
    /// Most recently used first, each with its weight.
    entries: VecDeque<(K, Arc<V>, u64)>,
    queue: VecDeque<K>,
    loading: HashSet<K>,
    capacity: usize,
    /// At most this much in weight, and how a value is weighed; None: only `capacity` counts.
    budget: Option<(u64, Weigh<V>)>,
    /// The weight of `entries`.
    used: u64,
    /// `get`s loading inline or waiting for a worker's load (the photo on screen); workers start
    /// nothing while any runs.
    foreground: usize,
    /// The keys still wanted, as the last `want` said, each with its rank (0 most urgent); None
    /// until then (every load goes on).
    wanted: Option<HashMap<K, usize>>,
    /// How many `want`s there have been: a `get` stops only for one made after it was asked for.
    wants: u64,
    /// How long the read-ahead must stay the same before workers start on it.
    settle: Duration,
    /// Workers start no load before this: the last `prefetch` plus `settle`.
    settled_at: Instant,
}

pub struct Cache<K, V> {
    shared: Shared<K, V>,
    loader: Loader<K, V>,
}

impl<K, V> Cache<K, V>
where
    K: Clone + Eq + Hash + Send + 'static,
    V: Send + Sync + 'static,
{
    /// A cache of `capacity` values with `workers` background loaders. A loader gets its key and
    /// `keep_going`: false once the key is no longer wanted, when a long load should stop.
    pub fn new(
        capacity: usize,
        workers: usize,
        loader: impl Fn(&K, &dyn Fn() -> bool) -> anyhow::Result<V> + Send + Sync + 'static,
    ) -> Self {
        let state = State {
            entries: VecDeque::new(),
            queue: VecDeque::new(),
            loading: HashSet::new(),
            capacity,
            budget: None,
            used: 0,
            foreground: 0,
            wanted: None,
            wants: 0,
            settle: Duration::ZERO,
            settled_at: Instant::now(),
        };
        let cache = Self { shared: Arc::new((Mutex::new(state), Condvar::new())), loader: Arc::new(loader) };
        for _ in 0..workers {
            let shared = Arc::clone(&cache.shared);
            let loader = Arc::clone(&cache.loader);
            std::thread::spawn(move || worker(shared, loader));
        }
        cache
    }

    /// Keeps values within `bytes` as `weigh` weighs them (and within the count given to `new`).
    pub fn budget(self, bytes: u64, weigh: impl Fn(&V) -> u64 + Send + Sync + 'static) -> Self {
        self.shared.0.lock().unwrap().budget = Some((bytes, Arc::new(weigh)));
        self
    }

    /// Workers wait until the read-ahead has stayed the same for `settle` (raws: `state::SETTLE`).
    pub fn settle(self, settle: Duration) -> Self {
        self.shared.0.lock().unwrap().settle = settle;
        self
    }

    /// The value for `key`: from memory, from a worker already loading it, or loaded now. The
    /// screen is counted (`reading_for_screen`) while it waits or loads. The load stops (`Stopped`,
    /// not cached: a later `get` reads afresh) only if a `want` made after this `get` began leaves
    /// `key` out.
    pub fn get(&self, key: &K) -> anyhow::Result<Arc<V>> {
        let (lock, cond) = &*self.shared;
        // Before `s`, so it is dropped after it, on every way out (a panicking loader too).
        let mut load = Load::start(&self.shared, true);
        let asked = load.wants;
        let mut s = lock.lock().unwrap();
        loop {
            if let Some(v) = hit(&mut s, key) {
                return Ok(v);
            }
            if !s.loading.contains(key) {
                break;
            }
            s = cond.wait(s).unwrap();
        }
        s.queue.retain(|k| k != key);
        s.loading.insert(key.clone());
        load.key = Some(key.clone());
        drop(s);
        let keep_going = || screen_wants(&self.shared, key, asked);
        let result = (self.loader)(key, &keep_going);
        let mut s = lock.lock().unwrap();
        s.loading.remove(key);
        load.key = None;
        result.map(|v| {
            let v = Arc::new(v);
            insert(&mut s, key.clone(), Arc::clone(&v), true);
            v
        })
    }

    /// Replaces the read-ahead queue with `keys`, most urgent first; cached keys are skipped. A key
    /// still loading stays queued (a worker skips it if that load keeps it), so one wanted again
    /// just as its load stops is read afresh. Workers start on it once it has stayed the same for
    /// `settle`.
    pub fn prefetch(&self, keys: Vec<K>) {
        let (lock, cond) = &*self.shared;
        let mut s = lock.lock().unwrap();
        let fresh: VecDeque<K> = keys.into_iter().filter(|k| !s.entries.iter().any(|(e, ..)| e == k)).collect();
        s.queue = fresh;
        s.settled_at = Instant::now() + s.settle;
        cond.notify_all();
    }

    /// The keys still wanted, most urgent first: the photo on screen, then the read-ahead's. A load
    /// of any other key is told to stop, but a `get` asked for before this `want`.
    pub fn want(&self, keys: impl IntoIterator<Item = K>) {
        let (lock, cond) = &*self.shared;
        let mut s = lock.lock().unwrap();
        let mut ranks = HashMap::new();
        for k in keys {
            let next = ranks.len();
            ranks.entry(k).or_insert(next);
        }
        s.wanted = Some(ranks);
        s.wants += 1;
        drop(s);
        cond.notify_all();
    }

    pub fn contains(&self, key: &K) -> bool {
        self.shared.0.lock().unwrap().entries.iter().any(|(k, ..)| k == key)
    }

    /// A load is running or queued: the raws' filler (packs/raws.rs) waits meanwhile.
    pub fn busy(&self) -> bool {
        let s = self.shared.0.lock().unwrap();
        !s.loading.is_empty() || !s.queue.is_empty()
    }

    /// The weight held now, and how many values.
    #[cfg(test)]
    pub fn held(&self) -> (u64, usize) {
        let s = self.shared.0.lock().unwrap();
        (s.used, s.entries.len())
    }

    /// A load for the screen (`get`) is running or waited for: the engine waits meanwhile
    /// (engine.rs).
    pub fn reading_for_screen(&self) -> bool {
        self.shared.0.lock().unwrap().foreground > 0
    }
}

/// A load under way: its key comes out of `loading`, and a `get` (`screen`) is no longer counted
/// in `foreground`, when it is dropped, however the load ends. Never dropped while the state's
/// lock is held.
struct Load<'a, K: Eq + Hash, V> {
    shared: &'a (Mutex<State<K, V>>, Condvar),
    /// The key it loads, once it has taken it.
    key: Option<K>,
    screen: bool,
    /// `State::wants` when it started.
    wants: u64,
}

impl<'a, K: Eq + Hash, V> Load<'a, K, V> {
    fn start(shared: &'a (Mutex<State<K, V>>, Condvar), screen: bool) -> Self {
        let mut s = shared.0.lock().unwrap();
        if screen {
            s.foreground += 1;
        }
        Self { shared, key: None, screen, wants: s.wants }
    }
}

impl<K: Eq + Hash, V> Drop for Load<'_, K, V> {
    fn drop(&mut self) {
        // A panic elsewhere while the lock was held must not leave the cache stuck.
        let mut s = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = self.key.take() {
            s.loading.remove(&key);
        }
        if self.screen {
            s.foreground -= 1;
        }
        drop(s);
        self.shared.1.notify_all();
    }
}

/// Whether a worker's load of `key` goes on: `key` is in the last `want`, or no `want` yet.
fn still_wanted<K: Eq + Hash, V>(shared: &(Mutex<State<K, V>>, Condvar), key: &K) -> bool {
    shared.0.lock().unwrap().wanted.as_ref().is_none_or(|w| w.contains_key(key))
}

/// Whether a `get`'s load of `key`, asked for when `asked` wants had been made, goes on: no `want`
/// since, or `key` is in the last one.
fn screen_wants<K: Eq + Hash, V>(shared: &(Mutex<State<K, V>>, Condvar), key: &K, asked: u64) -> bool {
    let s = shared.0.lock().unwrap();
    s.wants == asked || s.wanted.as_ref().is_none_or(|w| w.contains_key(key))
}

fn hit<K: Eq, V>(s: &mut State<K, V>, key: &K) -> Option<Arc<V>> {
    let i = s.entries.iter().position(|(k, ..)| k == key)?;
    let entry = s.entries.remove(i)?;
    let value = Arc::clone(&entry.1);
    s.entries.push_front(entry);
    Some(value)
}

/// Which kept key goes first, the highest: one no longer wanted before any wanted one, the least
/// recently used (`age`, its place in `entries`) first; then the least urgent wanted one. Before any
/// `want`, the least recently used.
fn doom<K: Eq + Hash>(wanted: &Option<HashMap<K, usize>>, key: &K, age: usize) -> (bool, usize) {
    match wanted.as_ref().map(|w| w.get(key)) {
        None | Some(None) => (true, age),
        Some(Some(rank)) => (false, *rank),
    }
}

/// `key`'s value goes in front, then room is made: the count and the budget kept. `screen`: put
/// there by the screen's `get`, it is the last to go.
fn insert<K: Eq + Hash, V>(s: &mut State<K, V>, key: K, value: Arc<V>, screen: bool) {
    s.entries.retain(|(k, ..)| *k != key);
    let weight = s.budget.as_ref().map_or(0, |(_, weigh)| weigh(&value));
    s.entries.push_front((key, value, weight));
    s.used = s.entries.iter().map(|e| e.2).sum();
    let over = |s: &State<K, V>| s.entries.len() > s.capacity || s.budget.as_ref().is_some_and(|(b, _)| s.used > *b);
    while over(s) && s.entries.len() > 1 {
        let len = s.entries.len();
        let victim = (usize::from(screen)..len).max_by_key(|&i| doom(&s.wanted, &s.entries[i].0, i)).unwrap_or(len - 1);
        if let Some(gone) = s.entries.remove(victim) {
            s.used -= gone.2;
        }
    }
}

/// Whether a worker may read `key` now: with the count or the budget full, room must come from keys
/// less urgent than it (`want`'s rank), its weight guessed as the kept values' average.
fn room_for<K: Eq + Hash, V>(s: &State<K, V>, key: &K) -> bool {
    let Some(wanted) = &s.wanted else { return true };
    let Some(&rank) = wanted.get(key) else { return true };
    let len = s.entries.len();
    let freeable: Vec<u64> =
        s.entries.iter().filter(|e| wanted.get(&e.0).is_none_or(|r| *r > rank)).map(|e| e.2).collect();
    if len >= s.capacity && freeable.is_empty() {
        return false;
    }
    match &s.budget {
        Some((budget, _)) if len > 0 => {
            let guess = s.used / len as u64;
            guess <= budget.saturating_sub(s.used) + freeable.iter().sum::<u64>()
        }
        _ => true,
    }
}

fn worker<K, V>(shared: Shared<K, V>, loader: Loader<K, V>)
where
    K: Clone + Eq + Hash,
{
    AHEAD.with(|a| a.set(true));
    let (lock, cond) = &*shared;
    loop {
        let key = {
            let mut s = lock.lock().unwrap();
            loop {
                if s.foreground > 0 {
                    s = cond.wait(s).unwrap();
                    continue;
                }
                // Not settled yet: sleep until it is (or something changes), never spin.
                let now = Instant::now();
                if !s.queue.is_empty() && now < s.settled_at {
                    let wait = s.settled_at - now;
                    s = cond.wait_timeout(s, wait).unwrap().0;
                    continue;
                }
                match s.queue.pop_front() {
                    Some(k) if s.loading.contains(&k) || s.entries.iter().any(|(e, ..)| *e == k) => continue,
                    // Full of more urgent ones: the rest of the queue is less urgent still.
                    Some(k) if !room_for(&s, &k) => s.queue.clear(),
                    Some(k) => {
                        s.loading.insert(k.clone());
                        break k;
                    }
                    None => s = cond.wait(s).unwrap(),
                }
            }
        };
        // A failed or stopped read-ahead is simply not cached; `get` reports the error when the
        // photo is shown. A panicking loader is one more failure: the worker goes on.
        let mut load = Load::start(&shared, false);
        load.key = Some(key.clone());
        let keep_going = || still_wanted(&shared, &key);
        let result = std::panic::catch_unwind(AssertUnwindSafe(|| loader(&key, &keep_going)));
        let mut s = lock.lock().unwrap();
        s.loading.remove(&key);
        load.key = None;
        if let Ok(Ok(v)) = result {
            insert(&mut s, key, Arc::new(v), false);
        }
        drop(s);
        drop(load);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn counting(
        delay_ms: u64,
    ) -> (Arc<AtomicUsize>, impl Fn(&u32, &dyn Fn() -> bool) -> anyhow::Result<u32> + Send + Sync + 'static) {
        let loads = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&loads);
        (loads, move |k: &u32, _: &dyn Fn() -> bool| {
            counter.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(delay_ms));
            Ok(k * 10)
        })
    }

    fn wait_for(cache: &Cache<u32, u32>, keys: &[u32]) {
        let start = Instant::now();
        while !keys.iter().all(|k| cache.contains(k)) {
            assert!(start.elapsed() < Duration::from_secs(5), "read-ahead never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loads_once_then_serves_from_memory() {
        let (loads, loader) = counting(0);
        let cache = Cache::new(4, 1, loader);
        assert_eq!(*cache.get(&3).unwrap(), 30);
        assert_eq!(*cache.get(&3).unwrap(), 30);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn reads_ahead_in_the_background() {
        let (loads, loader) = counting(10);
        let cache = Cache::new(4, 2, loader);
        cache.prefetch(vec![1, 2, 3]);
        wait_for(&cache, &[1, 2, 3]);
        assert_eq!(*cache.get(&2).unwrap(), 20);
        assert_eq!(loads.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn keeps_only_the_most_recently_used() {
        let (_, loader) = counting(0);
        let cache = Cache::new(2, 1, loader);
        cache.get(&1).unwrap();
        cache.get(&2).unwrap();
        cache.get(&1).unwrap();
        cache.get(&3).unwrap();
        assert!(cache.contains(&1) && cache.contains(&3) && !cache.contains(&2));
    }

    #[test]
    fn waits_for_a_key_already_loading() {
        let (loads, loader) = counting(200);
        let cache = Cache::new(4, 1, loader);
        cache.prefetch(vec![7]);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(*cache.get(&7).unwrap(), 70);
        assert_eq!(loads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn read_ahead_waits_while_the_photo_on_screen_loads() {
        use std::sync::Mutex as StdMutex;
        let order = Arc::new(StdMutex::new(Vec::new()));
        let log = Arc::clone(&order);
        let cache = Cache::new(8, 1, move |k: &u32, _: &dyn Fn() -> bool| {
            log.lock().unwrap().push(format!("start {k}"));
            std::thread::sleep(Duration::from_millis(if *k == 0 { 150 } else { 20 }));
            log.lock().unwrap().push(format!("end {k}"));
            Ok(*k)
        });
        let cache = Arc::new(cache);
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || fg.get(&0).unwrap());
        // Until the load is under way, not a fixed time: a busy machine can start the thread late.
        while !cache.reading_for_screen() {
            std::thread::sleep(Duration::from_millis(1));
        }
        cache.prefetch(vec![1, 2]);
        handle.join().unwrap();
        wait_for(&cache, &[1, 2]);
        let order = order.lock().unwrap().clone();
        let end0 = order.iter().position(|e| e == "end 0").unwrap();
        let start1 = order.iter().position(|e| e == "start 1").unwrap();
        assert!(start1 > end0, "read-ahead started during the foreground load: {order:?}");
    }

    #[test]
    fn a_held_key_starts_no_read_ahead() {
        let (loads, loader) = counting(0);
        let cache = Cache::new(4, 1, loader).settle(Duration::from_millis(120));
        // Photos 30 ms apart, each asking for the next two.
        for k in 0..10u32 {
            cache.prefetch(vec![k + 1, k + 2]);
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(loads.load(Ordering::SeqCst), 0, "nothing read while the key is held");
        wait_for(&cache, &[10, 11]);
        assert_eq!(loads.load(Ordering::SeqCst), 2, "only the last photo's read-ahead");
    }

    #[test]
    fn a_read_for_a_photo_no_longer_wanted_stops_at_its_next_piece() {
        use std::collections::HashMap;
        use std::sync::Mutex as StdMutex;
        let pieces = Arc::new(StdMutex::new(HashMap::<u32, usize>::new()));
        let log = Arc::clone(&pieces);
        let cache = Cache::new(4, 1, move |k: &u32, keep_going: &dyn Fn() -> bool| {
            for _ in 0..20 {
                if !keep_going() {
                    return Err(Stopped.into());
                }
                *log.lock().unwrap().entry(*k).or_default() += 1;
                std::thread::sleep(Duration::from_millis(10));
            }
            Ok(*k)
        });
        cache.want([1]);
        cache.prefetch(vec![1]);
        // Some 45 ms into the read (waited for, not slept: a busy machine starts the worker late).
        let start = Instant::now();
        while pieces.lock().unwrap().get(&1).copied().unwrap_or(0) < 4 {
            assert!(start.elapsed() < Duration::from_secs(5), "the read of 1 never started");
            std::thread::sleep(Duration::from_millis(1));
        }
        // The user moved on: 1 is neither on screen nor ahead.
        cache.want([2]);
        cache.prefetch(vec![2]);
        wait_for(&cache, &[2]);
        let read = pieces.lock().unwrap()[&1];
        assert!(read <= 6, "photo 1 read {read} pieces after it was left");
        assert!(!cache.contains(&1), "a stopped read is not kept");
        // The screen asks for it before the `want` naming it: no newer `want`, so it loads.
        assert_eq!(*cache.get(&1).unwrap(), 1, "asked for by the screen, it loads");
    }

    /// A loader in `get` that reads 5 pieces, telling `started` once it has read one and waiting
    /// for `go` before the rest.
    fn gated() -> (
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
        impl Fn(&u32, &dyn Fn() -> bool) -> anyhow::Result<u32> + Send + Sync + 'static,
    ) {
        let (started, on_started) = std::sync::mpsc::channel::<()>();
        let (go, on_go) = std::sync::mpsc::channel::<()>();
        let on_go = std::sync::Mutex::new(on_go);
        let loader = move |k: &u32, keep_going: &dyn Fn() -> bool| {
            for piece in 0..5 {
                if !keep_going() {
                    return Err(Stopped.into());
                }
                if piece == 0 {
                    started.send(()).unwrap();
                    on_go.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
                }
            }
            Ok(*k)
        };
        (on_started, go, loader)
    }

    #[test]
    fn the_screen_gets_a_photo_the_last_want_left_out_when_no_newer_want_comes() {
        let (on_started, go, loader) = gated();
        let cache = Arc::new(Cache::new(4, 0, loader));
        // The read-ahead's `want` is late: the last one still names the previous photos.
        cache.want([1, 2]);
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || fg.get(&3).map(|v| *v));
        on_started.recv_timeout(Duration::from_secs(5)).expect("the load never started");
        go.send(()).unwrap();
        assert_eq!(handle.join().unwrap().unwrap(), 3, "read to the end");
        assert!(cache.contains(&3));
    }

    #[test]
    fn the_screens_load_stops_only_for_a_newer_want_that_leaves_it_out() {
        // A newer `want` naming the photo: it goes on.
        let (on_started, go, loader) = gated();
        let cache = Arc::new(Cache::new(4, 0, loader));
        cache.want([1]);
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || fg.get(&3).map(|v| *v));
        on_started.recv_timeout(Duration::from_secs(5)).expect("the load never started");
        cache.want([3, 4]);
        go.send(()).unwrap();
        assert_eq!(handle.join().unwrap().unwrap(), 3, "still wanted");
        // A newer `want` leaving it out: the user moved on, it stops.
        let (on_started, go, loader) = gated();
        let cache = Arc::new(Cache::new(4, 0, loader));
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || fg.get(&3).map(|v| *v));
        on_started.recv_timeout(Duration::from_secs(5)).expect("the load never started");
        cache.want([4]);
        go.send(()).unwrap();
        assert!(handle.join().unwrap().unwrap_err().is::<Stopped>());
        assert!(!cache.contains(&3), "a stopped read is not kept");
        assert!(!cache.reading_for_screen());
    }

    #[test]
    fn a_panicking_loader_leaves_the_cache_usable() {
        // In `get`: the key isn't left loading, and the screen isn't counted any more.
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let cache = Arc::new(Cache::new(4, 0, move |k: &u32, _: &dyn Fn() -> bool| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("a loader that panics");
            }
            Ok(*k)
        }));
        let fg = Arc::clone(&cache);
        assert!(std::panic::catch_unwind(AssertUnwindSafe(|| fg.get(&1))).is_err());
        assert!(!cache.reading_for_screen(), "the engine isn't held");
        let (tx, rx) = std::sync::mpsc::channel();
        let fg = Arc::clone(&cache);
        std::thread::spawn(move || tx.send(fg.get(&1).map(|v| *v).map_err(|e| e.to_string())));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("a later get waited forever").unwrap(), 1);
        // In a worker: the worker goes on, and the key can be read again.
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let cache = Arc::new(Cache::new(4, 1, move |k: &u32, _: &dyn Fn() -> bool| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("a loader that panics");
            }
            Ok(*k)
        }));
        cache.prefetch(vec![1]);
        let start = Instant::now();
        while calls.load(Ordering::SeqCst) == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "the worker never started");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let fg = Arc::clone(&cache);
        std::thread::spawn(move || tx.send(fg.get(&1).map(|v| *v).map_err(|e| e.to_string())));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).expect("a get waited forever").unwrap(), 1);
        cache.prefetch(vec![2]);
        wait_for(&cache, &[2]);
    }

    #[test]
    fn the_screen_waiting_for_a_workers_load_is_known() {
        let (started, on_started) = std::sync::mpsc::channel::<()>();
        let (go, on_go) = std::sync::mpsc::channel::<()>();
        let on_go = std::sync::Mutex::new(on_go);
        let cache = Arc::new(Cache::new(4, 1, move |k: &u32, _: &dyn Fn() -> bool| {
            started.send(()).unwrap();
            on_go.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
            Ok(*k)
        }));
        cache.prefetch(vec![7]);
        on_started.recv_timeout(Duration::from_secs(5)).expect("the read-ahead never started");
        assert!(!cache.reading_for_screen(), "a read-ahead alone holds no engine");
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || *fg.get(&7).unwrap());
        let start = Instant::now();
        while !cache.reading_for_screen() {
            assert!(start.elapsed() < Duration::from_secs(5), "the screen's wait isn't counted");
            std::thread::sleep(Duration::from_millis(1));
        }
        go.send(()).unwrap();
        assert_eq!(handle.join().unwrap(), 7);
        assert!(!cache.reading_for_screen(), "lowered once it has its photo");
    }

    #[test]
    fn a_photo_wanted_again_as_its_read_stops_is_read_again() {
        use std::sync::mpsc;
        // The read of 1 has decided to stop when the user comes back to it: the read-ahead asked
        // for 1 while that read still ran, and must not be lost with it.
        let (decided, on_decided) = mpsc::channel::<()>();
        let (go, on_go) = mpsc::channel::<()>();
        let on_go = std::sync::Mutex::new(on_go);
        let calls = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&calls);
        let cache = Cache::new(4, 1, move |k: &u32, keep_going: &dyn Fn() -> bool| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                std::thread::sleep(Duration::from_millis(30));
                if !keep_going() {
                    decided.send(()).unwrap();
                    on_go.lock().unwrap().recv_timeout(Duration::from_secs(5)).unwrap();
                    return Err(Stopped.into());
                }
            }
            Ok(*k)
        });
        cache.want([1]);
        cache.prefetch(vec![1]);
        std::thread::sleep(Duration::from_millis(10));
        cache.want([2]);
        on_decided.recv_timeout(Duration::from_secs(5)).expect("the read of 1 never stopped");
        cache.want([1]);
        cache.prefetch(vec![1]);
        go.send(()).unwrap();
        wait_for(&cache, &[1]);
        assert_eq!(calls.load(Ordering::SeqCst), 2, "a fresh read");
    }

    #[test]
    fn keeps_within_its_budget_the_most_urgent_first() {
        // Each value weighs its key; 100 fits about four of 20-30.
        let (_, loader) = counting(0);
        let cache = Cache::new(64, 1, loader).budget(100, |v: &u32| u64::from(*v));
        let order = [2u32, 3, 1, 4, 5, 6];
        // Weights 20, 30, 10, 40...: the screen's 2 first, then 3, 1, 4 in that order of urgency.
        cache.want(order.iter().copied());
        cache.get(&2).unwrap();
        cache.prefetch(order[1..].to_vec());
        wait_for(&cache, &[3, 1, 4]);
        std::thread::sleep(Duration::from_millis(50));
        let (used, _) = cache.held();
        assert!(used <= 100, "over budget: {used}");
        assert!(cache.contains(&2), "the photo on screen stays");
        assert!(!cache.contains(&5) && !cache.contains(&6), "no room: the less urgent aren't read");
    }

    #[test]
    fn room_comes_from_photos_no_longer_wanted_first() {
        let (_, loader) = counting(0);
        let cache = Cache::new(64, 0, loader).budget(80, |v: &u32| u64::from(*v));
        cache.get(&1).unwrap();
        cache.get(&2).unwrap();
        cache.get(&3).unwrap();
        // 1, 2, 3 weigh 60 of 80. Moving on: 3 and 2 wanted, 1 not; 4 (40) needs room.
        cache.want([4, 3, 2]);
        cache.get(&4).unwrap();
        assert!(!cache.contains(&1), "the one no longer wanted went");
        assert!(!cache.contains(&2), "then the least urgent");
        assert!(cache.contains(&3) && cache.contains(&4));
    }

    #[test]
    fn a_load_for_the_screen_is_known_while_it_runs() {
        let (started, on_started) = std::sync::mpsc::channel::<()>();
        let cache = Arc::new(Cache::new(4, 1, move |k: &u32, _: &dyn Fn() -> bool| {
            started.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(150));
            Ok(*k)
        }));
        assert!(!cache.reading_for_screen());
        let fg = Arc::clone(&cache);
        let handle = std::thread::spawn(move || fg.get(&5).unwrap());
        on_started.recv_timeout(Duration::from_secs(5)).expect("the load never started");
        assert!(cache.reading_for_screen(), "the engine waits meanwhile");
        handle.join().unwrap();
        assert!(!cache.reading_for_screen());
    }
}
