use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use calando_core::config::{self, Config, Env, Warning};
use calando_core::scan::{self, Library};
use cucumber::gherkin::Step;
use cucumber::{World, given, then, when};

/// A fresh folder per scenario that plays the test user's home ("~").
#[derive(Debug)]
struct TestHome(PathBuf);

impl TestHome {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("calando-scenario-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test home");
        Self(dir)
    }

    fn path(&self, written: &str) -> PathBuf {
        match written.strip_prefix("~/") {
            Some(rest) => self.0.join(rest),
            None if written == "~" => self.0.clone(),
            None => PathBuf::from(written),
        }
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        for entry in walk(&self.0) {
            let _ = std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            }
            out.push(path);
        }
    }
    out
}

#[derive(Debug, World)]
#[world(init = Self::new)]
struct Calando {
    home: TestHome,
    xdg_config_home: Option<OsString>,
    version: Option<String>,
    config: Option<Config>,
    warnings: Vec<Warning>,
    music_folder: Option<PathBuf>,
    library: Option<Library>,
}

impl Calando {
    fn new() -> Self {
        Self {
            home: TestHome::new(),
            xdg_config_home: None,
            version: None,
            config: None,
            warnings: Vec::new(),
            music_folder: None,
            library: None,
        }
    }

    fn music_folders(&self) -> &[PathBuf] {
        &self.config.as_ref().expect("config was read").music_folders
    }

    /// Warnings as printed, with the test home shown as "~".
    fn warning_lines(&self) -> Vec<String> {
        self.warnings.iter().map(Warning::to_string).collect()
    }
}

fn doc_string(step: &Step) -> String {
    step.docstring
        .clone()
        .unwrap_or_default()
        .trim_start_matches('\n')
        .to_string()
}

// --- Version ---------------------------------------------------------------

#[when("I ask Calando for its version")]
fn ask_version(world: &mut Calando) {
    world.version = Some(calando_core::VERSION.to_string());
}

#[then(expr = "it answers {string}")]
fn answers(world: &mut Calando, expected: String) {
    assert_eq!(world.version.as_deref(), Some(expected.as_str()));
}

// --- Config ----------------------------------------------------------------

#[given("XDG_CONFIG_HOME is not set")]
fn xdg_not_set(world: &mut Calando) {
    world.xdg_config_home = None;
}

#[given(expr = "XDG_CONFIG_HOME is {string}")]
fn xdg_is(world: &mut Calando, value: String) {
    let value = if value.starts_with('~') {
        world.home.path(&value).into_os_string()
    } else {
        OsString::from(value)
    };
    world.xdg_config_home = Some(value);
}

#[given(expr = "{string} contains:")]
fn file_contains(world: &mut Calando, file: String, step: &Step) {
    let path = world.home.path(&file);
    std::fs::create_dir_all(path.parent().expect("file has a folder")).expect("create folder");
    std::fs::write(&path, doc_string(step)).expect("write file");
}

#[given("there is no config file")]
fn no_config_file(_world: &mut Calando) {}

#[given(expr = "the folder {string} exists")]
fn folder_exists(world: &mut Calando, folder: String) {
    std::fs::create_dir_all(world.home.path(&folder)).expect("create folder");
}

#[given(expr = "{string} has no read permission")]
fn no_read_permission(world: &mut Calando, file: String) {
    let path = world.home.path(&file);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).expect("chmod");
}

#[when("Calando reads its config")]
fn read_config(world: &mut Calando) {
    let env = Env {
        home: world.home.0.clone(),
        xdg_config_home: world.xdg_config_home.clone(),
    };
    let (config, warnings) = config::load(&env);
    world.config = Some(config);
    world.warnings = warnings;
}

#[then(expr = "the music folders are {string}")]
fn music_folders_one(world: &mut Calando, a: String) {
    assert_eq!(world.music_folders(), [world.home.path(&a)]);
}

#[then(expr = "the music folders are {string} and {string}")]
fn music_folders_two(world: &mut Calando, a: String, b: String) {
    assert_eq!(
        world.music_folders(),
        [world.home.path(&a), world.home.path(&b)]
    );
}

#[then("there are no music folders")]
fn no_music_folders(world: &mut Calando) {
    assert_eq!(world.music_folders(), [] as [PathBuf; 0]);
}

#[then("there are no warnings")]
fn no_warnings(world: &mut Calando) {
    assert_eq!(world.warning_lines(), Vec::<String>::new());
}

#[then("there is one warning")]
fn one_warning(world: &mut Calando) {
    assert_eq!(
        world.warnings.len(),
        1,
        "warnings: {:?}",
        world.warning_lines()
    );
}

#[then("the only warning is:")]
fn only_warning(world: &mut Calando, step: &Step) {
    assert_eq!(world.warning_lines(), [doc_string(step).trim_end()]);
}

#[then(expr = "it starts with {string}")]
fn warning_starts(world: &mut Calando, start: String) {
    let line = &world.warning_lines()[0];
    assert!(line.starts_with(&start), "warning: {line}");
}

#[then(expr = "it ends with {string}")]
fn warning_ends(world: &mut Calando, end: String) {
    let line = &world.warning_lines()[0];
    assert!(line.ends_with(&end), "warning: {line}");
}

#[then(expr = "{string} still does not exist")]
fn still_missing(world: &mut Calando, file: String) {
    assert!(!world.home.path(&file).exists());
}

// --- Scan ------------------------------------------------------------------

impl Calando {
    fn library(&self) -> &Library {
        self.library
            .as_ref()
            .expect("the music folders were scanned")
    }

    /// A path as written in the scenarios: relative to the music folder.
    fn relative(&self, path: &std::path::Path) -> String {
        let folder = self.music_folder.as_ref().expect("music folder set");
        path.strip_prefix(folder)
            .expect("path inside the music folder")
            .to_string_lossy()
            .into_owned()
    }

    fn track(&self, file: &str) -> &scan::Track {
        let folder = self.music_folder.as_ref().expect("music folder set");
        let path = folder.join(file);
        self.library()
            .tracks
            .iter()
            .find(|t| t.path == path)
            .unwrap_or_else(|| panic!("no track {file}"))
    }
}

/// Table rows below the header, each as (header, cell) pairs.
fn table_rows(step: &Step) -> Vec<Vec<(String, String)>> {
    let table = step.table.as_ref().expect("step has a table");
    let header = &table.rows[0];
    table.rows[1..]
        .iter()
        .map(|row| header.iter().cloned().zip(row.iter().cloned()).collect())
        .collect()
}

fn cell<'a>(row: &'a [(String, String)], column: &str) -> &'a str {
    &row.iter()
        .find(|(h, _)| h == column)
        .expect("column exists")
        .1
}

#[given("the messy test library is the only music folder")]
fn messy_library(world: &mut Calando) {
    let folder = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/messy"
    ));
    assert!(
        folder.is_dir(),
        "test-data/messy/ is missing: run python3 tools/make-test-library.py --messy"
    );
    world.music_folder = Some(folder.canonicalize().expect("canonical path"));
}

#[when("Calando scans the music folders")]
fn scan_folders(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    world.library = Some(scan::scan(&[folder]));
}

#[then(expr = "it finds {int} tracks and {int} failed files")]
fn finds_counts(world: &mut Calando, tracks: usize, failed: usize) {
    let library = world.library();
    assert_eq!(
        (library.tracks.len(), library.failed.len()),
        (tracks, failed),
        "failed: {:?}",
        library.failed
    );
}

#[then("these files are tracks:")]
fn files_are_tracks(world: &mut Calando, step: &Step) {
    for row in table_rows(step) {
        world.track(cell(&row, "file"));
    }
}

#[then("these files are neither tracks nor failed:")]
fn files_skipped(world: &mut Calando, step: &Step) {
    let found: Vec<String> = world
        .library()
        .tracks
        .iter()
        .map(|t| world.relative(&t.path))
        .chain(
            world
                .library()
                .failed
                .iter()
                .map(|f| world.relative(&f.path)),
        )
        .collect();
    for row in table_rows(step) {
        let file = cell(&row, "file");
        assert!(!found.iter().any(|f| f == file), "{file} was picked up");
    }
}

#[then(expr = "no file is found through {string}")]
fn nothing_through(world: &mut Calando, link: String) {
    let library = world.library();
    let paths = library
        .tracks
        .iter()
        .map(|t| &t.path)
        .chain(library.failed.iter().map(|f| &f.path));
    for path in paths {
        assert!(
            !world.relative(path).starts_with(&link),
            "{} found through the link",
            path.display()
        );
    }
}

#[then("the failed files are:")]
fn failed_files(world: &mut Calando, step: &Step) {
    let mut got: Vec<(String, String)> = world
        .library()
        .failed
        .iter()
        .map(|f| (world.relative(&f.path), f.reason.clone()))
        .collect();
    got.sort();
    let want: Vec<(String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "file").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}

#[then("these tracks read:")]
fn tracks_read(world: &mut Calando, step: &Step) {
    for row in table_rows(step) {
        let file = cell(&row, "file");
        let track = world.track(file);
        for (column, want) in &row {
            let got = match column.as_str() {
                "file" => continue,
                "title" => track.title.clone(),
                "artist" => track.artists.join(", "),
                "album" => track.album.clone().unwrap_or_default(),
                "number" => track.number.map(|n| n.to_string()).unwrap_or_default(),
                "length" => format!("{} s", track.length.as_secs_f64().round()),
                other => panic!("unknown column {other}"),
            };
            assert_eq!(&got, want, "{column} of {file}");
        }
    }
}

#[then("the tag problems are:")]
fn tag_problems(world: &mut Calando, step: &Step) {
    let mut got: Vec<(String, String)> = world
        .library()
        .problems
        .iter()
        .map(|p| (world.relative(&p.folder), p.reason.clone()))
        .collect();
    got.sort();
    let want: Vec<(String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "folder").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}

fn main() {
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
    futures::executor::block_on(Calando::cucumber().fail_on_skipped().run_and_exit(features));
}
