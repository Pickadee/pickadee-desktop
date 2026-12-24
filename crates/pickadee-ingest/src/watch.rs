//! Card detection (spec §6.1). The app polls every 2 s; a volume is a card when it has a `DCIM`,
//! `PRIVATE` or `M4ROOT` folder at its root and doesn't hold the library. The card's id is its mount
//! path: volume labels and serials are never used, because Sony writes 01234567 on every card.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use crate::volumes;

pub const POLL_EVERY: Duration = Duration::from_secs(2);
/// `M4ROOT` alone at the root is a CFexpress card that holds only clips.
pub const MARKERS: &[&str] = &["DCIM", "PRIVATE", "M4ROOT"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardEvent {
    Inserted(PathBuf),
    Removed(PathBuf),
}

#[derive(Debug, Default)]
pub struct CardWatcher {
    present: BTreeSet<PathBuf>,
}

impl CardWatcher {
    /// Removals first, then insertions, each in path order.
    pub fn update(&mut self, now: Vec<PathBuf>) -> Vec<CardEvent> {
        let now: BTreeSet<PathBuf> = now.into_iter().collect();
        let mut events: Vec<CardEvent> = self.present.difference(&now).cloned().map(CardEvent::Removed).collect();
        events.extend(now.difference(&self.present).cloned().map(CardEvent::Inserted));
        self.present = now;
        events
    }

    /// One poll of the system's volumes. `library` is the library folder: a volume holding it is never a card.
    pub fn poll(&mut self, library: &[PathBuf]) -> Vec<CardEvent> {
        volumes::init();
        let markers: Vec<String> = MARKERS.iter().map(|m| m.to_string()).collect();
        self.update(volumes::candidate_cards(&markers, library))
    }

    pub fn present(&self) -> Vec<PathBuf> {
        self.present.iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn reports_insertions_and_removals_once() {
        let mut w = CardWatcher::default();
        assert_eq!(w.update(paths(&["E:\\"])), vec![CardEvent::Inserted(PathBuf::from("E:\\"))]);
        assert_eq!(w.update(paths(&["E:\\"])), vec![]);
        assert_eq!(
            w.update(paths(&["F:\\"])),
            vec![CardEvent::Removed(PathBuf::from("E:\\")), CardEvent::Inserted(PathBuf::from("F:\\"))]
        );
        assert_eq!(w.update(vec![]), vec![CardEvent::Removed(PathBuf::from("F:\\"))]);
        assert_eq!(w.present(), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_video_only_cfexpress_card_with_m4root_alone_is_a_card() {
        let markers: Vec<String> = MARKERS.iter().map(|m| m.to_string()).collect();
        let card = tempfile::tempdir().unwrap();
        assert!(!volumes::has_camera_folder(card.path(), &markers), "an empty volume");
        std::fs::create_dir_all(card.path().join("M4ROOT").join("CLIP")).unwrap();
        assert!(volumes::has_camera_folder(card.path(), &markers), "M4ROOT alone");
        for m in ["DCIM", "PRIVATE"] {
            let other = tempfile::tempdir().unwrap();
            std::fs::create_dir(other.path().join(m)).unwrap();
            assert!(volumes::has_camera_folder(other.path(), &markers), "{m}");
        }
    }
}
