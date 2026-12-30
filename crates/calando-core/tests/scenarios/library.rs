use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use calando_core::config::Env;
use calando_core::control::{Event, ScanHold};
use calando_core::library::{Database, SCHEMA};
use calando_core::watch::Watching;
use cucumber::{given, then, when};

use crate::rescan::copy_tree;
use crate::scan::messy_library;
use crate::world::*;

/// The current schema plus a test-only step, to check that an older database is upgraded.
static TEST_SCHEMA_16: [&str; 16] = [
    SCHEMA[0],
    SCHEMA[1],
    SCHEMA[2],
    SCHEMA[3],
    SCHEMA[4],
    SCHEMA[5],
    SCHEMA[6],
    SCHEMA[7],
    SCHEMA[8],
    SCHEMA[9],
    SCHEMA[10],
    SCHEMA[11],
    SCHEMA[12],
    SCHEMA[13],
    SCHEMA[14],
    "ALTER TABLE tracks ADD COLUMN test_extra INTEGER",
];

fn schema_version(path: &std::path::Path) -> i64 {
    let db = rusqlite::Connection::open(path).expect("open the database");
    db.pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("read user_version")
}

fn set_aside_file(world: &Calando) -> PathBuf {
    let database = world.database().path;
    let folder = database.parent().expect("database folder").to_path_buf();
    let found: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("read data folder")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            name.starts_with("library.db.set-aside-") && !name.ends_with("-journal")
        })
        .collect();
    assert_eq!(found.len(), 1, "set-aside files: {found:?}");
    found[0].clone()
}

#[given("XDG_DATA_HOME is not set")]
fn xdg_data_not_set(world: &mut Calando) {
    world.xdg_data_home = None;
}

#[given(expr = "XDG_DATA_HOME is {string}")]
fn xdg_data_is(world: &mut Calando, value: String) {
    let value = if value.starts_with('~') {
        world.home.path(&value).into_os_string()
    } else {
        OsString::from(value)
    };
    world.xdg_data_home = Some(value);
}

#[when("Calando works out its folders")]
fn work_out_folders(world: &mut Calando) {
    let env = Env {
        home: world.home.0.clone(),
        xdg_config_home: None,
        xdg_data_home: world.xdg_data_home.clone(),
        xdg_cache_home: world.xdg_cache_home.clone(),
    };
    world.data_dir = Some(env.library_database());
    world.art_dir = Some(env.art_cache());
}

#[then(expr = "the library database is {string}")]
fn library_database_is(world: &mut Calando, expected: String) {
    assert_eq!(world.data_dir, Some(world.home.path(&expected)));
}

#[given(expr = "the data folder {string} does not exist")]
fn data_folder_missing(world: &mut Calando, folder: String) {
    let folder = world.home.path(&folder);
    assert_eq!(world.database().path.parent(), Some(folder.as_path()));
    assert!(!folder.exists(), "a fresh test home has no data folder");
}

#[given(expr = "the music folder is a copy of {string} from the messy library")]
fn core_messy_copy(world: &mut Calando, sub: String) {
    messy_library(world);
    let source = world
        .music_folder
        .clone()
        .expect("music folder set")
        .join(sub);
    let copy = world.home.path("~/Music");
    copy_tree(&source, &copy);
    world.copied_from = Some(source);
    world.music_folder = Some(copy.clone());
    world.start_core(copy);
}

#[given(expr = "the library database file holds {string}")]
fn database_holds(world: &mut Calando, text: String) {
    let path = world.database().path;
    std::fs::create_dir_all(path.parent().expect("database folder")).expect("create folder");
    std::fs::write(path, text).expect("write database file");
}

#[given(expr = "the library database records schema version {int}")]
fn database_records_version(world: &mut Calando, version: i64) {
    let path = world.database().path;
    std::fs::create_dir_all(path.parent().expect("database folder")).expect("create folder");
    let db = rusqlite::Connection::open(&path).expect("create database");
    db.pragma_update(None, "user_version", version)
        .expect("set user_version");
}

#[given(expr = "{string} exists and has no write permission")]
fn folder_not_writable(world: &mut Calando, folder: String) {
    let path = world.home.path(&folder);
    std::fs::create_dir_all(&path).expect("create folder");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).expect("chmod");
}

pub(crate) struct Restart {
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) database: Database,
    pub(crate) hold: Option<ScanHold>,
    pub(crate) watching: Watching,
}

#[when("the core is restarted")]
fn restart_core(world: &mut Calando) {
    world.restart_core_with(|_| {});
}

#[when("the core is restarted with a test schema version 16 that adds a column")]
fn restart_core_schema_16(world: &mut Calando) {
    // Otherwise the restart upgrades nothing and the scenario cannot fail.
    assert_eq!(
        TEST_SCHEMA_16.len(),
        SCHEMA.len() + 1,
        "the test schema is the real one plus one step: add the new real step to it"
    );
    world.restart_core_with(|r| r.database.schema = &TEST_SCHEMA_16);
}

#[given(expr = "the file of {string} is deleted")]
#[when(expr = "the file of {string} is deleted")]
fn delete_track_file(world: &mut Calando, title: String) {
    let core = world.core();
    let number = core.number(&title);
    std::fs::remove_file(&core.tracks[number].path).expect("delete track file");
}

#[then("the list equals the one from before the restart, every field and the order")]
fn list_equals_before(world: &mut Calando) {
    let before = world.tracks_before.clone().expect("a restart happened");
    assert!(!before.is_empty());
    assert_eq!(world.core().tracks, before);
}

#[then(
    "it arrived without a Scan being sent, and no Scan progress or Scan finished event came before it"
)]
fn arrived_without_scan(world: &mut Calando) {
    let core = world.core();
    assert!(!core.scan_sent);
    let at = core
        .seen
        .iter()
        .position(|e| matches!(e, Event::TrackListChanged(_)))
        .expect("a Track list changed event");
    let scan_events: Vec<&Event> = core.seen[..at]
        .iter()
        .filter(|e| matches!(e, Event::ScanProgress(_) | Event::ScanFinished { .. }))
        .collect();
    assert!(scan_events.is_empty(), "{scan_events:?}");
}

#[then(expr = "no track in it is called {string}")]
fn no_track_called(world: &mut Calando, title: String) {
    assert!(world.core().tracks.iter().all(|t| t.title != title));
}

#[then(expr = "no event arrives within {int} s")]
fn no_event_within(world: &mut Calando, secs: u64) {
    let event = world.core().wait_for(Duration::from_secs(secs), |_| true);
    assert_eq!(event, None);
}

/// The volume is reported at every start, before any library event.
#[then(expr = "no event but Volume changed arrives within {int} s")]
fn no_event_but_volume_within(world: &mut Calando, secs: u64) {
    let event = world.core().wait_for(Duration::from_secs(secs), |e| {
        !matches!(e, Event::VolumeChanged { .. })
    });
    assert_eq!(event, None);
}

#[then(expr = "no Track list changed event arrives within {int} s")]
fn no_list_within(world: &mut Calando, secs: u64) {
    let core = world.core();
    let event = core.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::TrackListChanged(_))
    });
    assert_eq!(event, None);
    assert!(
        !core
            .seen
            .iter()
            .any(|e| matches!(e, Event::TrackListChanged(_)))
    );
}

#[then("the library database exists")]
fn database_exists(world: &mut Calando) {
    assert!(world.database().path.is_file());
}

#[then(expr = "the library database records schema version {int}")]
fn database_version_is(world: &mut Calando, version: i64) {
    assert_eq!(schema_version(&world.database().path), version);
}

#[then(expr = "an error event starts with {string}")]
fn error_starts_with(world: &mut Calando, start: String) {
    let core = world.core();
    let is_error = |e: &Event| matches!(e, Event::Error(_));
    let event = match core.seen.iter().find(|e| is_error(e)) {
        Some(event) => Some(event.clone()),
        None => core.wait_for(Duration::from_secs(2), is_error),
    };
    let Some(Event::Error(message)) = event else {
        panic!("no error event; events: {:?}", core.seen);
    };
    assert!(message.starts_with(&start), "{message}");
    world.last_error = Some(message);
}

#[then(expr = "the error ends with {string}")]
fn error_ends_with(world: &mut Calando, end: String) {
    let message = world
        .last_error
        .clone()
        .expect("an error event was checked");
    let (before, after) = end
        .split_once("<seconds>")
        .expect("<seconds> in the expected text");
    assert!(message.ends_with(after), "{message}");
    let head = &message[..message.len() - after.len()];
    let digits = head.trim_end_matches(|c: char| c.is_ascii_digit());
    assert!(digits.len() < head.len(), "no seconds in {message}");
    assert!(digits.ends_with(before), "{message}");
}

#[then(expr = "the set-aside file still holds {string}")]
fn set_aside_holds(world: &mut Calando, text: String) {
    let file = set_aside_file(world);
    assert_eq!(
        std::fs::read_to_string(file).expect("read set-aside file"),
        text
    );
}

#[then(expr = "the whole error ends with {string}")]
fn whole_error_ends_with(world: &mut Calando, end: String) {
    let message = world.last_error.clone().expect("an error was checked");
    assert!(message.ends_with(&end), "{message}");
}

#[then("nothing was set aside")]
fn nothing_set_aside(world: &mut Calando) {
    let path = world.database().path;
    let folder = std::fs::read_dir(path.parent().expect("a folder")).expect("list the folder");
    let names: Vec<_> = folder.map(|e| e.expect("entry").file_name()).collect();
    let aside = names
        .iter()
        .any(|n| n.to_string_lossy().contains("set-aside"));
    assert!(!aside, "{names:?}");
}

#[when("the music folder is renamed away")]
fn rename_music_folder(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::rename(&folder, folder.with_file_name("Music-unplugged")).expect("rename folder");
}

#[when("the music folder is renamed back")]
fn rename_music_folder_back(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::rename(folder.with_file_name("Music-unplugged"), &folder).expect("rename folder");
}

#[when(expr = "a copy of the file of {string} is added as {string}")]
fn add_copy(world: &mut Calando, title: String, name: String) {
    let core = world.core();
    let source = core.tracks[core.number(&title)].path.clone();
    let extension = source.extension().expect("file has an extension");
    let target = source.with_file_name(name).with_extension(extension);
    std::fs::copy(&source, target).expect("copy file");
}

#[then(expr = "after the new track list, a Track changed event names {string} at its new number")]
fn track_changed_after_list(world: &mut Calando, title: String) {
    let core = world.core();
    let at = core
        .seen
        .iter()
        .rposition(|e| matches!(e, Event::TrackListChanged(_)))
        .expect("a new track list");
    let Event::TrackListChanged(list) = &core.seen[at] else {
        unreachable!()
    };
    let list = list.clone();
    let named: Vec<&str> = core.seen[at..]
        .iter()
        .filter_map(|e| match e {
            Event::TrackChanged(n) => Some(list[*n].title.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(named, [title.as_str()]);
}
