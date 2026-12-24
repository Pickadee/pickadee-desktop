//! The cards to import, one after another: one card in a fast reader already fills the
//! link to the library, and two cards can hold the same photos (a camera writing to both slots) or
//! the same shoot day, which the catalog only settles once the first card's photos are in it.
//! One worker thread (`cards.rs`) takes them in the order Import was pressed.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};
use serde::Serialize;

/// What the page is told (`import-queue`): the card importing (copying, or being cleared) and
/// those after it, in their order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct QueueView {
    pub running: Option<String>,
    pub waiting: Vec<String>,
}

/// The queue: `T` is what a card's import needs (its scan, the user's choices).
#[derive(Debug)]
pub struct Queue<T> {
    /// The card importing, and its stop: each card has its own, so stopping one never stops the next.
    running: Option<(PathBuf, Arc<AtomicBool>)>,
    waiting: VecDeque<(PathBuf, T)>,
    /// A worker thread is on it: it takes the waiting cards until none is left.
    worked: bool,
}

impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self { running: None, waiting: VecDeque::new(), worked: false }
    }
}

impl<T> Queue<T> {
    /// Puts `card` last. True when no worker is on the queue: the caller starts one. A card that is
    /// importing or waiting already is refused.
    pub fn add(&mut self, card: PathBuf, job: T) -> Result<bool> {
        if self.is_running(&card) || self.waiting.iter().any(|(c, _)| *c == card) {
            bail!("this card is already being imported");
        }
        self.waiting.push_back((card, job));
        Ok(!std::mem::replace(&mut self.worked, true))
    }

    /// The worker's next card, now the one running; None ends the worker, and the next `add` starts
    /// another.
    pub fn take(&mut self) -> Option<(PathBuf, T, Arc<AtomicBool>)> {
        let Some((card, job)) = self.waiting.pop_front() else {
            self.running = None;
            self.worked = false;
            return None;
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.running = Some((card.clone(), Arc::clone(&stop)));
        Some((card, job, stop))
    }

    /// The running card is done: it may be added again, at once.
    pub fn finish(&mut self) {
        self.running = None;
    }

    /// Takes a waiting card out; false when it wasn't waiting.
    pub fn leave(&mut self, card: &Path) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|(c, _)| c != card);
        self.waiting.len() != before
    }

    /// The user's stop: the running card stops after its file, a waiting one leaves the queue.
    /// True when the queue changed.
    pub fn stop(&mut self, card: &Path) -> bool {
        if let Some((c, stop)) = &self.running
            && c == card
        {
            stop.store(true, Ordering::SeqCst);
            return false;
        }
        self.leave(card)
    }

    pub fn is_running(&self, card: &Path) -> bool {
        self.running.as_ref().is_some_and(|(c, _)| c == card)
    }

    /// A card is importing, or about to.
    pub fn busy(&self) -> bool {
        self.worked
    }

    pub fn view(&self) -> QueueView {
        QueueView {
            running: self.running.as_ref().map(|(c, _)| c.display().to_string()),
            waiting: self.waiting.iter().map(|(c, _)| c.display().to_string()).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The next card and its job, its stop left aside.
    fn next(q: &mut Queue<usize>) -> Option<(PathBuf, usize)> {
        q.take().map(|(c, job, _)| (c, job))
    }

    fn card(letter: &str) -> PathBuf {
        PathBuf::from(format!(r"{letter}:\"))
    }

    fn view(running: Option<&str>, waiting: &[&str]) -> QueueView {
        let name = |l: &&str| format!(r"{l}:\");
        QueueView { running: running.as_ref().map(name), waiting: waiting.iter().map(name).collect() }
    }

    #[test]
    fn cards_go_in_the_order_they_came_with_one_worker() {
        let mut q = Queue::default();
        assert!(!q.busy());
        assert!(q.add(card("E"), 1).unwrap(), "the first one starts the worker");
        assert!(!q.add(card("F"), 2).unwrap(), "which takes the next ones too");
        assert!(!q.add(card("G"), 3).unwrap());
        assert_eq!(q.view(), view(None, &["E", "F", "G"]));
        assert_eq!(next(&mut q), Some((card("E"), 1)));
        assert_eq!(q.view(), view(Some("E"), &["F", "G"]));
        q.finish();
        assert!(q.busy(), "between two cards the import goes on");
        assert_eq!(next(&mut q), Some((card("F"), 2)));
        q.finish();
        assert_eq!(next(&mut q), Some((card("G"), 3)));
        q.finish();
        assert_eq!(next(&mut q), None);
        assert!(!q.busy());
        assert!(q.add(card("E"), 4).unwrap(), "a card after the last starts a new worker");
    }

    #[test]
    fn a_card_is_queued_once_and_again_when_done() {
        let mut q = Queue::default();
        q.add(card("E"), 1).unwrap();
        assert!(q.add(card("E"), 2).is_err(), "it waits already");
        q.take();
        assert!(q.add(card("E"), 2).is_err(), "it is importing");
        q.finish();
        assert!(!q.add(card("E"), 3).unwrap(), "done: it may come again, for the same worker");
        assert_eq!(next(&mut q), Some((card("E"), 3)));
    }

    #[test]
    fn a_waiting_card_leaves_and_the_running_one_stays() {
        let mut q = Queue::default();
        for (i, l) in ["E", "F", "G"].iter().enumerate() {
            q.add(card(l), i).unwrap();
        }
        q.take();
        assert!(q.leave(&card("F")));
        assert!(!q.leave(&card("F")), "gone already");
        assert!(!q.leave(&card("E")), "the running one is stopped, not taken out");
        assert!(q.is_running(&card("E")) && !q.is_running(&card("G")));
        assert_eq!(q.view(), view(Some("E"), &["G"]));
    }

    #[test]
    fn stopping_a_card_stops_only_that_card() {
        let mut q = Queue::default();
        for (i, l) in ["E", "F", "G"].iter().enumerate() {
            q.add(card(l), i).unwrap();
        }
        let (_, _, stop_e) = q.take().unwrap();
        assert!(q.stop(&card("G")), "a waiting one leaves");
        assert!(!stop_e.load(Ordering::SeqCst), "the running one goes on");
        assert!(!q.stop(&card("E")), "the running one stays in the queue until it ends");
        assert!(stop_e.load(Ordering::SeqCst));
        q.finish();
        let (next, _, stop_f) = q.take().unwrap();
        assert_eq!(next, card("F"));
        assert!(!stop_f.load(Ordering::SeqCst), "the next card starts whatever happened to the last");
        assert!(!q.stop(&card("H")), "a card that isn't there changes nothing");
    }
}
