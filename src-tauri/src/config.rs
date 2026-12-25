//! Settings (spec §5.2): `config.toml` in Pickadee's settings folder, `%APPDATA%\Pickadee` on
//! Windows and `~/Library/Application Support/Pickadee` on macOS (`PICKADEE_CONFIG` points a
//! developer run elsewhere). Everything large lives in the data folder on this computer; the
//! library is the events folder, on a NAS or a drive. No file and no event in the catalog yet
//! means a first run (plan shell-a).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use pickadee_engine::suggest::Choice;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The events folder on the NAS.
    pub library: PathBuf,
    /// Catalog, caches and backups, on this computer.
    pub data: PathBuf,
    /// Keepers at or above this ISO go to DxO PureRAW (hand-off spec 2026-11-18 §3.1).
    pub iso_cutoff: u32,
    pub accent: String,
    /// The engine's models (detector, eye, species and country lists). An installed
    /// Pickadee has none beside its exe, so it reads them here; `PICKADEE_MODELS` wins over it.
    pub models: PathBuf,
    /// Lightroom's library file (`Managed Catalog.wfindex`); empty: the newest one under
    /// `%LOCALAPPDATA%\Adobe\Lightroom CC\Data`.
    pub lightroom_library: PathBuf,
    /// Where PureRAW writes its DNGs when that isn't inside the event folders (which are searched
    /// at any depth anyway); empty: none. Its DNGs of an event's photos count as back from DxO.
    pub dxo_output: PathBuf,
    /// Pickadee writes stars, verdicts and species to XMP sidecars beside the photos, in every event;
    /// off, decisions stay in the catalog until it is on again (Settings, Library).
    pub write_sidecars: bool,
    /// A card's videos are imported with its photos, into a `Video` folder beside them; off, they
    /// stay on the card and the clear leaves them (Settings, Library; video import design, §4).
    pub import_videos: bool,
    /// After an import, Pickadee removes from the card the photos whose library copy reads back the
    /// same (spec §6.5); off, the card is left as it is (Settings, Library).
    pub clear_card_after_import: bool,
    /// The languages a species is named in, the main one first (Settings, General): the
    /// ones of `NAME_LANGUAGES` switched on, in the user's order. See `name_languages`.
    pub species_names: Vec<String>,
    /// How many GB of this computer's disk the newest events' local copies may take (packs.rs).
    pub local_copies_gb: u32,
    /// The Keep cut-off and the score for each star (Settings, General). Last: a table.
    /// A file saved before they existed has them off, as that install always ran: only a new
    /// install starts at `Config::default`'s cut-off.
    #[serde(default)]
    pub suggest: Choice,
}

/// The languages species names come in: English from the species model, French and Chinese (with
/// pinyin) from `models\species\names.json`. This order is the default one.
pub const NAME_LANGUAGES: [&str; 3] = ["en", "fr", "zh"];

/// A saved list of name languages as Pickadee uses it: the languages it knows, each once, in the saved
/// order. All of them, in the default order, when none is left (a list emptied by hand): a species
/// is never without a name.
pub fn name_languages(saved: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for lang in saved {
        if NAME_LANGUAGES.contains(&lang.as_str()) && !out.contains(lang) {
            out.push(lang.clone());
        }
    }
    if out.is_empty() {
        out = NAME_LANGUAGES.iter().map(|l| l.to_string()).collect();
    }
    out
}

/// The defaults name no machine: no library (the first run asks for it), Pickadee's data in the
/// system's place for an app's own files (`platform::data_dir`), and models inside it.
impl Default for Config {
    fn default() -> Self {
        let data = crate::platform::data_dir(|k| std::env::var(k).ok());
        Self {
            library: PathBuf::new(),
            iso_cutoff: 1600,
            // The bulbul's wing, the Plumage theme's accent.
            accent: "#DCAE7C".into(),
            models: data.join("models"),
            data,
            lightroom_library: PathBuf::new(),
            dxo_output: PathBuf::new(),
            write_sidecars: true,
            import_videos: true,
            clear_card_after_import: true,
            species_names: NAME_LANGUAGES.iter().map(|l| l.to_string()).collect(),
            local_copies_gb: 20,
            // A new install rejects frames under 60% of their burst's sharpest: with no cut-off
            // almost nothing is suggested as a reject.
            suggest: Choice { keep_from: 60, stars_from: None },
        }
    }
}

impl Config {
    /// `config.toml` in Pickadee's settings folder (`platform::config_dir`).
    pub fn file() -> PathBuf {
        crate::platform::config_dir(|k| std::env::var(k).ok()).join("config.toml")
    }

    /// The saved settings and false, or the defaults and true when there is no file yet (a first
    /// run, plan shell-a). It never writes. When whether the file exists can't be known, an error:
    /// no first run then (it fails closed).
    pub fn load_or_first(path: &Path) -> Result<(Config, bool)> {
        match path.try_exists().with_context(|| format!("looking for {}", path.display()))? {
            true => Ok((Config::load(path)?, false)),
            false => Ok((Config::default(), true)),
        }
    }

    /// The settings with every list as Pickadee uses it (`name_languages`, `Choice::tidy`): what is
    /// loaded, and what is saved.
    pub fn tidy(mut self) -> Config {
        self.species_names = name_languages(&self.species_names);
        self.suggest = self.suggest.tidy();
        self
    }

    /// The saved settings, or the defaults when there is no file yet.
    pub fn load(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                toml::from_str::<Config>(&text).map(Config::tidy).with_context(|| format!("reading {}", path.display()))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        // Whole or not at all: an emptied file would read as the defaults, with no library and another catalog.
        pickadee_link::files::write_whole(path, toml::to_string_pretty(self)?.as_bytes())
    }

    /// Developer overrides: `PICKADEE_DATA` and `PICKADEE_LIBRARY` point the app at test folders.
    pub fn with_overrides(mut self, var: impl Fn(&str) -> Option<String>) -> Config {
        if let Some(data) = var("PICKADEE_DATA") {
            self.data = PathBuf::from(data);
        }
        if let Some(library) = var("PICKADEE_LIBRARY") {
            self.library = PathBuf::from(library);
        }
        self
    }

    pub fn catalog(&self) -> PathBuf {
        self.data.join("catalog.sqlite")
    }

    /// The models folder the engine should use: None when `PICKADEE_MODELS` is set (it wins), or in a
    /// developer run whose configured folder doesn't exist (the engine then looks around its exe). The
    /// installed Pickadee uses its own folder even before it is there: a `models` folder found around
    /// its exe would be another program's.
    pub fn models_to_use(&self, var: impl Fn(&str) -> Option<String>) -> Option<&Path> {
        let own = self.models.is_dir() || !dev_overrides(&var);
        (var("PICKADEE_MODELS").is_none() && own).then_some(self.models.as_path())
    }

    /// The pictures kept on this computer (packs.rs), all of which can be made again.
    pub fn cache(&self) -> PathBuf {
        self.data.join("cache")
    }

    pub fn thumbs(&self) -> PathBuf {
        self.cache().join("thumbs")
    }

    /// The Lightroom library file to read: the one set, else the newest found.
    pub fn lightroom_file(&self) -> Option<PathBuf> {
        if !self.lightroom_library.as_os_str().is_empty() {
            return Some(self.lightroom_library.clone());
        }
        pickadee_library::lightroom::find(&crate::platform::lightroom_data(|k| std::env::var(k).ok())?)
    }
}

/// The config file: `PICKADEE_CONFIG` (developer runs that check the first run), else
/// `%APPDATA%\Pickadee\config.toml`.
pub fn config_file(var: impl Fn(&str) -> Option<String>) -> PathBuf {
    var("PICKADEE_CONFIG").map(PathBuf::from).unwrap_or_else(Config::file)
}

/// Whether this is a developer run: developer folders (`PICKADEE_DATA`, `PICKADEE_LIBRARY`, and
/// `PICKADEE_SAMPLES`, which older developer scripts still set) or a config file of its own
/// (`PICKADEE_CONFIG`) are set. Settings are then not saved (they'd store
/// test folders), and the run keeps out of the installed Pickadee's way (`shell`).
pub fn dev_overrides(var: impl Fn(&str) -> Option<String>) -> bool {
    ["PICKADEE_CONFIG", "PICKADEE_DATA", "PICKADEE_LIBRARY", "PICKADEE_SAMPLES"].iter().any(|k| var(k).is_some())
}

/// A developer run, or any run of a developer build (`dev_build`), would open the installed Pickadee's data
/// folder: no `PICKADEE_DATA`, and no config file of its own (`PICKADEE_CONFIG`; `no_file` from
/// `Config::load_or_first`; one that can't be read counts as none). Pickadee then refuses to start
/// (main.rs) rather than open the real catalog, which a newer build would migrate.
pub fn on_default_data(no_file: &Result<bool>, dev_build: bool, var: impl Fn(&str) -> Option<String>) -> bool {
    let own_file = var("PICKADEE_CONFIG").is_some() && matches!(no_file, Ok(false));
    (dev_build || dev_overrides(&var)) && var("PICKADEE_DATA").is_none() && !own_file
}

/// What a developer run on the default data folder is told, before it stops.
pub const DEFAULT_DATA_REFUSED: &str = "A developer run needs its own data folder: start it with scripts\\dev.cmd, set PICKADEE_DATA, or point PICKADEE_CONFIG at a config file that names one. The default data folder is the installed Pickadee's.";

/// The library folder isn't a full path.
#[cfg(windows)]
pub const LIBRARY_PATH: &str =
    r"Type the library folder's full path, from its drive (E:\…) or its network share (\\…).";
#[cfg(not(windows))]
pub const LIBRARY_PATH: &str = "Type the library folder's full path, from / (a network share is under /Volumes/…).";
/// The data folder isn't a full path.
#[cfg(windows)]
pub const DATA_PATH: &str = r"Type the data folder's full path on this computer, from its drive (D:\…).";
#[cfg(not(windows))]
pub const DATA_PATH: &str = "Type the data folder's full path on this computer, from /.";

/// The library and data folders are full paths: a relative one would land beside wherever Pickadee was started. The first run and Settings
/// save nothing otherwise.
pub fn check_folders(c: &Config) -> Result<(), String> {
    if !c.library.is_absolute() {
        return Err(LIBRARY_PATH.into());
    }
    if !c.data.is_absolute() {
        return Err(DATA_PATH.into());
    }
    Ok(())
}

/// Whether Pickadee opens on its first-run setup (plan shell-a): there is no config file yet
/// (`no_file`, from `Config::load_or_first`) and the catalog Pickadee opened has no event
/// (`has_events`, from `Library::has_events`). An installed Pickadee whose defaults fitted
/// never wrote a config file, but its events say it has been used; a catalog opening just made,
/// or one left empty by a first run closed half way, has none. A developer run (any of
/// `PICKADEE_CONFIG`, `PICKADEE_DATA`, `PICKADEE_LIBRARY`, `PICKADEE_SAMPLES`) has one only with its own config
/// file, data folder and library all set (the first-run check), so it can't write the real config
/// file, nor read the real catalog or the NAS.
pub fn first_run(no_file: bool, has_events: bool, var: impl Fn(&str) -> Option<String>) -> bool {
    let developer = dev_overrides(&var);
    let own = ["PICKADEE_CONFIG", "PICKADEE_DATA", "PICKADEE_LIBRARY"].iter().all(|k| var(k).is_some());
    no_file && !has_events && (!developer || own)
}

/// The first-run decision at start (plan shell-a), from `Config::load_or_first`'s "no file" and
/// the open catalog's `has_events`. Either that can't be read is no first run: it fails closed.
pub fn decide(no_file: Result<bool>, has_events: Result<bool>, var: impl Fn(&str) -> Option<String>) -> bool {
    first_run(matches!(no_file, Ok(true)), !matches!(has_events, Ok(false)), var)
}

/// Settings saved while Pickadee runs: the running settings take all of them but the data folder,
/// which stays the open catalog's (thumbnails are kept beside it); a new one, returned, waits for
/// the next start.
pub fn saved_while_running(running: &Config, saved: Config) -> (Config, Option<PathBuf>) {
    let next = (saved.data != running.data).then(|| saved.data.clone());
    (Config { data: running.data.clone(), ..saved }, next)
}

/// What Settings shows: the running settings, with the data folder waiting for the next start.
pub fn shown(running: &Config, next: Option<&Path>) -> Config {
    Config { data: next.map_or_else(|| running.data.clone(), Path::to_path_buf), ..running.clone() }
}

/// How the app behaves around its window (plan nas-events).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shell {
    /// Starting Pickadee again focuses the running one.
    pub single_instance: bool,
    /// A tray icon, and closing the window hides it there.
    pub tray: bool,
    /// The WebView2 folder to set, when it must be set.
    pub webview2: Option<PathBuf>,
}

/// The installed app: one instance, in the tray. A developer run (`dev_overrides`: developer folders
/// or its own config file) runs next to the installed Pickadee: no single-instance lock, its own WebView2 folder in its data folder
/// (unless `WEBVIEW2_USER_DATA_FOLDER` is set), and closing the window quits, unless
/// `PICKADEE_DEV_TRAY=1` asks for the tray.
pub fn shell(config: &Config, var: impl Fn(&str) -> Option<String>) -> Shell {
    if !dev_overrides(&var) {
        return Shell { single_instance: true, tray: true, webview2: None };
    }
    Shell {
        single_instance: false,
        tray: var("PICKADEE_DEV_TRAY").is_some_and(|v| v == "1"),
        webview2: var("WEBVIEW2_USER_DATA_FOLDER").is_none().then(|| config.data.join("webview2")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let c = Config::load(&dir.path().join("config.toml")).unwrap();
        assert_eq!(c, Config::default());
        // No machine's folders: the first run asks for the library, the data is in Pickadee's own place.
        assert_eq!(c.library, PathBuf::new());
        let data = crate::platform::data_dir(|k| std::env::var(k).ok());
        assert_eq!(c.catalog(), data.join("catalog.sqlite"));
        assert_eq!(c.models, data.join("models"));
    }

    #[test]
    fn the_suggestion_lines_are_saved_and_off_in_an_older_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        std::fs::write(&file, "iso_cutoff = 3200\n").unwrap();
        assert_eq!(Config::load(&file).unwrap().suggest, Choice::default());
        // A new install has no file, and starts with a cut-off.
        assert_eq!(Config::default().suggest, Choice { keep_from: 60, stars_from: None });
        assert_eq!(Config::load(&dir.path().join("none.toml")).unwrap().suggest.keep_from, 60);
        Config::default().save(&file).unwrap();
        assert_eq!(Config::load(&file).unwrap(), Config::default());
        let suggest = Choice { keep_from: 60, stars_from: Some([65, 75, 90, 100]) };
        Config { suggest, ..Config::default() }.save(&file).unwrap();
        assert_eq!(Config::load(&file).unwrap().suggest, suggest);
        // One the user cleared by hand, or typed out of bounds, is made safe.
        std::fs::write(&file, "[suggest]\nkeep_from = 200\n").unwrap();
        assert_eq!(Config::load(&file).unwrap().suggest, Choice { keep_from: 100, stars_from: None });
    }

    #[test]
    fn a_missing_config_is_a_first_run() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        assert!(!file.exists());
        let (config, first) = Config::load_or_first(&file).unwrap();
        assert!(first);
        assert_eq!(config.iso_cutoff, Config::default().iso_cutoff);
        assert!(!file.exists(), "loading never writes");
    }

    #[test]
    fn a_saved_config_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        Config::default().save(&file).unwrap();
        let (_, first) = Config::load_or_first(&file).unwrap();
        assert!(!first);
    }

    #[test]
    fn pickadee_config_points_elsewhere() {
        let path = config_file(|v| {
            (v == "PICKADEE_CONFIG").then(|| r"D:\Pickadee\data\dev\firstrun\config.toml".to_string())
        });
        assert_eq!(path, std::path::PathBuf::from(r"D:\Pickadee\data\dev\firstrun\config.toml"));
        assert_eq!(config_file(|_| None), Config::file(), "else the one in %APPDATA%");
    }

    /// A catalog in a temporary data folder, opened (and made) as `AppState::open` does.
    fn catalog_in(data: &Path) -> pickadee_library::Library {
        pickadee_library::Library::open(&Config { data: data.to_path_buf(), ..Config::default() }.catalog()).unwrap()
    }

    const CHECK_CONFIG: &str = r"D:\Pickadee\data\dev\firstrun\config.toml";

    /// The variables `set` names, as `std::env::var` would give them.
    fn vars(set: &'static [&'static str]) -> impl Fn(&str) -> Option<String> {
        move |k: &str| set.contains(&k).then(|| format!(r"D:\Pickadee\data\dev\firstrun\{k}"))
    }

    #[test]
    fn a_developer_run_has_a_first_run_only_with_its_own_config_data_and_library() {
        assert!(first_run(true, false, |_| None), "the installed app with no config file");
        assert!(!first_run(false, false, |_| None), "a config file: set up already");
        let all = &["PICKADEE_CONFIG", "PICKADEE_DATA", "PICKADEE_LIBRARY"];
        assert!(first_run(true, false, vars(all)), "the first-run check: its own config file, data and library");
        assert!(first_run(true, false, vars(&["PICKADEE_CONFIG", "PICKADEE_DATA", "PICKADEE_LIBRARY", "PICKADEE_SAMPLES"])));
        assert!(!first_run(false, false, vars(all)));
        // Anything less could write the real config file, or read the real catalog or the NAS.
        for some in [
            &["PICKADEE_DATA"][..],
            &["PICKADEE_LIBRARY"],
            &["PICKADEE_SAMPLES"],
            &["PICKADEE_CONFIG"],
            &["PICKADEE_CONFIG", "PICKADEE_DATA"],
            &["PICKADEE_CONFIG", "PICKADEE_LIBRARY"],
            &["PICKADEE_DATA", "PICKADEE_LIBRARY"],
            &["PICKADEE_DATA", "PICKADEE_LIBRARY", "PICKADEE_SAMPLES"],
        ] {
            let set: &'static [&'static str] = some;
            assert!(!first_run(true, false, vars(set)), "{set:?}");
        }
    }

    #[test]
    fn a_config_file_that_cant_be_asked_for_is_no_first_run() {
        // A path Windows refuses (a NUL in it): whether the file exists can't be known.
        assert!(Config::load_or_first(Path::new("config\0.toml")).is_err());
    }

    #[test]
    fn the_decision_fails_closed() {
        let ok = || -> Result<bool> { Ok(false) };
        assert!(decide(Ok(true), ok(), |_| None), "no config file, no event: a first run");
        assert!(!decide(Err(anyhow::anyhow!("reading the config file")), ok(), |_| None), "the config can't be read");
        assert!(!decide(Ok(true), Err(anyhow::anyhow!("reading the catalog")), |_| None), "the catalog can't be asked");
        assert!(!decide(Ok(true), Ok(true), |_| None), "events");
        assert!(!decide(Ok(false), ok(), |_| None), "a config file");
        assert!(!decide(Ok(true), ok(), vars(&["PICKADEE_DATA"])), "the developer rule");
    }

    #[test]
    fn settings_saved_while_pickadee_runs_keep_the_running_data_folder() {
        let running = Config { data: PathBuf::from(r"D:\Pickadee\data\dev\a"), ..Config::default() };
        let saved = Config {
            data: PathBuf::from(r"D:\Pickadee\data\dev\b"),
            iso_cutoff: 3200,
            ..Config::default()
        };
        let (now, next) = saved_while_running(&running, saved.clone());
        assert_eq!(now, Config { data: running.data.clone(), ..saved.clone() }, "the rest applies at once");
        assert_eq!(
            next.as_deref(),
            Some(Path::new(r"D:\Pickadee\data\dev\b")),
            "the new folder waits for the next start"
        );
        assert_eq!(shown(&now, next.as_deref()), saved, "Settings shows what was saved");
        let (now, next) = saved_while_running(&running, Config { iso_cutoff: 800, ..running.clone() });
        assert_eq!((now.iso_cutoff, next), (800, None), "the same folder: nothing waits");
        assert_eq!(shown(&now, None), now);
    }

    #[test]
    fn a_missing_config_with_a_catalog_holding_an_event_is_not_a_first_run() {
        // The installed Pickadee wrote no config file while the defaults fitted, but its catalog says it
        // has been used: no first run on top of it.
        let data = tempfile::tempdir().unwrap();
        let lib = catalog_in(data.path());
        let day = chrono::NaiveDate::from_ymd_opt(2026, 5, 23).unwrap();
        lib.create_event("Mangrove egrets", &data.path().join("2026-05-23_Mangrove egrets"), day, day).unwrap();
        assert!(!first_run(true, lib.has_events().unwrap(), |_| None));
        let check = |k: &str| (k == "PICKADEE_CONFIG").then(|| CHECK_CONFIG.to_string());
        assert!(!first_run(true, lib.has_events().unwrap(), check), "in the first-run check too");
    }

    #[test]
    fn a_missing_config_and_an_empty_catalog_is_a_first_run() {
        // A fresh install: opening made the catalog, and nothing is in it.
        let data = tempfile::tempdir().unwrap();
        let lib = catalog_in(data.path());
        assert!(first_run(true, lib.has_events().unwrap(), |_| None));
        drop(lib);
        // Closed during the first run: the next start finds the catalog it made, still empty.
        let again = catalog_in(data.path());
        assert!(first_run(true, again.has_events().unwrap(), |_| None), "the next start too");
    }

    #[test]
    fn a_config_file_is_never_a_first_run() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        Config::default().save(&file).unwrap();
        let (_, no_file) = Config::load_or_first(&file).unwrap();
        let lib = catalog_in(dir.path());
        assert!(!first_run(no_file, lib.has_events().unwrap(), |_| None), "even with an empty catalog");
        let check = |k: &str| (k == "PICKADEE_CONFIG").then(|| CHECK_CONFIG.to_string());
        assert!(!first_run(no_file, lib.has_events().unwrap(), check), "in the first-run check too");
    }

    #[test]
    fn the_card_is_cleared_after_import_unless_switched_off() {
        assert!(Config::default().clear_card_after_import);
        let old: Config = toml::from_str("iso_cutoff = 3200").unwrap();
        assert!(old.clear_card_after_import, "a config saved before the setting existed clears too");
        assert!(Config::default().import_videos);
        assert!(old.import_videos, "a config saved before the setting existed imports videos");
    }

    #[test]
    fn species_are_named_in_the_saved_languages_in_their_order() {
        let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Config::default().species_names, list(&["en", "fr", "zh"]));
        let old: Config = toml::from_str("iso_cutoff = 3200").unwrap();
        assert_eq!(old.species_names, list(&["en", "fr", "zh"]), "a config saved before the setting existed");
        assert_eq!(name_languages(&list(&["zh", "en"])), list(&["zh", "en"]), "the order and the ones off are kept");
        assert_eq!(name_languages(&list(&["fr"])), list(&["fr"]));
        assert_eq!(
            name_languages(&list(&["zh", "de", "zh", "EN", "fr"])),
            list(&["zh", "fr"]),
            "unknown and doubled ones go"
        );
        assert_eq!(name_languages(&[]), list(&["en", "fr", "zh"]), "never no language");
        assert_eq!(name_languages(&list(&["de"])), list(&["en", "fr", "zh"]));
        // Loaded tidy, whatever was typed into the file.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "species_names = ['zh', 'xx', 'en', 'zh']\n").unwrap();
        assert_eq!(Config::load(&path).unwrap().species_names, list(&["zh", "en"]));
        let c = Config { species_names: list(&["fr", "zh"]), ..Config::default() };
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap().species_names, list(&["fr", "zh"]));
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("config.toml");
        let c = Config { iso_cutoff: 3200, ..Config::default() };
        c.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), c);
    }

    #[test]
    fn dev_overrides_win() {
        let c = Config::default().with_overrides(|key| match key {
            "PICKADEE_DATA" => Some(r"D:\Pickadee\data\dev".into()),
            _ => None,
        });
        assert_eq!(c.data, PathBuf::from(r"D:\Pickadee\data\dev"));
        assert_eq!(c.thumbs(), PathBuf::from(r"D:\Pickadee\data\dev\cache\thumbs"));
        assert_eq!(c.library, Config::default().library);
    }

    #[test]
    fn the_installed_pickadee_uses_only_its_own_models_folder() {
        let dir = tempfile::tempdir().unwrap();
        let c = Config { models: dir.path().to_path_buf(), ..Config::default() };
        assert_eq!(c.models_to_use(|_| None), Some(dir.path()));
        assert_eq!(c.models_to_use(|k| (k == "PICKADEE_MODELS").then(|| "x".to_string())), None, "PICKADEE_MODELS wins");
        let missing = Config { models: dir.path().join("nowhere"), ..Config::default() };
        assert_eq!(missing.models_to_use(|_| None), Some(missing.models.as_path()), "installed: never another folder");
        let dev = |k: &str| (k == "PICKADEE_DATA").then(|| "x".to_string());
        assert_eq!(missing.models_to_use(dev), None, "a developer run: the engine looks around its exe");
    }

    #[test]
    fn an_older_config_file_gets_the_default_models_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "iso_cutoff = 3200\n").unwrap();
        let c = Config::load(&path).unwrap();
        assert_eq!((c.iso_cutoff, c.models), (3200, Config::default().models));
    }

    #[test]
    fn an_old_config_file_gets_the_hand_off_defaults() {
        // `pureraw` and `lightroom` were settings until 0.51.1: a file that still has them loads.
        let c: Config = toml::from_str("iso_cutoff = 3200\npureraw = 'a.exe'\nlightroom = 'b.exe'\n").unwrap();
        assert_eq!(c.iso_cutoff, 3200);
        assert_eq!(c.lightroom_library, PathBuf::new(), "empty: found automatically");
        assert_eq!(c.dxo_output, PathBuf::new(), "empty: the event folders only");
        assert!(c.write_sidecars, "sidecars are written unless switched off");
    }

    #[test]
    fn an_older_config_file_that_names_a_samples_folder_still_loads() {
        // Before Pickadee Training, Desktop kept a training samples folder; nothing reads it now.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let old = "library = 'E:\\Photos'\niso_cutoff = 3200\nsamples = 'D:\\Pickadee\\samples'\n";
        std::fs::write(&path, old).unwrap();
        let (c, first) = Config::load_or_first(&path).unwrap();
        assert!(!first);
        assert_eq!((c.library.clone(), c.iso_cutoff), (PathBuf::from(r"E:\Photos"), 3200));
        // Saved again, it no longer names one.
        c.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("samples"));
        assert_eq!(Config::load(&path).unwrap(), c);
    }

    #[test]
    fn the_installed_app_is_one_instance_in_the_tray_and_a_developer_run_is_not() {
        let installed = shell(&Config::default(), |_| None);
        assert_eq!(installed, Shell { single_instance: true, tray: true, webview2: None });
        let vars = |extra: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                [("PICKADEE_DATA", r"D:\Pickadee\data\dev\nas-check\data")]
                    .iter()
                    .chain(extra)
                    .find(|(name, _)| *name == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        let config = Config::default().with_overrides(vars(&[]));
        let dev = shell(&config, vars(&[]));
        assert_eq!(
            dev,
            Shell {
                single_instance: false,
                tray: false,
                webview2: Some(PathBuf::from(r"D:\Pickadee\data\dev\nas-check\data\webview2"))
            }
        );
        let own =
            shell(&config, vars(&[("WEBVIEW2_USER_DATA_FOLDER", r"D:\Pickadee\data\dev\webview2")]));
        assert_eq!(own.webview2, None, "a folder already set is kept");
        assert!(shell(&config, vars(&[("PICKADEE_DEV_TRAY", "1")])).tray, "the tray, for checking it");
    }

    #[test]
    fn developer_overrides_are_detected() {
        assert!(!dev_overrides(|_| None));
        assert!(dev_overrides(|k| (k == "PICKADEE_SAMPLES").then(|| "x".to_string())));
        assert!(dev_overrides(|k| (k == "PICKADEE_CONFIG").then(|| CHECK_CONFIG.to_string())), "its own config file too");
    }

    #[test]
    fn pickadee_config_alone_is_a_developer_run() {
        // No single-instance lock (the installed Pickadee's), its own WebView2 folder, no tray.
        let only = |k: &str| (k == "PICKADEE_CONFIG").then(|| CHECK_CONFIG.to_string());
        let config =
            Config { data: PathBuf::from(r"D:\Pickadee\data\dev\firstrun\data"), ..Config::default() };
        assert_eq!(
            shell(&config, only),
            Shell {
                single_instance: false,
                tray: false,
                webview2: Some(PathBuf::from(r"D:\Pickadee\data\dev\firstrun\data\webview2"))
            }
        );
        // The first run's developer rule is unchanged: PICKADEE_CONFIG alone has none.
        assert!(!first_run(true, false, only));
    }

    #[test]
    fn a_developer_build_never_opens_the_installed_data_folder() {
        assert!(on_default_data(&Ok(true), true, |_| None), "no config file");
        assert!(on_default_data(&Ok(false), true, |_| None), "the installed Pickadee's config file");
        assert!(!on_default_data(&Ok(false), true, vars(&["PICKADEE_DATA"])));
        assert!(!on_default_data(&Ok(false), true, vars(&["PICKADEE_CONFIG"])), "its own config file");
    }

    #[test]
    fn a_developer_run_never_opens_the_default_data_folder() {
        // No PICKADEE_DATA and no config file: the data folder would be the installed Pickadee's.
        assert!(on_default_data(&Ok(true), false, vars(&["PICKADEE_CONFIG"])));
        assert!(on_default_data(&Ok(true), false, vars(&["PICKADEE_LIBRARY", "PICKADEE_SAMPLES"])));
        assert!(on_default_data(&Err(anyhow::anyhow!("unreadable")), false, vars(&["PICKADEE_CONFIG"])), "unknown: refused");
        // Without PICKADEE_CONFIG, the config file read is the installed Pickadee's: it names the real data folder.
        assert!(on_default_data(&Ok(false), false, vars(&["PICKADEE_LIBRARY"])));
        // Its own data folder, or a config file that names one.
        assert!(!on_default_data(&Ok(true), false, vars(&["PICKADEE_CONFIG", "PICKADEE_DATA", "PICKADEE_LIBRARY"])));
        assert!(!on_default_data(&Ok(true), false, vars(&["PICKADEE_DATA"])));
        assert!(!on_default_data(&Ok(false), false, vars(&["PICKADEE_CONFIG"])));
        // The installed app is no developer run: its defaults are its own.
        assert!(!on_default_data(&Ok(true), false, |_| None));
        assert!(!on_default_data(&Err(anyhow::anyhow!("unreadable")), false, |_| None));
    }

    #[test]
    fn the_library_and_data_folders_need_a_full_path() {
        let ok = Config {
            library: PathBuf::from(r"\\192.0.2.127\media\events"),
            data: PathBuf::from(r"D:\Pickadee\data\dev\data"),
            ..Config::default()
        };
        assert_eq!(check_folders(&ok), Ok(()));
        assert_eq!(check_folders(&Config { library: PathBuf::from(r"E:\Photos"), ..ok.clone() }), Ok(()));
        assert_eq!(check_folders(&Config { data: PathBuf::from("D:/Pickadee"), ..ok.clone() }), Ok(()));
        // A relative folder would land beside wherever Pickadee was started.
        for bad in ["", "events", r"nas\events", r"\events", "D:events", "."] {
            let library = Config { library: PathBuf::from(bad), ..ok.clone() };
            assert_eq!(check_folders(&library), Err(LIBRARY_PATH.to_string()), "{bad:?}");
            let data = Config { data: PathBuf::from(bad), ..ok.clone() };
            assert_eq!(check_folders(&data), Err(DATA_PATH.to_string()), "{bad:?}");
        }
    }
}
