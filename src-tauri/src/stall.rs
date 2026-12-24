//! The main thread kept free. A command's message arrives on the main thread, the one
//! that moves the window and answers its buttons, and a command that isn't `async` ran there: one
//! that waited for the catalog (the library read, the engine, the ranker and the sidecar job hold
//! it too) froze the window for as long. Commands are now passed, in the order they arrive, to one
//! thread of their own (`dispatch`), which runs them as the main thread did: one at a time, an
//! `async` one started and left to its task. So a read still follows the write sent before it.
//! Only `ON_MAIN` stays behind.
//!
//! A command on that thread still waits for the catalog like any thread, and a pass that takes
//! the lock again at once never lets it in: such passes call `give_way` between two turns.
//!
//! `watch` records every time the main thread is held longer than `SLOW` in the perf log, with the
//! command it was running; `dispatch` does the same for the commands thread, which is how long a
//! command waited and worked.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::ipc::Invoke;
use tauri::{AppHandle, Manager, Runtime};

use crate::perf::Measure;
use crate::state::AppState;

/// A thread held this long is a stall: recorded, and printed in a developer run.
pub const SLOW: Duration = Duration::from_millis(200);
/// How often `watch` asks the main thread to answer.
const BEAT: Duration = Duration::from_millis(100);

/// Commands that stay on the main thread: each reads or sets a flag or a status behind a lock
/// held for moments only, never the catalog or a file, and must answer while the catalog is busy
/// (the status chips, an import's Stop, the read-ahead as the photo changes). Anything not named
/// here goes to the commands thread, so a name that is wrong or forgotten is only slower.
pub const ON_MAIN: &[&str] = &[
    "prefetch",
    "engine_status",
    "storage_status",
    "first_run",
    "cards",
    "cancel_import",
    "look_again",
    "nas_status",
    "update_status",
    "restart_to_update",
];

/// Background work stands aside for commands this long at most at a time, then goes on: it is
/// never left waiting on a command that takes its time (or waits for that very work).
const GIVE: Duration = Duration::from_secs(2);

/// Commands sent to the commands thread and not done yet.
static WAITING: AtomicUsize = AtomicUsize::new(0);

/// One command counted in `WAITING` until dropped, however it ends.
struct Counted;

impl Counted {
    fn new() -> Self {
        WAITING.fetch_add(1, Ordering::SeqCst);
        Counted
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        WAITING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Background work that takes the catalog over and over (a pass over every burst) calls this
/// between two turns, holding no lock: while a command waits or runs it stands aside, so the
/// command gets the catalog next. A lock taken again at once is never passed to a waiting thread.
pub fn give_way() {
    give_way_to(&WAITING, GIVE);
}

fn give_way_to(waiting: &AtomicUsize, at_most: Duration) {
    let start = Instant::now();
    while waiting.load(Ordering::SeqCst) > 0 && start.elapsed() < at_most {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The command the main thread is running, for `watch`.
static RUNNING: Mutex<Option<String>> = Mutex::new(None);

fn running(command: Option<String>) {
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = command;
}

/// Runs jobs one at a time, in the order they were sent, on a thread of its own.
pub struct InOrder<T> {
    jobs: Sender<T>,
}

impl<T: Send + 'static> InOrder<T> {
    /// A job that panics is dropped and the thread goes on: one command failing must not leave
    /// every later one unanswered.
    pub fn new(name: &str, run: impl Fn(T) + Send + 'static) -> Self {
        let (jobs, queue) = mpsc::channel::<T>();
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                for job in queue {
                    let _ = catch_unwind(AssertUnwindSafe(|| run(job)));
                }
            })
            .expect("starting a thread");
        Self { jobs }
    }

    /// Never waits: the job runs after those sent before it.
    pub fn send(&self, job: T) {
        let _ = self.jobs.send(job);
    }
}

/// The app's invoke handler around `handle` (what `generate_handler!` made). `all_on_main` is the
/// developer switch `PICKADEE_DEV_ON_MAIN`: every command runs where it arrives, as it once did,
/// to measure against.
pub fn dispatch<R: Runtime>(
    handle: impl Fn(Invoke<R>) -> bool + Send + Sync + 'static,
    all_on_main: bool,
) -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    let handle = Arc::new(handle);
    let commands = {
        let handle = Arc::clone(&handle);
        InOrder::new("commands", move |(invoke, _counted): (Invoke<R>, Counted)| {
            let app = invoke.message.webview().app_handle().clone();
            let command = invoke.message.command().to_string();
            let resolver = invoke.resolver.clone();
            let start = Instant::now();
            match catch_unwind(AssertUnwindSafe(|| handle(invoke))) {
                Ok(true) => crate::problems::ran(&command),
                Ok(false) => resolver.reject(format!("Command {command} not found")),
                // The panic is in the problems log; unanswered, the page would wait for ever.
                Err(_) => resolver.reject(format!("Something went wrong in Pickadee ({command})")),
            }
            let held = start.elapsed();
            if held >= SLOW {
                record(&app, "commands", held, Some(command));
            }
        })
    };
    move |invoke| {
        let command = invoke.message.command();
        if all_on_main || ON_MAIN.contains(&command) {
            let name = command.to_string();
            running(Some(name.clone()));
            let handled = handle(invoke);
            running(None);
            if handled {
                crate::problems::ran(&name);
            }
            handled
        } else {
            commands.send((invoke, Counted::new()));
            true
        }
    }
}

/// Waits for the main thread's answer to a beat sent at `sent`. None when it came within `SLOW`;
/// else how long the thread was held, and the command it was running when the answer was first
/// late (`running`). `Err` when the answer will never come: the app is closing.
fn late(
    answer: &Receiver<()>,
    sent: Instant,
    slow: Duration,
    running: impl Fn() -> Option<String>,
) -> Result<Option<(Duration, Option<String>)>, ()> {
    let mut command = None;
    let mut waited = false;
    loop {
        match answer.recv_timeout(slow) {
            Ok(()) => break,
            Err(RecvTimeoutError::Timeout) => {
                if !waited {
                    command = running();
                }
                waited = true;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(()),
        }
    }
    Ok(waited.then(|| (sent.elapsed(), command)))
}

/// Asks the main thread to answer every `BEAT` and records each time it took longer than `SLOW`.
pub fn watch<R: Runtime>(app: AppHandle<R>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(BEAT);
            let (answered, answer) = mpsc::channel();
            let sent = Instant::now();
            let asked = app.run_on_main_thread(move || {
                let _ = answered.send(());
            });
            if asked.is_err() {
                return;
            }
            let peek = || RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
            match late(&answer, sent, SLOW, peek) {
                Ok(Some((held, command))) => record(&app, "main", held, command),
                Ok(None) => {}
                Err(()) => return,
            }
        }
    });
}

/// The measure of `thread` (`main` or `commands`) held for `held`, by `command` when one is known.
pub fn measure(thread: &str, held: Duration, command: Option<String>) -> Measure {
    Measure {
        what: "stall".into(),
        ms: (held.as_secs_f64() * 10_000.0).round() / 10.0,
        source: thread.into(),
        command,
        ..Measure::default()
    }
}

/// Into the perf log, best effort, and to the terminal of a developer run.
fn record<R: Runtime>(app: &AppHandle<R>, thread: &str, held: Duration, command: Option<String>) {
    let m = measure(thread, held, command);
    eprintln!("pickadee: the {thread} thread was held {:.0} ms by {}", m.ms, m.command.as_deref().unwrap_or("no command"));
    let Some(state) = app.try_state::<AppState>() else { return };
    let data = state.config.lock().unwrap_or_else(|e| e.into_inner()).data.clone();
    if let Err(e) = crate::perf::record(&data, m, chrono::Local::now()) {
        eprintln!("perf log: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_run_in_the_order_sent_and_the_sender_never_waits() {
        let gate = Arc::new(Mutex::new(()));
        let (done, order) = mpsc::channel();
        let held = gate.lock().unwrap();
        let g = Arc::clone(&gate);
        let queue = InOrder::new("test", move |n: u32| {
            // Every job waits for the gate, as a command waits for the catalog.
            drop(g.lock().unwrap());
            done.send(n).unwrap();
        });
        for n in 1..=5 {
            queue.send(n);
        }
        // All five were taken while the first still waits: sending waited for none of them.
        assert!(order.recv_timeout(Duration::from_millis(100)).is_err(), "nothing runs past the gate");
        drop(held);
        let got: Vec<u32> = (0..5).map(|_| order.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(got, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn a_job_that_panics_does_not_stop_the_ones_after_it() {
        let (done, order) = mpsc::channel();
        let queue = InOrder::new("test", move |n: u32| {
            assert!(n != 2, "the second job fails");
            done.send(n).unwrap();
        });
        for n in 1..=3 {
            queue.send(n);
        }
        let got: Vec<u32> = (0..2).map(|_| order.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(got, vec![1, 3]);
    }

    #[test]
    fn background_work_stands_aside_while_a_command_waits_but_not_for_ever() {
        let waiting = Arc::new(AtomicUsize::new(0));
        let start = Instant::now();
        give_way_to(&waiting, Duration::from_secs(5));
        assert!(start.elapsed() < Duration::from_millis(50), "no command: no wait");
        // A command waits, and is done 100 ms later.
        waiting.store(1, Ordering::SeqCst);
        let w = Arc::clone(&waiting);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            w.store(0, Ordering::SeqCst);
        });
        let start = Instant::now();
        give_way_to(&waiting, Duration::from_secs(5));
        let stood = start.elapsed();
        assert!(stood >= Duration::from_millis(100) && stood < Duration::from_secs(2), "{stood:?}");
        // One that never ends: the work goes on after the limit.
        waiting.store(1, Ordering::SeqCst);
        let start = Instant::now();
        give_way_to(&waiting, Duration::from_millis(60));
        let stood = start.elapsed();
        assert!(stood >= Duration::from_millis(60) && stood < Duration::from_secs(2), "{stood:?}");
    }

    #[test]
    fn a_command_is_counted_until_it_is_dropped() {
        // Other tests send no command, so the count is this test's alone.
        let before = WAITING.load(Ordering::SeqCst);
        let c = Counted::new();
        assert_eq!(WAITING.load(Ordering::SeqCst), before + 1);
        drop(c);
        assert_eq!(WAITING.load(Ordering::SeqCst), before);
    }

    #[test]
    fn an_answer_in_time_is_no_stall() {
        let (answered, answer) = mpsc::channel();
        answered.send(()).unwrap();
        let got = late(&answer, Instant::now(), Duration::from_secs(5), || panic!("not asked"));
        assert_eq!(got, Ok(None));
    }

    #[test]
    fn a_late_answer_is_a_stall_with_the_command_running_then() {
        let (answered, answer) = mpsc::channel();
        let sent = Instant::now();
        let slow = Duration::from_millis(40);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            answered.send(()).unwrap();
        });
        // Asked once, when the answer is first late: a command that starts later isn't blamed.
        let asked = std::cell::Cell::new(0);
        let got = late(&answer, sent, slow, || {
            asked.set(asked.get() + 1);
            Some(format!("command {}", asked.get()))
        });
        let (held, command) = got.unwrap().expect("a stall");
        assert!(held >= Duration::from_millis(150), "{held:?}");
        assert_eq!(command.as_deref(), Some("command 1"));
    }

    #[test]
    fn a_closing_app_ends_the_watch() {
        let (answered, answer) = mpsc::channel::<()>();
        drop(answered);
        assert_eq!(late(&answer, Instant::now(), Duration::from_secs(5), || None), Err(()));
    }

    #[test]
    fn a_stall_is_a_measure_the_perf_log_takes() {
        let dir = tempfile::tempdir().unwrap();
        let m = measure("main", Duration::from_micros(1_234_560), Some("save_open_tabs".into()));
        assert_eq!((m.what.as_str(), m.source.as_str(), m.ms), ("stall", "main", 1234.6));
        let at = chrono::Local::now();
        crate::perf::record(dir.path(), m, at).unwrap();
        crate::perf::record(dir.path(), measure("commands", SLOW, None), at).unwrap();
        let text = std::fs::read_to_string(crate::perf::file(dir.path(), at)).unwrap();
        let lines: Vec<serde_json::Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines[0]["command"], "save_open_tabs");
        assert_eq!(lines[1]["source"], "commands");
        assert!(lines[1].get("command").is_none(), "no command, no field");
    }

    #[test]
    fn the_commands_left_on_the_main_thread_are_named_once() {
        let mut names = ON_MAIN.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ON_MAIN.len());
    }
}
