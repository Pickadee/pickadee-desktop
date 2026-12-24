//! Spec §2 rule 1: Pickadee never deletes a photo, sidecar or DNG in the library and never
//! uses the Recycle Bin; on a card it removes only photos checked against their library copy
//! (spec §6.5). This scans the workspace's own source for calls that delete, overwrite or
//! copy-then-delete files. Test code is not scanned.

use std::fs;
use std::path::{Path, PathBuf};

const FORBIDDEN: &[&str] = &[
    "remove_file",
    "remove_dir",
    "DeleteFile",
    "SHFileOperation",
    "IFileOperation",
    "trash::",
    "fs::rename",
    "MOVEFILE_REPLACE_EXISTING",
    "MOVEFILE_COPY_ALLOWED",
];

/// The only allowed uses, as (file relative to the workspace, pattern).
const ALLOWED: &[(&str, &str)] = &[
    // Swaps an updated XMP sidecar into place; photos are never replaced.
    ("crates/pickadee-library/src/fsops.rs", "MOVEFILE_REPLACE_EXISTING"),
    // Removes only its own `.part` files: interrupted copies and duplicates of a verified file.
    ("crates/pickadee-ingest/src/copy.rs", "remove_file"),
    // Removes card photos whose library copy was read back and matched (spec §6.5); never a
    // library file.
    ("crates/pickadee-ingest/src/clear.rs", "remove_file"),
    // Writes the files shared with Training whole: `<file>.new`, then renamed over `<file>`; never a
    // photo, sidecar or the catalog.
    ("crates/pickadee-link/src/files.rs", "fs::rename"),
    // Sets aside and removes Pickadee's own thumbnail cache in the data folder, once, when it was made
    // while catalog ids could be given twice; never a photo, sidecar, DNG or the catalog.
    ("src-tauri/src/thumbs.rs", "fs::rename"),
    ("src-tauri/src/thumbs.rs", "remove_dir"),
    // Removes Pickadee's own local copies (spec fast-newest-events §8), agreed by the
    // maintainer on 2026-12-15: only a file the cache's index lists, in its picture or raw folders,
    // checked there by `take_out`; never an original, sidecar, DNG or the catalog.
    ("crates/pickadee-library/src/copies.rs", "remove_file"),
];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_code_deletes_or_overwrites_files() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap();
    let mut files = Vec::new();
    for crate_dir in fs::read_dir(root.join("crates")).unwrap() {
        rust_files(&crate_dir.unwrap().path().join("src"), &mut files);
    }
    rust_files(&root.join("src-tauri").join("src"), &mut files);
    assert!(files.len() > 10, "found only {} source files; is the scan looking in the right place?", files.len());
    let mut hits = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let text = fs::read_to_string(file).unwrap();
        for (n, line) in text.lines().enumerate() {
            for pattern in FORBIDDEN {
                if line.contains(pattern) && !ALLOWED.contains(&(relative.as_str(), *pattern)) {
                    hits.push(format!("{relative}:{}: {pattern}", n + 1));
                }
            }
        }
    }
    assert!(hits.is_empty(), "delete or overwrite calls found:\n{}", hits.join("\n"));
}
