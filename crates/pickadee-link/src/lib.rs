//! What Pickadee and Pickadee Training (a program of its own, in its own repository) say to each other:
//! files in the data folder, and nothing else (training spec 4.6, 4.8, 5.3). Both programs build
//! this crate, and either may be older than the other: only add fields, with a default.

pub mod desktop;
pub mod files;
pub mod history;
pub mod installed;
