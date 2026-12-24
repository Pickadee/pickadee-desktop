//! Whether a card fits on the library's disk: the bytes its new files need there, and,
//! when they don't all fit, the ones that do: the best photos first, in the order the import copies
//! them, then the clips. What doesn't fit stays on the card, for another import.

use std::path::Path;

use anyhow::Result;
use pickadee_library::Library;

use crate::import::CardContents;
use crate::scan::ScannedPhoto;

/// Left free by an import whatever the card holds: the sidecars and folders written beside the
/// files, and the rounding of each file up to the disk's blocks. The drawer counts with the same
/// figure (lib/space.ts).
pub const KEEP_FREE: u64 = 500_000_000;

/// The bytes a photo takes in the library: its file and its companion JPG.
pub fn photo_bytes(p: &ScannedPhoto) -> u64 {
    let companion = p.companion.as_deref().and_then(|c: &Path| std::fs::metadata(c).ok()).map_or(0, |m| m.len());
    p.size + companion
}

/// What of a card an import takes, and what stays on it for want of room.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub contents: CardContents,
    pub photos_left: usize,
    pub videos_left: usize,
}

impl Fit {
    /// Nothing stays on the card for want of room.
    pub fn whole(&self) -> bool {
        self.photos_left + self.videos_left == 0
    }
}

/// `card` cut down to what fits in `free` bytes less `KEEP_FREE`. The photos go in the import's
/// order (most stars first, then capture order) up to the first that doesn't fit: no lower-rated
/// photo takes the place of a better one. Clips are taken only once every photo fits, each that
/// fits in what is left. Files the library has already need no room and stay in, so the import
/// counts them as before.
pub fn what_fits(lib: &Library, card: &CardContents, free: u64) -> Result<Fit> {
    let mut room = free.saturating_sub(KEEP_FREE);
    let mut new = Vec::new();
    for (i, p) in card.photos.iter().enumerate() {
        if lib.find_photo(&p.original_name, p.size, Some(p.captured_ms()))?.is_none() {
            new.push(i);
        }
    }
    new.sort_by_key(|i| std::cmp::Reverse(card.photos[*i].stars()));
    let mut left = vec![false; card.photos.len()];
    let mut photos_left = 0;
    for i in new {
        let need = photo_bytes(&card.photos[i]);
        if photos_left == 0 && need <= room {
            room -= need;
        } else {
            left[i] = true;
            photos_left += 1;
        }
    }
    let mut clips = Vec::new();
    let mut videos_left = 0;
    for c in &card.clips {
        if lib.find_video(&c.original_name, c.size, c.match_ms())?.is_none() {
            if photos_left > 0 || c.bytes() > room {
                videos_left += 1;
                continue;
            }
            room -= c.bytes();
        }
        clips.push(c.clone());
    }
    let photos = card.photos.iter().zip(&left).filter(|(_, left)| !**left).map(|(p, _)| p.clone()).collect();
    Ok(Fit { contents: CardContents { photos, clips, device: card.device }, photos_left, videos_left })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::clips::scan_clips;
    use crate::copy::FsIo;
    use crate::device::card_device;
    use crate::import::{EventChoice, run_card_import};
    use crate::scan::scan_card;
    use crate::testkit::{rated_card, sony_card_with_clips};

    fn read(card: &Path) -> CardContents {
        CardContents { photos: scan_card(card).unwrap(), clips: scan_clips(card).unwrap(), device: card_device(card) }
    }

    fn paths(c: &CardContents) -> Vec<PathBuf> {
        c.photos.iter().map(|p| p.path.clone()).chain(c.clips.iter().map(|c| c.path.clone())).collect()
    }

    #[test]
    fn a_card_that_fits_is_taken_whole() {
        let dir = tempfile::tempdir().unwrap();
        sony_card_with_clips(dir.path());
        let card = read(dir.path());
        assert!(!card.photos.is_empty() && !card.clips.is_empty());
        let lib = Library::open_in_memory().unwrap();
        let need: u64 =
            card.photos.iter().map(photo_bytes).sum::<u64>() + card.clips.iter().map(|c| c.bytes()).sum::<u64>();
        let fit = what_fits(&lib, &card, KEEP_FREE + need).unwrap();
        assert!(fit.whole());
        assert_eq!(fit.contents, card);
        // One byte less: the photos all go, the last clip stays.
        let fit = what_fits(&lib, &card, KEEP_FREE + need - 1).unwrap();
        assert_eq!((fit.photos_left, fit.videos_left), (0, 1));
        assert!(!fit.whole());
    }

    #[test]
    fn the_best_photos_go_first_and_no_clip_before_a_photo() {
        let dir = tempfile::tempdir().unwrap();
        // The rated photos over the other card's.
        sony_card_with_clips(dir.path());
        rated_card(dir.path());
        let card = read(dir.path());
        let lib = Library::open_in_memory().unwrap();
        let mut best: Vec<&ScannedPhoto> = card.photos.iter().collect();
        best.sort_by_key(|p| std::cmp::Reverse(p.stars()));
        assert!(best[0].stars() > best[best.len() - 1].stars(), "the card has better and worse photos");
        let room: u64 = best[..2].iter().map(|p| photo_bytes(p)).sum();
        let fit = what_fits(&lib, &card, KEEP_FREE + room).unwrap();
        assert_eq!((fit.photos_left, fit.videos_left), (card.photos.len() - 2, card.clips.len()));
        let mut want: Vec<PathBuf> = best[..2].iter().map(|p| p.path.clone()).collect();
        let mut got = paths(&fit.contents);
        (want.sort(), got.sort());
        assert_eq!(got, want);
        // No room at all, or less than what is kept free: nothing goes.
        for free in [0, KEEP_FREE] {
            let fit = what_fits(&lib, &card, free).unwrap();
            assert_eq!((fit.contents.photos.len(), fit.contents.clips.len()), (0, 0));
        }
    }

    /// The whole way round: an import of what fits, then another once there is room.
    #[test]
    fn what_stayed_on_the_card_goes_in_at_the_next_import() {
        let (dir, library) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        sony_card_with_clips(dir.path());
        let card = read(dir.path());
        let lib = Mutex::new(Library::open_in_memory().unwrap());
        let days = card.photos.iter().map(|p| crate::days::shoot_day(p.local));
        let days: std::collections::BTreeSet<_> =
            days.chain(card.clips.iter().map(|c| crate::days::shoot_day(c.local()))).collect();
        let choices = [EventChoice { days: days.into_iter().collect(), name: "Egrets".into(), join: None }];
        let go = |contents: &CardContents| {
            let cancel = AtomicBool::new(false);
            run_card_import(&lib, library.path(), contents, &choices, &FsIo, &mut |_| {}, &mut |_, _| {}, &cancel)
                .unwrap()
        };
        let first = photo_bytes(&card.photos[0]);
        let fit = what_fits(&lib.lock().unwrap(), &card, KEEP_FREE + first).unwrap();
        let r = go(&fit.contents);
        assert_eq!((r.imported, r.videos_imported, r.stopped), (1, 0, None));
        // Now with room: the one already there needs none, and the rest goes in.
        let rest: u64 =
            card.photos[1..].iter().map(photo_bytes).sum::<u64>() + card.clips.iter().map(|c| c.bytes()).sum::<u64>();
        let fit = what_fits(&lib.lock().unwrap(), &card, KEEP_FREE + rest).unwrap();
        assert!(fit.whole());
        let r = go(&fit.contents);
        assert_eq!((r.imported, r.skipped), (card.photos.len() - 1, 1));
        assert_eq!(r.videos_imported, card.clips.len());
    }
}
