//! Card import for Pickadee (spec §6): card detection, scanning, verified copy straight into
//! the library on the NAS, shoot days and Join, naming, and registration in the catalog.
//! Ported from Bursty's engine (its `bursty-core` crate) and cut down to photos.
//! Cards are only read, except by `clear`, which removes the photos and clips checked against their
//! library copy (spec §6.5).

pub mod cameras;
pub mod clear;
pub mod clips;
pub mod copy;
pub mod days;
pub mod device;
pub mod found;
pub mod found_clips;
pub mod import;
pub mod naming;
pub mod room;
pub mod scan;
pub mod speed;
pub mod testkit;
pub mod volumes;
pub mod watch;
