//! The `pickadee://` protocol: binary data for the page, at `http://pickadee.localhost/<route>`.
//! - `GET /thumb/<id>`: the 320 px thumbnail (JPEG)
//! - `GET /preview/<id>`: the camera's smallest JPEG at least 1600 px wide, from the read-ahead cache,
//!   else the photo's pack on this computer (packs.rs), else the library. A photo that is a JPG itself is
//!   its original; while the library is away, the smaller copy its pack has
//! - `GET /jpeg/<id>`: the full-size embedded JPEG (or the JPG itself)
//! - `GET /portrait/<id>`: the life list's 480 px square around the photo's animal (JPEG)
//! - `GET /eye/<id>`: a 320 px square of the full-size JPEG at 1:1 with the eye at its centre,
//!   upright (JPEG). The eye is `?at=x,y` (fractions, clamped) when given, else the user's mark,
//!   else the measured eye, else the middle. An `at` that isn't two finite numbers is a 400. The
//!   page may keep a crop at a given `at` for a day; one at the photo's own eye point, which can
//!   move, it asks for again. A crop already made is served even when the original is offline
//! - `GET /card/<scan>/<index>`: the 320 px thumbnail of a photo on a card, by its place in the card's
//!   scan (cards.rs); 404 when it has none
//! - `GET /shared/<id>`: posts the photo's sensor data to the page as a WebView2 shared buffer
//!   (see `shared.rs`) and answers with the timings. `?only=memory` answers 204 at once when the
//!   raw isn't decoded in memory (the page asks the library only once the photo has stayed); a
//!   read the user moved away from stops (`cache::Stopped`) and answers 409
//! - `GET /video/<id>`, `GET /vproxy/<id>`: a clip's original or its camera proxy, by byte ranges
//!   (`vserve.rs`); 404 for a clip with no proxy, 503 while the library doesn't answer
//! - `GET /vthumb/<id>`: a clip's thumbnail from the cache, or its camera thumbnail beside a found
//!   clip (copied into the cache); 404 when it has none yet
//! - `POST /vthumb/<id>?ms=<duration>`: a frame the page took of a clip with no thumbnail (JPEG,
//!   1 MB at most), kept in the cache; `ms`, the duration the page read, for a clip without one;
//!   409 (nothing kept) for a clip that has a camera thumbnail
//! - `POST /log`: appends the body to `%TEMP%\pickadee-viewer.log`, for measurements and debugging
//! - `POST /perf`: one measure (JSON) for the perf log (`perf.rs`); 400 when it isn't one
//! - `/preview` and `/shared` say where the picture came from in `X-Source` (`memory`, `pack`,
//!   `library`)
//! - `/thumb`, `/preview` and `/eye?at=` serve a picture already in the cache folder without the
//!   catalog, and whether or not the library answers;
//!   every other read of the catalog here is the image routes' read-only one (`AppState.paths`,
//!   fast-events stage A §5.1), so no route waits on a write, nor behind a screen's reads

use std::io::Write;
use std::time::Instant;

use anyhow::{Context, Result};
use pickadee_library::PhotoId;
use pickadee_library::copies::Kind;
use tauri::http::{Request, Response, StatusCode, header, response::Builder};
use tauri::{AppHandle, Manager, Runtime};

use crate::state::AppState;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Thumb(i64),
    Preview(i64),
    Jpeg(i64),
    Portrait(i64),
    Eye(i64),
    Shared(i64),
    Video(i64),
    VideoProxy(i64),
    VideoThumb(i64),
    /// A scan's id and a photo's place in it.
    Card(i64, usize),
    Log,
    Perf,
    Problem,
}

pub fn parse(path: &str) -> Option<Route> {
    let mut parts = path.trim_matches('/').split('/');
    let route = parts.next()?;
    if route == "log" {
        return Some(Route::Log);
    }
    if route == "perf" {
        return Some(Route::Perf);
    }
    if route == "problem" {
        return Some(Route::Problem);
    }
    let id: i64 = parts.next()?.parse().ok()?;
    match route {
        "thumb" => Some(Route::Thumb(id)),
        "preview" => Some(Route::Preview(id)),
        "jpeg" => Some(Route::Jpeg(id)),
        "portrait" => Some(Route::Portrait(id)),
        "eye" => Some(Route::Eye(id)),
        "card" => Some(Route::Card(id, parts.next()?.parse().ok()?)),
        "shared" => Some(Route::Shared(id)),
        "video" => Some(Route::Video(id)),
        "vproxy" => Some(Route::VideoProxy(id)),
        "vthumb" => Some(Route::VideoThumb(id)),
        _ => None,
    }
}

/// The `at=x,y` of a query: two finite numbers, clamped to 0..1; None when absent. Err (the
/// value) when present but not that: one number or three, not numbers, NaN or infinite.
pub fn at(query: Option<&str>) -> Result<Option<(f64, f64)>, String> {
    let Some(value) = query.and_then(|q| q.split('&').find_map(|pair| pair.strip_prefix("at="))) else {
        return Ok(None);
    };
    let numbers = value.split_once(',').or_else(|| value.split_once("%2C")).or_else(|| value.split_once("%2c"));
    let finite = |v: &str| v.parse::<f64>().ok().filter(|v| v.is_finite());
    match numbers.and_then(|(x, y)| finite(x).zip(finite(y))) {
        Some((x, y)) => Ok(Some((x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))),
        None => Err(value.to_string()),
    }
}

/// Whether the query asks only for what is in memory (`only=memory`).
pub fn only_memory(query: Option<&str>) -> bool {
    query.is_some_and(|q| q.split('&').any(|pair| pair == "only=memory"))
}

/// How long the page may keep an eye crop: a day when its point was given (`?at=`), since the crop
/// at a point never changes; else not without asking again, as the photo's mark or measured eye
/// can move.
pub fn eye_cache_control(at_given: bool) -> &'static str {
    if at_given { "max-age=86400" } else { "no-cache" }
}

/// What an image route says, at once, for a photo it hasn't kept while the NAS doesn't answer
/// (storage.rs): never after the share's own timeout, and no thread left waiting on it. The page
/// shows the photo as offline (`OFFLINE` starts the text).
pub const OFFLINE: &str = "offline: the library doesn't answer";

fn offline() -> Result<Response<Vec<u8>>> {
    Ok(text(StatusCode::SERVICE_UNAVAILABLE, OFFLINE.into()))
}

/// `/thumb/<id>`: from the cache folder with no catalog lock at all; a thumbnail not made yet reads
/// its photo's row from the read-only catalog, then the pack's preview, else the file.
pub(crate) fn thumb(state: &AppState, id: i64) -> Result<Response<Vec<u8>>> {
    let thumbs = state.config.lock().unwrap().thumbs();
    let jpeg = match crate::thumbs::cached(&thumbs, id) {
        Some(jpeg) => jpeg,
        None => {
            let photo = state.paths.lock().unwrap().photo(PhotoId(id))?;
            let keep = |path: &std::path::Path, jpeg: &[u8]| {
                state.packs.keep(Kind::Thumb, path, photo.event.0, jpeg);
            };
            if let Some(preview) = state.packs.preview(id).or_else(|| state.packs.small(id)) {
                let jpeg = pickadee_engine::pack::thumb(&preview, photo.orientation)?;
                keep(&thumbs.join(format!("{id}.jpg")), &jpeg);
                jpeg
            } else if crate::storage::away(state, &photo.path) {
                return offline();
            } else {
                let _screen = state.packs.for_screen();
                crate::thumbs::thumbnail(&thumbs, id, &photo.path, photo.orientation, &keep)?
            }
        }
    };
    Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, "max-age=86400").body(jpeg)?)
}

/// `/preview/<id>`: from memory, else from the photo's pack, with no catalog lock at all; else the
/// library, unless it is away. A photo that is a JPG itself has only a smaller copy in its pack: the
/// viewer shows it at 1:1 from this route, so the original is what it gets while the library answers.
pub(crate) fn preview(state: &AppState, id: i64) -> Result<Response<Vec<u8>>> {
    let answer = |from: &str, jpeg: Vec<u8>| Ok(base(StatusCode::OK, "image/jpeg").header("X-Source", from).body(jpeg)?);
    if !state.previews.contains(&id) {
        if let Some(jpeg) = state.packs.preview(id) {
            return answer("pack", jpeg);
        }
        if crate::storage::away(state, &crate::state::photo_path(&state.paths, id)?) {
            return match state.packs.small(id) {
                Some(jpeg) => answer("pack", jpeg),
                None => offline(),
            };
        }
        return answer("library", state.previews.get(&id)?.as_ref().clone());
    }
    answer("memory", state.previews.get(&id)?.as_ref().clone())
}

/// `/eye/<id>`: a crop at a given point (`?at=`) already made is served with no catalog lock; the
/// photo's own eye point, and a crop to make, read the read-only catalog. Each inset's time goes
/// to the perf log (stage 0).
pub(crate) fn eye(state: &AppState, id: i64, query: Option<&str>) -> Result<Response<Vec<u8>>> {
    let start = Instant::now();
    let given = match at(query) {
        Ok(given) => given,
        Err(value) => return Ok(text(StatusCode::BAD_REQUEST, format!("at={value} is not two numbers"))),
    };
    let (thumbs, data) = {
        let config = state.config.lock().unwrap();
        (config.thumbs(), config.data.clone())
    };
    let cache = eye_cache_control(given.is_some());
    if let Some(point) = given
        && let Some(jpeg) = crate::eyecrop::cached(&thumbs, id, point)
    {
        crate::perf::host(&data, "inset", start, "pack");
        return Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, cache).body(jpeg)?);
    }
    let (photo, point) = {
        let lib = state.paths.lock().unwrap();
        let photo = lib.photo(PhotoId(id))?;
        let point = match given {
            Some(point) => point,
            None => crate::eyecrop::eye_point(&lib, PhotoId(id))?,
        };
        (photo, point)
    };
    // A crop already made needs no original: an offline drive keeps its insets, and a slow
    // network path isn't asked whether the file is there.
    let (jpeg, from) = match crate::eyecrop::cached(&thumbs, id, point) {
        Some(jpeg) => (jpeg, "pack"),
        None if crate::storage::away(state, &photo.path) => return offline(),
        None => match photo.path.try_exists() {
            Ok(true) => {
                let _screen = state.packs.for_screen();
                let keep = |path: &std::path::Path, jpeg: &[u8]| {
                    state.packs.keep(Kind::Eye, path, photo.event.0, jpeg);
                };
                (crate::eyecrop::eye_crop(&thumbs, id, &photo.path, photo.orientation, point, &keep)?, "library")
            }
            Ok(false) => {
                return Ok(text(StatusCode::NOT_FOUND, format!("{} is not there", photo.path.display())));
            }
            // Can't tell (the share stopped answering): the NAS is looked at again.
            Err(_) => {
                state.storage.check_soon();
                return offline();
            }
        },
    };
    crate::perf::host(&data, "inset", start, from);
    Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, cache).body(jpeg)?)
}

/// `/vthumb/<id>` (GET): the cached thumbnail, else the camera's beside a found clip, kept.
fn video_thumb(state: &AppState, id: i64) -> Result<Response<Vec<u8>>> {
    let thumbs = state.config.lock().unwrap().thumbs();
    let cached = thumbs.join("videos").join(format!("{id}.jpg"));
    let jpeg_of = |jpeg: Vec<u8>| Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, "max-age=86400").body(jpeg)?);
    if let Ok(jpeg) = std::fs::read(&cached) {
        return jpeg_of(jpeg);
    }
    let camera = state.paths.lock().unwrap().video(pickadee_library::VideoId(id))?.thumb;
    let Some(camera) = camera else { return Ok(text(StatusCode::NOT_FOUND, format!("clip {id} has no thumbnail yet"))) };
    if crate::storage::away(state, &camera) {
        return offline();
    }
    if !crate::thumbs::keep_video_thumb(&thumbs, id, &camera) {
        return Ok(text(StatusCode::NOT_FOUND, format!("{} can't be read", camera.display())));
    }
    jpeg_of(std::fs::read(&cached)?)
}

/// `/vthumb/<id>` (POST): a frame the page took, kept as the clip's thumbnail; `?ms=` its duration.
fn video_frame(state: &AppState, id: i64, request: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>> {
    let body = request.body();
    if body.len() > 1024 * 1024 || !body.starts_with(&[0xFF, 0xD8]) {
        return Ok(text(StatusCode::BAD_REQUEST, "a JPEG of 1 MB at most".into()));
    }
    // A clip with a camera thumbnail keeps it: a frame the page took while that thumbnail couldn't be
    // read (the library away, a 503) never takes its place.
    if state.paths.lock().unwrap().video(pickadee_library::VideoId(id))?.thumb.is_some() {
        return Ok(text(StatusCode::CONFLICT, format!("clip {id} has the camera's thumbnail")));
    }
    let dir = state.config.lock().unwrap().thumbs().join("videos");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(format!("{id}.jpg")), body)?;
    let ms = request.uri().query().and_then(|q| q.split('&').find_map(|p| p.strip_prefix("ms="))).and_then(|v| v.parse::<i64>().ok());
    if let Some(ms) = ms.filter(|ms| *ms > 0) {
        // The frame is kept already: a busy writer just means the next play tells the duration again.
        if let Ok(lib) = state.library.try_lock()
            && let Err(e) = lib.set_video_duration(pickadee_library::VideoId(id), ms)
        {
            eprintln!("the duration of clip {id} wasn't kept: {e:#}");
        }
    }
    Ok(text(StatusCode::OK, "kept".into()))
}

/// The photo to keep as unreadable when the picture at `path` is one Pickadee can't read. Not for its
/// sensor data (`shared`): the camera's JPEG still shows.
fn without_picture(path: &str) -> Option<i64> {
    match parse(path)? {
        Route::Thumb(id) | Route::Preview(id) | Route::Jpeg(id) => Some(id),
        _ => None,
    }
}

pub fn handle<R: Runtime>(app: &AppHandle<R>, label: &str, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    route(app, label, request).unwrap_or_else(|e| {
        // A .jpg that isn't a JPEG: nothing to do with the NAS, and the same every time.
        if let Some(why) = crate::unreadable::in_chain(&e) {
            if let Some(id) = without_picture(request.uri().path()) {
                crate::unreadable::remember(&app.state::<AppState>().library, id, &why);
            }
            return text(StatusCode::UNSUPPORTED_MEDIA_TYPE, why);
        }
        // A photo's file failed: the NAS is looked at now, so a share that went away shows at once.
        app.state::<AppState>().storage.check_soon();
        text(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    })
}

fn route<R: Runtime>(app: &AppHandle<R>, label: &str, request: &Request<Vec<u8>>) -> Result<Response<Vec<u8>>> {
    let state = app.state::<AppState>();
    let away = |path: &std::path::Path| crate::storage::away(&state, path);
    match parse(request.uri().path()) {
        // The developer screens' log: the installed page has no use for it.
        Some(Route::Log) if tauri::is_dev() => log(request.body()),
        Some(Route::Perf) => perf(&state, request.body()),
        Some(Route::Problem) => problem(app, &state, request.body()),
        Some(Route::Thumb(id)) => thumb(&state, id),
        Some(Route::Preview(id)) => preview(&state, id),
        Some(Route::Jpeg(id)) => {
            let path = crate::state::photo_path(&state.paths, id)?;
            if away(&path) {
                return offline();
            }
            // Kept by the page: a HEIF photo's takes seconds to make.
            let jpeg = crate::state::load_full_jpeg(&path)?;
            Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, "max-age=86400").body(jpeg)?)
        }
        Some(Route::Portrait(id)) => {
            let (photo, bbox) = {
                let lib = state.paths.lock().unwrap();
                (lib.photo(PhotoId(id))?, crate::lifelist::subject_box(&lib, PhotoId(id))?)
            };
            let thumbs = state.config.lock().unwrap().thumbs();
            let made = thumbs.join("portraits").join(crate::portrait::file_name(id, bbox)).is_file();
            if !made && away(&photo.path) {
                return offline();
            }
            let keep = |path: &std::path::Path, jpeg: &[u8]| {
                state.packs.keep(Kind::Portrait, path, photo.event.0, jpeg);
            };
            let jpeg = crate::portrait::portrait(&thumbs, id, &photo.path, photo.orientation, bbox, &keep)?;
            Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, "max-age=86400").body(jpeg)?)
        }
        Some(Route::Card(scan, index)) => match state.cards.thumb(scan, index) {
            Ok(jpeg) => {
                Ok(base(StatusCode::OK, "image/jpeg").header(header::CACHE_CONTROL, "max-age=86400").body(jpeg)?)
            }
            Err(e) => Ok(text(StatusCode::NOT_FOUND, format!("{e:#}"))),
        },
        Some(Route::Eye(id)) => eye(&state, id, request.uri().query()),
        Some(route @ (Route::Video(id) | Route::VideoProxy(id))) => {
            let v = state.paths.lock().unwrap().video(pickadee_library::VideoId(id))?;
            let path = match route {
                Route::VideoProxy(_) => match v.proxy {
                    Some(p) => p,
                    None => return Ok(text(StatusCode::NOT_FOUND, format!("clip {id} has no proxy"))),
                },
                _ => v.path,
            };
            if away(&path) {
                return offline();
            }
            let range = request.headers().get(header::RANGE).and_then(|r| r.to_str().ok());
            crate::vserve::serve(&path, range)
        }
        Some(Route::VideoThumb(id)) if request.method() == tauri::http::Method::POST => video_frame(&state, id, request),
        Some(Route::VideoThumb(id)) => video_thumb(&state, id),
        Some(Route::Shared(id)) => {
            let start = Instant::now();
            let cached = state.raws.contains(&id);
            // Moving through photos: only a raw already in memory, at once.
            if !cached && only_memory(request.uri().query()) {
                return Ok(base(StatusCode::NO_CONTENT, "text/plain; charset=utf-8").body(Vec::new())?);
            }
            let path = crate::state::photo_path(&state.paths, id)?;
            if !cached && away(&path) && state.packs.local_raw(id, &path, false).is_none() {
                return offline();
            }
            let decoded = match state.raws.get(&id) {
                Ok(decoded) => decoded,
                // The user moved on: no failure of the photo, and the NAS isn't looked at.
                Err(e) if e.is::<crate::cache::Stopped>() => return Ok(text(StatusCode::CONFLICT, format!("{e:#}"))),
                Err(e) => return Err(e),
            };
            let wait_ms = ms(start);
            let decoded_local = decoded.local;
            let orientation = state.paths.lock().unwrap().photo(PhotoId(id))?.orientation;
            let copy_ms = crate::shared::post(app, label, id, orientation, decoded)?;
            Ok(base(StatusCode::OK, "text/plain; charset=utf-8")
                .header("X-Source", if !cached && decoded_local { "window" } else { source(cached) })
                .header("X-Wait-Ms", wait_ms)
                .header("X-Copy-Ms", copy_ms)
                .body(b"posted".to_vec())?)
        }
        Some(Route::Log) | None => Ok(text(StatusCode::NOT_FOUND, format!("unknown route {}", request.uri().path()))),
    }
}

fn log(body: &[u8]) -> Result<Response<Vec<u8>>> {
    let path = std::env::temp_dir().join("pickadee-viewer.log");
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&path).context("opening the log")?;
    file.write_all(body)?;
    file.write_all(b"\n")?;
    Ok(text(StatusCode::OK, path.display().to_string()))
}

/// A measure from the page, into the perf log. A body that isn't one is a 400; a log that can't be
/// written is an error like any other.
fn perf(state: &AppState, body: &[u8]) -> Result<Response<Vec<u8>>> {
    let m = match crate::perf::from_page(body).and_then(|m| m.check().map(|()| m)) {
        Ok(m) => m,
        Err(e) => return Ok(text(StatusCode::BAD_REQUEST, format!("{e:#}"))),
    };
    let data = state.config.lock().unwrap().data.clone();
    // Not `?`: the route's error path probes the NAS, which is meant for photo files.
    match crate::perf::record(&data, m, chrono::Local::now()) {
        Ok(()) => Ok(text(StatusCode::OK, "recorded".into())),
        Err(e) => Ok(text(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))),
    }
}

/// A problem from the page, into the problems log. One it doesn't take is a 400, without saying
/// back what was in it.
fn problem<R: Runtime>(app: &AppHandle<R>, state: &AppState, body: &[u8]) -> Result<Response<Vec<u8>>> {
    // The page's scripts are the ones built into the app; the developer server's aren't.
    let ours = |script: &str| {
        tauri::is_dev() || app.asset_resolver().iter().any(|(path, _)| path.rsplit('/').next() == Some(script))
    };
    match crate::problems::from_page(body, ours).and_then(|p| p.check().map(|()| p)) {
        Ok(p) => {
            let data = state.config.lock().unwrap().data.clone();
            crate::problems::note(&data, p);
            Ok(text(StatusCode::OK, "noted".into()))
        }
        Err(_) => Ok(text(StatusCode::BAD_REQUEST, "not a problem the log takes".into())),
    }
}

pub(crate) fn base(status: StatusCode, content_type: &str) -> Builder {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_EXPOSE_HEADERS, "*")
}

pub(crate) fn text(status: StatusCode, message: String) -> Response<Vec<u8>> {
    base(status, "text/plain; charset=utf-8").body(message.into_bytes()).expect("static headers are valid")
}

pub(crate) fn ms(start: Instant) -> String {
    format!("{:.1}", start.elapsed().as_secs_f64() * 1000.0)
}

/// Where a raw came from, for `X-Source` and the perf log: the read-ahead's memory or the library
/// (stage C adds the raw window).
pub(crate) fn source(cached: bool) -> &'static str {
    if cached { "memory" } else { "library" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    /// `f` on another thread while this one holds every catalog lock: an answer within 5 s means
    /// the route took none.
    fn without_the_catalog(
        state: &Arc<AppState>,
        f: fn(&AppState) -> Result<Response<Vec<u8>>>,
    ) -> (StatusCode, Vec<u8>) {
        let _writer = state.library.lock().unwrap();
        let _reader = state.reader.lock().unwrap();
        let _paths = state.paths.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let s = Arc::clone(state);
        std::thread::spawn(move || {
            let answer = f(&*s).map(|r| (r.status(), r.into_body())).map_err(|e| format!("{e:#}"));
            let _ = tx.send(answer);
        });
        rx.recv_timeout(Duration::from_secs(5)).expect("the route waited on a catalog lock").unwrap()
    }

    #[test]
    fn a_cached_thumbnail_and_inset_need_no_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(crate::state::tests::open_in(&dir.path().join("data")));
        let thumbs = state.config.lock().unwrap().thumbs();
        std::fs::create_dir_all(thumbs.join("eyes")).unwrap();
        std::fs::write(thumbs.join("42.jpg"), b"thumb").unwrap();
        std::fs::write(thumbs.join("eyes").join(crate::eyecrop::file_name(42, (0.5, 0.25))), b"inset").unwrap();
        assert_eq!(without_the_catalog(&state, |s| thumb(s, 42)), (StatusCode::OK, b"thumb".to_vec()));
        assert_eq!(
            without_the_catalog(&state, |s| eye(s, 42, Some("at=0.5,0.25"))),
            (StatusCode::OK, b"inset".to_vec())
        );
    }

    /// An event with one raw and one JPG photo, neither file there, the library away, and the first
    /// look at it done.
    fn away_with_two(dir: &std::path::Path) -> (Arc<AppState>, i64, i64) {
        let state = Arc::new(crate::state::tests::open_in(&dir.join("data")));
        let folder = dir.join("library").join("2026_Egrets");
        let (raw, jpg) = {
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
            let event = lib.create_event("Egrets", &folder, day, day).unwrap();
            let add = |name: &str| {
                lib.add_photo(&pickadee_library::NewPhoto::new(event, folder.join(name), name, 1, 2)).unwrap().0
            };
            (add("DSC00001.ARW"), add("DSC00002.JPG"))
        };
        state.storage.set_offline(true);
        (state, raw, jpg)
    }

    #[test]
    fn a_packs_pictures_are_served_while_the_library_is_away() {
        let dir = tempfile::tempdir().unwrap();
        let (state, raw, jpg) = away_with_two(dir.path());
        let places = state.packs.places();
        for id in [raw, jpg] {
            assert_eq!(preview(&state, id).unwrap().status(), StatusCode::SERVICE_UNAVAILABLE, "no pack yet");
            assert_eq!(thumb(&state, id).unwrap().status(), StatusCode::SERVICE_UNAVAILABLE);
        }
        let mut jpeg = Vec::new();
        let img = image::RgbImage::from_pixel(1616, 1080, image::Rgb([90, 120, 90]));
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&img).unwrap();
        pickadee_engine::pack::save(&places.preview(raw), &jpeg).unwrap();
        pickadee_engine::pack::save(&places.small(jpg), &jpeg).unwrap();
        for id in [raw, jpg] {
            let answer = preview(&state, id).unwrap();
            assert_eq!((answer.status(), &answer.headers()["X-Source"]), (StatusCode::OK, &"pack".parse().unwrap()));
            assert_eq!(answer.body(), &jpeg);
            assert_eq!(thumb(&state, id).unwrap().status(), StatusCode::OK, "made from the pack's preview");
            assert!(places.thumb(id).exists());
        }
    }

    #[test]
    fn a_packed_preview_needs_no_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(crate::state::tests::open_in(&dir.path().join("data")));
        pickadee_engine::pack::save(&state.packs.places().preview(42), b"preview").unwrap();
        assert_eq!(without_the_catalog(&state, |s| preview(s, 42)), (StatusCode::OK, b"preview".to_vec()));
    }

    #[test]
    fn a_jpg_photo_is_its_original_while_the_library_answers() {
        let dir = tempfile::tempdir().unwrap();
        let (state, _, jpg) = away_with_two(dir.path());
        state.storage.set_offline(false);
        pickadee_engine::pack::save(&state.packs.places().small(jpg), b"small").unwrap();
        let original = dir.path().join("library").join("2026_Egrets").join("DSC00002.JPG");
        std::fs::create_dir_all(original.parent().unwrap()).unwrap();
        std::fs::write(&original, [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]).unwrap();
        let answer = preview(&state, jpg).unwrap();
        assert_eq!(&answer.headers()["X-Source"], "library");
        assert_eq!(answer.body()[..], [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3]);
        assert!(!state.packs.places().preview(jpg).exists(), "an original is never kept as a preview");
    }

    #[test]
    fn a_thumbnail_to_make_doesnt_wait_behind_a_screens_read() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(crate::state::tests::open_in(&dir.path().join("data")));
        let folder = dir.path().join("library").join("2026_Egrets");
        let id = {
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
            let event = lib.create_event("Egrets", &folder, day, day).unwrap();
            let p = pickadee_library::NewPhoto::new(event, folder.join("DSC00001.ARW"), "DSC00001.ARW", 1, 2);
            lib.add_photo(&p).unwrap().0
        };
        let _screen = state.reader.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let s = Arc::clone(&state);
        std::thread::spawn(move || {
            let _ = tx.send(thumb(&s, id).map(|r| r.status()).map_err(|e| format!("{e:#}")));
        });
        let answer = rx.recv_timeout(Duration::from_secs(5)).expect("the route waited on the screen's read");
        assert!(answer.is_err(), "no such file, but an answer: {answer:?}");
    }

    #[test]
    fn a_page_frame_never_replaces_a_camera_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let state = Arc::new(crate::state::tests::open_in(&dir.path().join("data")));
        let folder = dir.path().join("library").join("2026_Bay");
        let (found, plain) = {
            let lib = state.library.lock().unwrap();
            let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 28).unwrap();
            let event = lib.create_event("Bay", &folder, day, day).unwrap();
            let clip = |name: &str| pickadee_library::NewVideo {
                event,
                path: folder.join("camera").join("CLIP").join(name),
                original_name: name.into(),
                captured: None,
                captured_ms: None,
                camera: None,
                lens: None,
                duration_ms: None,
                size: 1,
                xxh64: 0,
                proxy: None,
                sidecar: None,
            };
            let thumb = folder.join("camera").join("THMBNL").join("C0001T01.JPG");
            (lib.add_found_video(&clip("C0001.MP4"), Some(&thumb)).unwrap(), lib.add_found_video(&clip("C0002.MP4"), None).unwrap())
        };
        let post = |id: pickadee_library::VideoId| {
            let request = Request::builder().method("POST").uri(format!("http://pickadee.localhost/vthumb/{}", id.0)).body(vec![0xFF, 0xD8, 0xFF, 0xD9]).unwrap();
            video_frame(&state, id.0, &request).unwrap().status()
        };
        let cached = |id: pickadee_library::VideoId| state.config.lock().unwrap().thumbs().join("videos").join(format!("{}.jpg", id.0));
        assert_eq!(post(found), StatusCode::CONFLICT);
        assert!(!cached(found).exists(), "nothing kept for a clip with a camera thumbnail");
        assert_eq!(post(plain), StatusCode::OK);
        assert!(cached(plain).exists());
    }

    #[test]
    fn the_query_decides_the_eye() {
        assert_eq!(at(Some("at=0.25,0.5")), Ok(Some((0.25, 0.5))));
        assert_eq!(at(Some("v=1&at=0.25%2C0.5")), Ok(Some((0.25, 0.5))));
        assert_eq!(at(Some("at=0.25%2c0.5")), Ok(Some((0.25, 0.5))));
        assert_eq!(at(Some("at=-1,2")), Ok(Some((0.0, 1.0))), "clamped");
        assert_eq!(at(Some("other=1")), Ok(None), "absent: the photo's own eye point");
        assert_eq!(at(None), Ok(None));
    }

    #[test]
    fn a_malformed_eye_point_is_refused() {
        for bad in ["x,0.5", "0.5", "", "0.1,0.2,0.3", "0.1%2C0.2,0.3", "NaN,0.5", "0.5,inf", "-infinity,0.5"] {
            assert_eq!(at(Some(&format!("at={bad}"))), Err(bad.to_string()), "{bad}");
        }
    }

    #[test]
    fn only_a_crop_at_a_given_point_is_kept_for_a_day() {
        assert_eq!(eye_cache_control(true), "max-age=86400");
        assert_eq!(eye_cache_control(false), "no-cache", "the mark or the measured eye can move");
    }

    /// A raw whose sensor data can't be decoded still shows the camera's JPEG: looking at it hides nothing.
    #[test]
    fn a_raw_not_decoded_is_no_photo_without_a_picture() {
        for path in ["/thumb/7", "/preview/7", "/jpeg/7"] {
            assert_eq!(without_picture(path), Some(7), "{path}");
        }
        assert_eq!(without_picture("/shared/7"), None);
    }

    #[test]
    fn parses_routes() {
        assert_eq!(parse("/thumb/12"), Some(Route::Thumb(12)));
        assert_eq!(parse("/preview/3"), Some(Route::Preview(3)));
        assert_eq!(parse("/shared/7"), Some(Route::Shared(7)));
        assert_eq!(parse("/jpeg/5"), Some(Route::Jpeg(5)));
        assert_eq!(parse("/portrait/42"), Some(Route::Portrait(42)));
        assert_eq!(parse("/portrait/"), None);
        assert_eq!(parse("/card/3/17"), Some(Route::Card(3, 17)));
        assert_eq!(parse("/card/3"), None);
        assert_eq!(parse("/card/E:/DCIM"), None, "a place in a scan, never a path");
        assert_eq!(parse("/eye/42"), Some(Route::Eye(42)));
        assert_eq!(parse("/video/3"), Some(Route::Video(3)));
        assert_eq!(parse("/vproxy/3"), Some(Route::VideoProxy(3)));
        assert_eq!(parse("/vthumb/3"), Some(Route::VideoThumb(3)));
        assert_eq!(parse("/log"), Some(Route::Log));
        assert_eq!(parse("/perf"), Some(Route::Perf));
        assert_eq!(parse("/problem"), Some(Route::Problem));
        assert_eq!(parse("/thumb/x"), None);
        assert_eq!(parse("/raw/1"), None);
        assert_eq!(parse("/"), None);
    }

    #[test]
    fn only_a_raw_in_memory_is_asked_for_with_only_memory() {
        assert!(only_memory(Some("only=memory")));
        assert!(only_memory(Some("v=2&only=memory")));
        assert!(!only_memory(Some("only=memoryx")));
        assert!(!only_memory(None));
    }

    #[test]
    fn a_picture_says_where_it_came_from() {
        assert_eq!(source(true), "memory");
        assert_eq!(source(false), "library");
    }
}
