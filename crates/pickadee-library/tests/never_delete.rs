//! Spec §2 rule 1 at the library level: deciding, confirming rejects, restoring and writing
//! sidecars never lose a photo's bytes. Photos may only move. Sidecars are rewritten, so they
//! are checked by count and by a foreign property surviving.

use std::fs;
use std::path::Path;

use chrono::NaiveDate;
use pickadee_library::{Change, Library, NewPhoto, Reason, Source, Verdict, sidecar_path};
use xxhash_rust::xxh64::xxh64;

/// Hashes of every non-sidecar file under `root`, sorted: a multiset of photo bytes.
fn photo_hashes(root: &Path) -> Vec<u64> {
    let mut hashes = Vec::new();
    walk(root, &mut |path| {
        if path.extension().is_none_or(|e| e != "xmp") {
            hashes.push(xxh64(&fs::read(path).unwrap(), 0));
        }
    });
    hashes.sort();
    hashes
}

fn count(root: &Path, suffix: &str) -> usize {
    let mut n = 0;
    walk(root, &mut |path| n += usize::from(path.to_string_lossy().ends_with(suffix)));
    n
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path)) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() { walk(&path, f) } else { f(&path) }
    }
}

const ADOBE: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/"
   xmp:Rating="5" xmp:CreatorTool="ILCE-6700 v2.00"/>
 </rdf:RDF>
</x:xmpmeta>
"#;

#[test]
fn deciding_rejecting_and_restoring_never_loses_a_photo() {
    let library_root = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let folder = library_root.path().join("2026-05-23_Mangrove egrets");
    fs::create_dir_all(&folder).unwrap();
    let lib = Library::open(&data.path().join("catalog.sqlite")).unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
    let event = lib.create_event("Mangrove egrets", &folder, day, day).unwrap();

    let mut ids = Vec::new();
    for i in 0..8u8 {
        let name = format!("2026-05-23_0943{i:02}_DSC0393{i}.ARW");
        let path = folder.join(&name);
        let bytes = vec![i; 1000 + usize::from(i)];
        fs::write(&path, &bytes).unwrap();
        if i < 2 {
            fs::write(path.with_extension("JPG"), vec![100 + i; 500]).unwrap();
        }
        let original = format!("DSC0393{i}.ARW");
        ids.push(lib.add_photo(&NewPhoto::new(event, path, &original, bytes.len() as u64, xxh64(&bytes, 0))).unwrap());
    }
    fs::write(sidecar_path(&lib.photo(ids[0]).unwrap().path), ADOBE).unwrap();
    let rejects = folder.join("_Rejects");
    fs::create_dir_all(&rejects).unwrap();
    fs::write(rejects.join(lib.photo(ids[1]).unwrap().path.file_name().unwrap()), b"someone else's file").unwrap();

    let before = photo_hashes(library_root.path());
    let sidecars_before = count(library_root.path(), ".xmp");

    lib.decide(ids[0], Change::Reasons(vec![Reason::SoftEye]), Source::User).unwrap();
    lib.decide(ids[1], Change::Verdict(Verdict::Reject), Source::User).unwrap();
    lib.decide(ids[2], Change::Verdict(Verdict::Reject), Source::User).unwrap();
    lib.decide(ids[3], Change::Stars(5), Source::User).unwrap();
    lib.decide(ids[4], Change::Verdict(Verdict::Keep), Source::User).unwrap();
    assert!(lib.sync_sidecars().unwrap().failed.is_empty());
    let report = lib.confirm_rejects(event).unwrap();
    assert_eq!(report.moved.len(), 3);
    assert!(report.failed.is_empty(), "{:?}", report.failed);
    lib.restore(ids[2], Verdict::Keep).unwrap();
    assert!(lib.sync_sidecars().unwrap().failed.is_empty());
    // Renaming the event renames its folder: what is decided after is written there.
    let renamed = library_root.path().join("2026-05-23_Bay egrets");
    assert!(lib.rename_event(event, "Bay egrets", &renamed).unwrap());
    lib.decide(ids[5], Change::Stars(4), Source::User).unwrap();
    assert!(lib.sync_sidecars().unwrap().failed.is_empty());
    assert!(!folder.exists() && sidecar_path(&lib.photo(ids[5]).unwrap().path).starts_with(&renamed));

    assert_eq!(photo_hashes(library_root.path()), before, "photo bytes on disk changed");
    assert!(count(library_root.path(), ".xmp") >= sidecars_before);
    assert_eq!(count(library_root.path(), ".pickadee-tmp"), 0);
    let p1 = lib.photo(ids[1]).unwrap();
    assert!(p1.path.to_string_lossy().ends_with("-2.ARW"), "{}", p1.path.display());
    assert!(p1.path.with_extension("JPG").exists(), "the companion JPG followed with the same name");
    let xmp = fs::read_to_string(sidecar_path(&lib.photo(ids[0]).unwrap().path)).unwrap();
    assert!(xmp.contains(r#"xmp:CreatorTool="ILCE-6700 v2.00""#));
    assert!(xmp.contains(r#"xmp:Rating="-1""#));
}
