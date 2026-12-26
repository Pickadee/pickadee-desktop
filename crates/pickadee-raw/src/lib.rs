//! Raw files for Pickadee: the TIFF structure, the embedded JPEG and the sensor data; and HEIF photos.

pub mod color;
pub mod cr3;
pub mod decode;
pub mod heif;
pub mod io;
pub mod metadata;
pub mod preview;
pub mod sensor;
pub mod tiff;

/// The raw formats Pickadee takes, by file extension in capitals. tests/cameras.tsv says what is
/// read of each one's public samples.
pub const RAW_EXTENSIONS: &[&str] = &["ARW", "NEF", "DNG", "CR2", "CR3", "RAF", "ORF", "RW2", "RWL", "PEF", "SRW", "NRW"];

pub use color::{IDENTITY, rgb_from_cam};
pub use decode::{CfaImage, damaged, decode};
pub use heif::{HEIF_EXTENSIONS, NoDecoder, heif_jpeg, is_heif, named_heif};
pub use io::{
    HEAD_LEN, SIZE_PROBE, full_jpeg_in, read_embedded_jpeg, read_head, read_prefix, read_range, read_small_jpeg,
    small_jpeg_from, small_jpeg_in,
};
pub use metadata::{AfPoint, Capture, Metadata, read_gps, read_metadata, read_metadata_any};
pub use preview::{ByteRange, embedded_jpegs, jpeg_size, largest_jpeg};
pub use sensor::{BINS, Histogram, histogram, shift_pattern};

#[cfg(test)]
mod testutil;
