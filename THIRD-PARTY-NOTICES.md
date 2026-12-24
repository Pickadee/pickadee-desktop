# Third-party notices

Pickadee is under the GNU Affero General Public License v3.0 only (see `LICENSE`). It is built from, and reads, the work of others listed here. Each keeps its own licence.

Models and data sets are not in the installers today: they sit in a `models` folder set up apart from the app. They are listed because the app uses them. Pickadee's own bird eye model is the exception: it is built into the program.

## Models

Each model's own licence allows giving it out and using it for any purpose. "Trained on" says what is known of the photos it learned from: some were shared by their owners under non-commercial terms. No photo is in a model or comes with it.

| Model | Used for | Weights | Trained on | Status |
|---|---|---|---|---|
| Ultralytics YOLO11s, YOLO26s, YOLOE-26s (`models/detect`) | Finding animals | AGPL-3.0 (Ultralytics) | COCO and others, by Ultralytics. COCO's photos come from Flickr, under each owner's licence, some of them non-commercial | Fine in an AGPL app. Not usable in a closed add-on |
| Pickadee's own (`crates/pickadee-engine/learned_eye.json`) | Bird eyes, on what SigLIP 2 sees | AGPL-3.0, as Pickadee | The Pickadee author's own photos and marks | Fine |
| imageomics BioCLIP 2, ONNX by Lumilio-Photos (`models/species/bioclip-2`) | Species | MIT | TreeOfLife-200M: photos from GBIF, EOL, BIOSCAN and FathomNet, each under its owner's licence, from CC0 to non-commercial ones (CC BY-NC, CC BY-NC-SA, CC BY-NC-ND) | The model's licence is free; part of its training photos' is not |
| Google SpeciesNet v4.0.3b, ONNX by sasakiuri (`models/species/speciesnet-4.0.3b`) | Species | Apache-2.0 | Camera-trap photos, by Google | Fine |
| Google SigLIP 2 base 16/384 (`models/scene`) | Scene search, bird eyes | Apache-2.0 | WebLI, by Google | Fine |

## Data

| Data | Where | Licence | Attribution |
|---|---|---|---|
| IOC World Bird List 15.2, multilingual | the birds in `models/species/names.json` | CC BY 4.0 | Gill, F., D. Donsker & P. Rasmussen (Eds). IOC World Bird List. worldbirdnames.org |
| Species recorded in each country, with counts | `bioclip-2.regions.json` | CC0 1.0 and CC BY 4.0 records only | GBIF (gbif.org) and the publishers of its records, most of them from eBird, Cornell Lab of Ornithology. Counted by `tools/export_species_regions_gbif.py` |
| Extinct species | `bioclip-2.regions.json` | CC0 1.0 | Wikidata (wikidata.org) |
| French and Chinese names of the other animals | `models/species/names.json` | CC0 1.0 | Wikidata (wikidata.org) |
| GeoNames places | `models/species/places.json` | CC BY 4.0 | GeoNames (geonames.org) |
| Species guide: what to look for on each species | `crates/pickadee-engine/guide.json`, `tools/guide` | AGPL-3.0, as Pickadee | Written for Pickadee, with the English Wikipedia articles on the species (en.wikipedia.org, CC BY-SA 4.0) as a reference |
| pycountry country names | `models/species/places.json` | LGPL-2.1 (data from Debian iso-codes) | pycountry, iso-codes |

## Code ported from other projects

- **Bursty** (`crates/pickadee-ingest`) is an earlier project by the Pickadee author, relicensed here under the AGPL.
- Ideas from **Project Kestrel** (AGPL-3.0) were tested (`docs/superpowers/engine/kestrel-experiments.md`). No code was copied.

## Fonts

Built into the pages through the Fontsource packages, all under the SIL Open Font License 1.1 (openfontlicense.org):

- **Inter**, Copyright the Inter Project Authors (github.com/rsms/inter)
- **JetBrains Mono**, Copyright the JetBrains Mono Project Authors (github.com/JetBrains/JetBrainsMono)
- **Space Grotesk**, Copyright the Space Grotesk Project Authors (github.com/floriankarsten/space-grotesk)

The OFL asks that its notice travel with the fonts: it is in `THIRD-PARTY-LICENCES.txt`, with the text of every package's licence. The installer puts both files in the app's folder.

## Built into the programs

ONNX Runtime (MIT, Microsoft) is linked into the programs through the `ort` crate's prebuilt binaries. It uses the DirectML that comes with Windows: Pickadee does not ship `DirectML.dll`. If it ever does, Microsoft's DirectML licence (1.15.4) allows giving the file out inside an application for Windows, not on its own.

rawler (LGPL-2.1) decodes raws. Its full source is public and so is Pickadee's, which meets the LGPL's relinking condition.

The tables below list every Rust crate and npm package built into the programs.

<!-- packages:start -->
<!-- Written by tools/third_party_licences.py. Do not edit by hand. -->

### Rust crates (400)

| Licence | Count | Packages |
|---|---|---|
| MIT OR Apache-2.0 | 205 | ahash 0.8.12, allocator-api2 0.2.21, anyhow 1.0.104, backtrace 0.3.77, base64 0.22.1, base64 0.23.1, bitflags 2.13.2, block-buffer 0.10.4, camino 1.2.6, cargo-platform 0.1.9, cfg-if 1.0.5, chrono 0.4.45, cookie 0.18.4, cpufeatures 0.2.17, crc32fast 1.5.4, crossbeam-channel 0.5.17, crossbeam-deque 0.8.8, crossbeam-epoch 0.9.21, crossbeam-utils 0.8.23, crypto-common 0.1.7, dary_heap 0.3.9, defmt 1.2.0, defmt-macros 1.2.0, defmt-parser 1.1.0, deranged 0.5.9, derive_builder 0.20.2, derive_builder_core 0.20.2, derive_builder_macro 0.20.2, digest 0.10.7, dirs 6.0.0, dirs 7.0.0, dirs-sys 0.5.0, displaydoc 0.2.7, dtoa 1.0.11, dyn-clone 1.0.20, either 1.19.0, enumn 0.1.14, erased-serde 0.4.11, eyre 0.6.14, fdeflate 0.3.7, flate2 1.1.11, form_urlencoded 1.2.3, futures-channel 0.3.34, futures-core 0.3.34, futures-io 0.3.34, futures-macro 0.3.34, futures-sink 0.3.34, futures-task 0.3.34, futures-util 0.3.34, getrandom 0.2.17, getrandom 0.3.4, getrandom 0.4.3, glob 0.3.4, half 2.7.1, hashbrown 0.12.3, hashbrown 0.16.1, hashbrown 0.17.1, hashlink 0.12.2, heck 0.5.0, hex 0.4.3, html5ever 0.39.0, http 1.5.0, httparse 1.10.1, idna 1.1.0, image 0.25.10, indenter 0.3.4, ipnet 2.12.2, itertools 0.14.0, itoa 1.0.18, jsonptr 0.7.1, jxl-bitstream 1.1.0, jxl-coding 1.0.1, jxl-color 0.11.0, jxl-frame 0.13.3, jxl-grid 0.6.2, jxl-image 0.13.0, jxl-jbr 0.2.1, jxl-modular 0.11.3, jxl-oxide 0.12.6, jxl-oxide-common 1.0.0, jxl-render 0.12.4, jxl-threadpool 1.0.0, jxl-vardct 0.11.1, keyboard-types 0.8.3, lazy_static 1.5.1, libc 0.2.191, lock_api 0.4.14, log 0.4.35, markup5ever 0.39.0, memmap2 0.9.12, mime 0.3.18, monostate 0.1.18, monostate-impl 0.1.18, multiversion 0.9.2, multiversion-macros 0.9.2, native-tls 0.2.18, ndarray 0.17.2, num 0.4.3, num-bigint 0.4.8, num-complex 0.4.6, num-conv 0.2.2, num-integer 0.1.47, num-iter 0.1.46, num-rational 0.4.2, num-traits 0.2.19, once_cell 1.21.4, ort 2.0.0-rc.15, ort-sys 2.0.0-rc.15, parking_lot 0.12.5, parking_lot_core 0.9.12, paste 1.0.15, pastey 0.2.3, percent-encoding 2.3.2, png 0.18.1, powerfmt 0.2.1, ppv-lite86 0.2.21, proc-macro-crate 3.5.0, proc-macro2 1.0.107, quote 1.0.47, rand 0.9.5, rand_chacha 0.9.0, rand_core 0.9.5, rayon 1.12.0, rayon-core 1.13.0, ref-cast 1.0.27, ref-cast-impl 1.0.27, regex 1.13.1, regex-automata 0.4.18, regex-syntax 0.8.11, reqwest 0.13.5, rle-decode-fast 1.0.3, rustls-pki-types 1.15.1, rustls-platform-verifier 0.7.1, rustversion 1.0.23, scopeguard 1.2.0, semver 1.0.28, serde 1.0.229, serde-untagged 0.1.9, serde_core 1.0.229, serde_derive 1.0.229, serde_derive_internals 0.29.1, serde_json 1.0.157, serde_repr 0.1.21, serde_spanned 0.6.9, serde_spanned 1.1.3, serde_with 3.24.0, serde_with_macros 3.24.0, serialize-to-javascript 0.1.2, serialize-to-javascript-impl 0.1.2, servo_arc 0.4.3, sha2 0.10.9, siphasher 1.0.4, smallvec 1.16.5, socket2 0.6.5, softbuffer 0.4.8, stable_deref_trait 1.2.1, static_assertions 1.1.0, string_cache 0.9.0, syn 2.0.119, syn 3.0.9, tempfile 3.27.0, tendril 0.5.1, thiserror 2.0.21, thiserror-impl 2.0.21, time 0.3.55, time-core 0.1.9, time-macros 0.2.32, tokio-rustls 0.26.6, toml 0.8.23, toml 1.2.1+spec-1.1.0, toml_datetime 0.6.11, toml_datetime 1.1.3+spec-1.1.0, toml_edit 0.22.27, toml_edit 0.25.19+spec-1.1.0, toml_parser 1.1.5+spec-1.1.0, toml_write 0.1.2, toml_writer 1.2.0+spec-1.1.0, tray-icon 0.25.1, typed-path 0.13.0, typeid 1.0.3, typenum 1.20.1, unicode-segmentation 1.13.3, unicode_categories 0.1.1, ureq 2.12.1, ureq 3.5.1, ureq-proto 0.7.1, url 2.5.9, utf8-zero 0.8.1, web-time 1.1.0, web_atoms 0.2.6, weezl 0.1.12, windows 0.62.2, windows-collections 0.3.2, windows-core 0.62.2, windows-future 0.3.2, windows-implement 0.60.2, windows-interface 0.59.3, windows-link 0.2.1, windows-numerics 0.3.1, windows-registry 0.6.1, windows-result 0.4.1, windows-strings 0.5.1, windows-sys 0.61.2, windows-threading 0.2.1, windows-version 0.1.7 |
| MIT | 66 | bytes 1.12.1, cargo_metadata 0.19.2, castaway 0.2.4, cfb 0.14.0, compact_str 0.9.1, darling 0.20.11, darling 0.24.1, darling_core 0.20.11, darling_core 0.24.1, darling_macro 0.20.11, darling_macro 0.24.1, derive_more 2.1.1, derive_more-impl 2.1.1, dom_query 0.28.0, fancy-regex 0.14.0, generic-array 0.14.7, http-body 1.1.0, http-body-util 0.1.5, hyper 1.12.0, hyper-util 0.1.21, ico 0.6.0, infer 0.22.0, libflate 2.3.2, libflate_lz77 2.3.0, libsqlite3-sys 0.39.1, minisign-verify 0.3.0, mio 1.2.4, new_debug_unreachable 1.0.6, nom 7.1.3, phf 0.13.1, phf_generator 0.13.1, phf_macros 0.13.1, phf_shared 0.13.1, plist 1.10.3, precomputed-hash 0.1.1, quick-xml 0.42.0, rusqlite 0.41.1, schannel 0.1.30, schemars 0.8.22, schemars 0.9.0, schemars 1.2.3, schemars_derive 0.8.22, simd-adler32 0.3.10, slab 0.4.12, strsim 0.11.1, synstructure 0.14.0, tauri-plugin-frame 1.1.8, tokio 1.54.1, tokio-util 0.7.20, tower 0.5.3, tower-http 0.6.11, tower-layer 0.3.3, tower-service 0.3.3, tracing 0.1.44, tracing-attributes 0.1.31, tracing-core 0.1.36, try-lock 0.2.5, urlpattern 0.6.0, want 0.3.2, webview2-com 0.39.1, webview2-com-macros 0.8.1, webview2-com-sys 0.39.1, winnow 0.7.15, winnow 1.0.5, zip 9.9.0, zmij 1.0.23 |
| Apache-2.0 OR MIT | 32 | atomic-waker 1.1.2, base64ct 1.8.3, bit-set 0.8.0, bit-vec 0.8.0, ctor 1.0.13, der 0.8.3, equivalent 1.0.3, fastrand 2.5.0, idna_adapter 1.2.2, indexmap 1.9.3, indexmap 2.14.2, md5 0.8.1, muda 0.20.0, no_std_io2 0.9.4, pem-rfc7468 1.0.0, pin-project-lite 0.2.17, rustc-hash 2.1.3, tauri 2.12.5, tauri-codegen 2.7.4, tauri-macros 2.7.4, tauri-plugin-single-instance 2.5.5, tauri-plugin-updater 2.14.1, tauri-runtime 2.12.2, tauri-runtime-wry 2.12.3, tauri-utils 2.10.2, utf8_iter 1.1.0, utf_types 1.0.0, uuid 1.29.0, window-vibrancy 0.8.1, wry 0.57.1, zeroize 1.9.1, zeroize_derive 1.5.0 |
| Unicode-3.0 | 18 | icu_collections 2.4.0, icu_locale_core 2.4.0, icu_normalizer 2.4.0, icu_normalizer_data 2.4.0, icu_properties 2.4.0, icu_properties_data 2.4.0, icu_provider 2.4.0, litemap 0.8.3, potential_utf 0.1.6, tinystr 0.8.5, writeable 0.6.4, yoke 0.8.4, yoke-derive 0.8.4, zerofrom 0.1.8, zerofrom-derive 0.1.8, zerotrie 0.2.5, zerovec 0.11.9, zerovec-derive 0.11.7 |
| MIT/Apache-2.0 | 13 | base64 0.13.1, bitflags 1.3.2, bitstream-io 4.10.0, bs58 0.5.1, fallible-iterator 0.3.0, fallible-streaming-iterator 0.1.9, ident_case 1.0.1, json-patch 4.2.0, matrixmultiply 0.3.11, minimal-lexical 0.2.1, rawpointer 0.2.1, rustc-demangle 0.1.28, unicode-normalization-alignments 0.1.12 |
| Unlicense OR MIT | 9 | aho-corasick 1.1.5, byteorder 1.5.0, byteorder-lite 0.1.0, jiff 0.2.39, jiff-core 0.1.2, jiff-tzdb 0.1.9, jiff-tzdb-platform 0.1.3, memchr 2.8.3, winapi-util 0.1.11 |
| Apache-2.0 | 5 | esaxx-rs 0.1.10, spm_precompiled 0.1.4, sync_wrapper 1.0.2, tao 0.37.2, tokenizers 0.22.2 |
| BSD-3-Clause | 5 | alloc-no-stdlib 2.0.4, alloc-no-stdlib 3.0.0, alloc-stdlib 0.2.4, alloc-stdlib 0.3.0, subtle 2.6.1 |
| MPL-2.0 | 5 | cssparser 0.37.0, cssparser-macros 0.7.1, dtoa-short 0.3.5, option-ext 0.2.0, selectors 0.38.0 |
| CDLA-Permissive-2.0 | 3 | webpki-root-certs 1.0.11, webpki-roots 0.26.11, webpki-roots 1.0.11 |
| ISC | 3 | libloading 0.8.9, rustls-webpki 0.103.16, untrusted 0.9.0 |
| MIT OR Apache-2.0 OR Zlib | 3 | raw-window-handle 0.6.2, zune-core 0.5.3, zune-jpeg 0.5.15 |
| Zlib | 3 | adler32 1.2.0, foldhash 0.2.0, zlib-rs 0.6.8 |
| Apache-2.0 OR ISC OR MIT | 2 | hyper-rustls 0.27.10, rustls 0.23.46 |
| Apache-2.0 OR MIT OR Zlib | 2 | macro_rules_attribute 0.2.3, macro_rules_attribute-proc_macro 0.2.3 |
| BSD-2-Clause OR Apache-2.0 OR MIT | 2 | zerocopy 0.8.63, zerocopy-derive 0.8.63 |
| BSD-3-Clause OR Apache-2.0 | 2 | moxcms 0.8.1, pxfm 0.1.30 |
| BSD-3-Clause OR MIT OR Apache-2.0 | 2 | num_enum 0.7.6, num_enum_derive 0.7.6 |
| BSD-3-Clause/MIT | 2 | brotli-decompressor 5.0.3, brotli-decompressor 6.3.0 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 2 | constant_time_eq 0.6.2, dunce 1.0.5 |
| MIT OR Zlib OR Apache-2.0 | 2 | miniz_oxide 0.8.9, miniz_oxide 0.9.1 |
| Unlicense/MIT | 2 | same-file 1.0.6, walkdir 2.5.0 |
| Zlib OR Apache-2.0 OR MIT | 2 | bytemuck 1.25.2, tinyvec 1.13.3 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 | unicode-ident 1.0.27 |
| 0BSD OR MIT OR Apache-2.0 | 1 | adler2 2.0.1 |
| Apache-2.0 / MIT | 1 | fnv 1.0.7 |
| Apache-2.0 AND ISC | 1 | ring 0.17.14 |
| Apache-2.0 AND MIT | 1 | dpi 0.1.2 |
| Apache-2.0 OR BSL-1.0 | 1 | ryu 1.0.23 |
| Apache-2.0/MIT | 1 | rayon-cond 0.4.0 |
| BSD-3-Clause AND MIT | 1 | brotli 9.1.1 |
| BSL-1.0 | 1 | xxhash-rust 0.8.19 |
| LGPL-2.1-only | 1 | rawler 0.8.0 |

### npm packages in the pages (7)

| Licence | Count | Packages |
|---|---|---|
| MIT | 3 | clsx 2.1.1, esm-env 1.2.2, svelte 5.57.3 |
| OFL-1.1 | 3 | @fontsource/inter 5.3.0, @fontsource/jetbrains-mono 5.3.0, @fontsource/space-grotesk 5.3.0 |
| Apache-2.0 OR MIT | 1 | @tauri-apps/api 2.12.4 |
<!-- packages:end -->

## Online services

Nothing from these is in the installer. The app asks them for data while it runs, as listed in Settings (`src-tauri/src/connections.rs`).
A few of their answers are in this repository as test data (`src-tauri/tests/fixtures/notes`): the `wiki-*.json` files hold extracts of English Wikipedia articles, under CC BY-SA 4.0, by the authors listed in each article's history.

| Service | Data licence or terms | What the app must do |
|---|---|---|
| Wikipedia and Wikidata | Wikipedia text CC BY-SA 4.0; Wikidata CC0 | Shown with "From Wikipedia · CC BY-SA" |
| GitHub (updates) | GitHub terms | Nothing |
