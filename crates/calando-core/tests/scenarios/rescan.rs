use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self};
use std::time::{Duration, Instant};

use calando_core::Track;
use calando_core::control::{Event, ScanHold};
use calando_core::library::SCHEMA;
use cucumber::{given, then, when};

use crate::commands::{Core, progress_events};
use crate::world::*;

/// Every list event of the latest scan, in order: after the scan before it, up to its Scan
/// finished.
pub(crate) fn lists_before_finished(core: &Core) -> Vec<Arc<Vec<Track>>> {
    let finished = |e: &Event| matches!(e, Event::ScanFinished { .. });
    let end = core
        .seen
        .iter()
        .rposition(finished)
        .expect("a Scan finished event");
    let start = core.seen[..end]
        .iter()
        .rposition(finished)
        .map_or(0, |i| i + 1);
    core.seen[start..end]
        .iter()
        .filter_map(|e| match e {
            Event::TrackListChanged(tracks) => Some(tracks.clone()),
            _ => None,
        })
        .collect()
}

pub(crate) fn final_list(core: &Core) -> Arc<Vec<Track>> {
    lists_before_finished(core)
        .pop()
        .expect("a Track list changed event before Scan finished")
}

pub(crate) fn database_ids(path: &Path) -> HashMap<PathBuf, i64> {
    if !path.exists() {
        return HashMap::new();
    }
    let db = rusqlite::Connection::open(path).expect("open the database");
    let mut rows = db.prepare("SELECT path, id FROM tracks").expect("query");
    rows.query_map([], |row| {
        let path: Vec<u8> = row.get(0)?;
        Ok((path, row.get(1)?))
    })
    .expect("ids")
    .map(|row| {
        use std::os::unix::ffi::OsStringExt;
        let (path, id) = row.expect("row");
        (PathBuf::from(OsString::from_vec(path)), id)
    })
    .collect()
}

/// Copies a folder tree, keeping links as links and unreadable files unreadable.
pub(crate) fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create folder");
    for entry in std::fs::read_dir(from).expect("read folder").flatten() {
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().expect("file type");
        if kind.is_symlink() {
            let link = std::fs::read_link(&source).expect("read link");
            std::os::unix::fs::symlink(link, &target).expect("make link");
        } else if kind.is_dir() {
            let mode = entry.metadata().expect("metadata").permissions().mode();
            if mode & 0o444 == 0 {
                // A folder that cannot be listed is copied empty, with its mode.
                std::fs::create_dir(&target).expect("create folder");
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                    .expect("chmod");
            } else {
                copy_tree(&source, &target);
            }
        } else {
            let mode = entry.metadata().expect("metadata").permissions().mode();
            if mode & 0o444 == 0 {
                std::fs::write(&target, "unreadable").expect("write file");
            } else {
                std::fs::copy(&source, &target).expect("copy file");
            }
            std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode))
                .expect("chmod");
        }
    }
}

impl Calando {
    pub(crate) fn in_music_folder(&self, file: &str) -> PathBuf {
        self.music_folder
            .clone()
            .expect("music folder set")
            .join(file)
    }

    pub(crate) fn messy_source(&self, sub: &str) -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test-data/messy"
        ))
        .join(sub)
    }
}

#[given("the music folder is a copy of the whole messy library")]
fn core_messy_whole_copy(world: &mut Calando) {
    let copy = world.home.path("~/Music");
    copy_tree(&world.messy_source(""), &copy);
    world.music_folder = Some(copy.clone());
    world.start_core(copy);
}

#[given("the music folder is the big test library")]
fn core_big(world: &mut Calando) {
    let folder = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-data/big"));
    assert!(
        folder.is_dir(),
        "test-data/big/ is missing: run python3 tools/make-test-library.py --big"
    );
    world.music_folder = Some(folder.clone());
    world.start_core(folder);
}

#[given(expr = "a file {string} holding {string} is added to it")]
fn add_file_holding(world: &mut Calando, name: String, text: String) {
    std::fs::write(world.in_music_folder(&name), text).expect("write file");
}

#[given("the library database was saved by schema version 3 after a scan, with its stamps")]
fn saved_by_version_3(world: &mut Calando) {
    let core = world.core();
    core.scan();
    core.seen.clear();
    let tracks = core.tracks.clone();
    let path = core.database.path.clone();
    world.core = None;
    // The real stamps from the scan: with them a version 3 database would read no file again,
    // so the art only comes if the upgrade makes the next scan read the tags.
    std::fs::remove_file(&path).expect("remove the database");
    let db = rusqlite::Connection::open(&path).expect("create the database");
    for step in &SCHEMA[..3] {
        db.execute_batch(step).expect("schema step");
    }
    for (i, track) in tracks.iter().enumerate() {
        use std::os::unix::ffi::OsStrExt;
        let id = i as i64 + 1;
        let stamp = track.stamp.expect("a scanned track has a stamp");
        db.execute(
            "INSERT INTO tracks (id, path, title, album, number, length_ns, album_artist, disc,
                                 compilation, modified_ns, size, position)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                id,
                track.path.as_os_str().as_bytes(),
                track.title,
                track.album,
                track.number,
                track.length.as_nanos() as i64,
                track.album_artist,
                track.disc,
                track.compilation,
                stamp.modified_ns,
                stamp.size as i64,
                i as i64,
            ],
        )
        .expect("insert track");
        for (position, name) in track.artists.iter().enumerate() {
            db.execute(
                "INSERT INTO track_artists VALUES (?, ?, ?)",
                rusqlite::params![id, position as i64, name],
            )
            .expect("insert artist");
        }
    }
    db.pragma_update(None, "user_version", 3)
        .expect("set version");
    drop(db);
    let folder = world.music_folder.clone().expect("music folder set");
    let mut core = Core::start(vec![folder], world.database(), None, world.watching);
    let loaded = core.wait_for(Duration::from_secs(2), |e| {
        matches!(e, Event::TrackListChanged(_))
    });
    assert!(loaded.is_some(), "the version 3 list loads");
    core.seen.clear();
    world.core = Some(core);
    std::fs::remove_dir_all(world.art_folder()).expect("remove the art folder");
}

#[given("the library database was saved by schema version 2 after a scan")]
fn saved_by_version_2(world: &mut Calando) {
    let core = world.core();
    core.scan();
    core.seen.clear();
    let tracks = core.tracks.clone();
    let path = core.database.path.clone();
    world.core = None;
    // Written by hand: this Calando's save writes columns version 2 does not have.
    std::fs::remove_file(&path).expect("remove the database");
    let db = rusqlite::Connection::open(&path).expect("create the database");
    db.execute_batch(SCHEMA[0]).expect("schema step 1");
    db.execute_batch(SCHEMA[1]).expect("schema step 2");
    for (i, track) in tracks.iter().enumerate() {
        use std::os::unix::ffi::OsStrExt;
        let id = i as i64 + 1;
        db.execute(
            "INSERT INTO tracks (id, path, title, album, number, length_ns, album_artist, disc,
                                 compilation)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                id,
                track.path.as_os_str().as_bytes(),
                track.title,
                track.album,
                track.number,
                track.length.as_nanos() as i64,
                track.album_artist,
                track.disc,
                track.compilation,
            ],
        )
        .expect("insert track");
        for (position, name) in track.artists.iter().enumerate() {
            db.execute(
                "INSERT INTO track_artists VALUES (?, ?, ?)",
                rusqlite::params![id, position as i64, name],
            )
            .expect("insert artist");
        }
    }
    db.pragma_update(None, "user_version", 2)
        .expect("set version");
    drop(db);
    let folder = world.music_folder.clone().expect("music folder set");
    let mut core = Core::start(vec![folder], world.database(), None, world.watching);
    let loaded = core.wait_for(Duration::from_secs(2), |e| {
        matches!(e, Event::TrackListChanged(_))
    });
    assert!(loaded.is_some(), "the version 2 list loads");
    core.seen.clear();
    world.core = Some(core);
}

#[given("the scan will be held before making thumbnails")]
fn hold_before_thumbnails(world: &mut Calando) {
    let hold = ScanHold {
        after: 0,
        held: Arc::new(AtomicBool::new(false)),
        released: Arc::new(AtomicBool::new(false)),
        panic: Arc::new(AtomicBool::new(false)),
        before_thumbnails: true,
    };
    let held = hold.clone();
    world.restart_core_with(|r| r.hold = Some(held));
    world.hold = Some(hold);
}

#[given(expr = "the scan will be held after {int} files")]
pub(crate) fn hold_scan(world: &mut Calando, after: usize) {
    let hold = ScanHold {
        after,
        held: Arc::new(AtomicBool::new(false)),
        released: Arc::new(AtomicBool::new(false)),
        panic: Arc::new(AtomicBool::new(false)),
        before_thumbnails: false,
    };
    let held = hold.clone();
    world.restart_core_with(|r| r.hold = Some(held));
    world.hold = Some(hold);
}

/// The file's modification time, put back after `change`.
fn keeping_modified(path: &Path, change: impl FnOnce()) {
    let modified = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .expect("modification time");
    change();
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open file");
    file.set_modified(modified).expect("set modification time");
}

#[when(
    expr = "the title in {string} is changed to {string} in place, keeping its modification time"
)]
fn change_title_in_place(world: &mut Calando, file: String, title: String) {
    let path = world.in_music_folder(&file);
    let old = world
        .core()
        .tracks
        .iter()
        .find(|t| t.path == path)
        .unwrap_or_else(|| panic!("no track for {}", path.display()))
        .title
        .clone();
    assert_eq!(old.len(), title.len(), "the new title must keep the size");
    keeping_modified(&path, || {
        let mut bytes = std::fs::read(&path).expect("read file");
        let at = bytes
            .windows(old.len())
            .position(|w| w == old.as_bytes())
            .unwrap_or_else(|| panic!("{old:?} not in the file's bytes"));
        bytes[at..at + old.len()].copy_from_slice(title.as_bytes());
        std::fs::write(&path, bytes).expect("write file");
    });
}

#[when(expr = "the modification time of {string} is moved {int} s later")]
fn move_modified(world: &mut Calando, file: String, secs: u64) {
    let path = world.in_music_folder(&file);
    let modified = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .expect("modification time");
    let file = std::fs::File::options()
        .write(true)
        .open(&path)
        .expect("open file");
    file.set_modified(modified + Duration::from_secs(secs))
        .expect("set modification time");
}

#[when(expr = "{int} zero bytes are added to the end of {string}, keeping its modification time")]
fn add_zero_bytes(world: &mut Calando, count: usize, file: String) {
    let path = world.in_music_folder(&file);
    keeping_modified(&path, || {
        use std::io::Write;
        let mut f = std::fs::File::options()
            .append(true)
            .open(&path)
            .expect("open file");
        f.write_all(&vec![0; count]).expect("append");
    });
}

#[given(expr = "{string} is moved out of the music folder")]
#[when(expr = "{string} is moved out of the music folder")]
fn move_out(world: &mut Calando, file: String) {
    let path = world.in_music_folder(&file);
    let away = world.home.path("~/moved-away");
    std::fs::create_dir_all(&away).expect("create folder");
    let target = away.join(&file);
    std::fs::rename(&path, &target).expect("move file");
    world.moved = Some((path, target));
}

#[when(expr = "{string} is moved back")]
fn move_back(world: &mut Calando, _file: String) {
    let (path, away) = world.moved.take().expect("a file was moved out");
    std::fs::rename(away, path).expect("move file back");
}

#[when(expr = "a copy of {string} is added to the music folder as {string}")]
fn add_folder_copy(world: &mut Calando, sub: String, name: String) {
    copy_tree(&world.messy_source(&sub), &world.in_music_folder(&name));
}

#[when("the scan is held")]
pub(crate) fn scan_is_held(world: &mut Calando) {
    let held = world.hold.clone().expect("a hold was set").held;
    let until = Instant::now() + Duration::from_secs(30);
    while !held.load(Ordering::Relaxed) {
        assert!(
            Instant::now() < until,
            "the scan reached the hold within 30 s"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[when("the core is stopped")]
fn stop_core(world: &mut Calando) {
    let Core { handle, events, .. } = world.core.take().expect("the core was started");
    let (done, ended) = mpsc::channel();
    let started = Instant::now();
    std::thread::spawn(move || {
        drop(handle);
        let _ = done.send(());
    });
    world.stopping = Some((started, ended, events));
}

#[when("the hold is released")]
fn release_hold(world: &mut Calando) {
    let hold = world.hold.clone().expect("a hold was set");
    hold.released.store(true, Ordering::Relaxed);
}

#[then(expr = "it stopped within {int} s")]
fn stopped_within_secs(world: &mut Calando, secs: u64) {
    let (started, ended, _) = world.stopping.as_ref().expect("the core was stopped");
    let left = (*started + Duration::from_secs(secs)).saturating_duration_since(Instant::now());
    assert!(
        ended.recv_timeout(left).is_ok(),
        "the core stopped within {secs} s"
    );
}

#[then("no Scan finished event arrived")]
fn no_scan_finished(world: &mut Calando) {
    let (_, _, events) = world.stopping.as_ref().expect("the core was stopped");
    let finished: Vec<Event> = events
        .try_iter()
        .filter(|e| matches!(e, Event::ScanFinished { .. }))
        .collect();
    assert!(finished.is_empty(), "{finished:?}");
}

#[then(expr = "after {int} s the library database holds no tracks")]
fn database_empty_after(world: &mut Calando, secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
    let path = world.database().path;
    if path.exists() {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        let count: i64 = db
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get(0))
            .unwrap_or(0);
        assert_eq!(count, 0);
    }
}

#[then("no Track list changed event came after the Scan was sent")]
fn no_list_after_scan(world: &mut Calando) {
    let core = world.core();
    assert!(core.scan_sent);
    let lists = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::TrackListChanged(_)))
        .count();
    assert_eq!(lists, 0);
}

#[then(expr = "a track in it is called {string}")]
fn a_track_called(world: &mut Calando, title: String) {
    let core = world.core();
    let is_list = |e: &Event| matches!(e, Event::TrackListChanged(_));
    if !core.seen.iter().any(is_list)
        && let Some(event) = core.wait_for(Duration::from_secs(2), is_list)
    {
        core.seen.push(event);
    }
    assert!(
        core.tracks.iter().any(|t| t.title == title),
        "no {title:?} in {:?}",
        core.tracks.iter().map(|t| &t.title).collect::<Vec<_>>()
    );
}

#[then(expr = "the list has {int} tracks")]
fn the_list_has(world: &mut Calando, count: usize) {
    let list = final_list(world.core());
    assert_eq!(list.len(), count);
}

#[then(expr = "{string} has the same database id that {string} had")]
fn same_id_as(world: &mut Calando, title: String, _before: String) {
    same_id(world, &title);
}

#[then(expr = "{string} has the same database id it had before it was moved")]
fn same_id_as_before(world: &mut Calando, title: String) {
    same_id(world, &title);
}

fn same_id(world: &mut Calando, title: &str) {
    let core = world.core();
    let path = core.tracks[core.number(title)].path.clone();
    let now = database_ids(&world.database().path);
    let before = world.ids_before.get(&path).expect("an id before");
    assert_eq!(now.get(&path), Some(before));
}

#[then(expr = "the library database still holds {string}, marked as gone")]
fn still_held_as_gone(world: &mut Calando, title: String) {
    let db = rusqlite::Connection::open(world.database().path).expect("open the database");
    let positions: Vec<Option<i64>> = db
        .prepare("SELECT position FROM tracks WHERE title = ?")
        .expect("query")
        .query_map([&title], |r| r.get(0))
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("positions");
    assert_eq!(positions, [None]);
}

#[then("the library database marks nothing as gone")]
fn nothing_gone(world: &mut Calando) {
    let db = rusqlite::Connection::open(world.database().path).expect("open the database");
    let gone: i64 = db
        .query_row(
            "SELECT count(*) FROM tracks WHERE position IS NULL",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(gone, 0);
}

#[then(
    expr = "a Track list changed event arrives before the Scan finished event, listing fewer than {int} tracks"
)]
fn early_list(world: &mut Calando, count: usize) {
    let lists = lists_before_finished(world.core());
    assert!(
        lists.first().is_some_and(|l| l.len() < count),
        "list sizes: {:?}",
        lists.iter().map(|l| l.len()).collect::<Vec<_>>()
    );
}

#[then("every Track list changed event lists its tracks in the same order as the list")]
fn lists_in_order(world: &mut Calando) {
    let lists = lists_before_finished(world.core());
    let last = lists.last().expect("a list");
    let place: HashMap<&Path, usize> = last
        .iter()
        .enumerate()
        .map(|(i, t)| (t.path.as_path(), i))
        .collect();
    for list in &lists {
        let places: Vec<usize> = list.iter().map(|t| place[t.path.as_path()]).collect();
        assert!(places.is_sorted(), "{places:?}");
    }
}

#[then(expr = "a Track list changed event before Scan finished lists exactly {int} tracks")]
fn some_list_exactly(world: &mut Calando, count: usize) {
    let sizes: Vec<usize> = lists_before_finished(world.core())
        .iter()
        .map(|l| l.len())
        .collect();
    assert!(sizes.contains(&count), "list sizes: {sizes:?}");
}

#[then(expr = "every Track list changed event until Scan finished lists at least {int} tracks")]
fn every_list_at_least(world: &mut Calando, count: usize) {
    let sizes: Vec<usize> = lists_before_finished(world.core())
        .iter()
        .map(|l| l.len())
        .collect();
    assert!(sizes.iter().all(|&n| n >= count), "list sizes: {sizes:?}");
}

#[then("the last Scan progress says the same done, total and failed as the first scan's last")]
fn same_last_progress(world: &mut Calando) {
    let first = world.first_scan_last_progress.expect("a first scan");
    let last = progress_events(world.core()).last().copied();
    assert_eq!(last, Some(first));
}

#[when(expr = "{string} gets its write permission back")]
fn folder_writable(world: &mut Calando, folder: String) {
    let path = world.home.path(&folder);
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}
