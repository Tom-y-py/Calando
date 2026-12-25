use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use calando_core::config::{self, Config, Env, Warning};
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
}

impl Calando {
    fn new() -> Self {
        Self {
            home: TestHome::new(),
            xdg_config_home: None,
            version: None,
            config: None,
            warnings: Vec::new(),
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

fn main() {
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
    futures::executor::block_on(Calando::cucumber().fail_on_skipped().run_and_exit(features));
}
