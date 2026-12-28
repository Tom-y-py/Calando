use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use calando_core::control::{Command, Event, ScanHold};
use calando_core::watch::Watching;
use cucumber::{given, then, when};

use crate::commands::Core;
use crate::rescan::{copy_tree, database_ids, lists_before_finished};
use crate::world::*;

pub(crate) fn ids_by_title(path: &Path) -> HashMap<String, i64> {
    if !path.exists() {
        return HashMap::new();
    }
    let db = rusqlite::Connection::open(path).expect("open the database");
    let mut rows = db
        .prepare("SELECT title, id FROM tracks WHERE position IS NOT NULL")
        .expect("query");
    rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("ids")
        .map(|row| row.expect("row"))
        .collect()
}

fn messy_path(sub: &str) -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/messy"
    ))
    .join(sub)
}

/// Waits for events up to `secs`, keeping them in `seen`; returns early once `done` holds.
pub(crate) fn wait_until(core: &mut Core, secs: f64, done: impl Fn(&Core) -> bool) {
    let until = Instant::now() + Duration::from_secs_f64(secs);
    while !done(core) {
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            return;
        };
        match core.events.recv_timeout(left) {
            Ok(event) => {
                core.note(&event);
                core.seen.push(event);
            }
            Err(_) => return,
        }
    }
}

#[given("Calando watches the music folders")]
fn watching_on(world: &mut Calando) {
    world.watching = Watching::On;
}

#[given("Calando does not watch the music folders")]
fn watching_off(world: &mut Calando) {
    world.watching = Watching::Off;
}

#[given("watching will fail as if the system limit were reached")]
fn watching_limit(world: &mut Calando) {
    world.watching = Watching::LimitReached;
}

#[given(expr = "the music folders are copies of {string} and {string} from the messy library")]
fn two_music_folders(world: &mut Calando, first: String, second: String) {
    let folders = [("~/Music", first), ("~/More", second)].map(|(to, sub)| {
        let copy = world.home.path(to);
        copy_tree(&messy_path(&sub), &copy);
        copy
    });
    world.music_folder = Some(folders[0].clone());
    world.core = Some(Core::start(
        folders.to_vec(),
        world.database(),
        None,
        world.watching,
    ));
}

#[given("the core is restarted with only the first music folder")]
#[when("the core is restarted with only the first music folder")]
fn restart_first_folder(world: &mut Calando) {
    let first = world.home.path("~/Music");
    world.restart_core_with(|r| r.folders = vec![first]);
}

#[when("the core is restarted with both music folders")]
fn restart_both_folders(world: &mut Calando) {
    let both = vec![world.home.path("~/Music"), world.home.path("~/More")];
    world.restart_core_with(|r| r.folders = both);
}

#[when(expr = "{string} from the messy library is copied into the music folder")]
fn copy_messy_file_in(world: &mut Calando, file: String) {
    let source = messy_path(&file);
    let target = world.in_music_folder(source.file_name().unwrap().to_str().unwrap());
    std::fs::copy(source, target).expect("copy file");
}

#[when(expr = "{string} from the messy library is copied into the second music folder")]
fn copy_messy_file_second(world: &mut Calando, file: String) {
    let source = messy_path(&file);
    let target = world.home.path("~/More").join(source.file_name().unwrap());
    std::fs::copy(source, target).expect("copy file");
}

#[when(
    expr = "{string} from the messy library is copied into the music folder slowly, in {int} KB pieces with {int} ms pauses between pieces and between files"
)]
fn slow_copy(world: &mut Calando, sub: String, kb: usize, ms: u64) {
    use std::io::Write;
    let source = messy_path(&sub);
    let target = world.in_music_folder(source.file_name().unwrap().to_str().unwrap());
    std::fs::create_dir_all(&target).expect("create folder");
    let pause = Duration::from_millis(ms);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&source)
        .expect("read folder")
        .map(|e| e.expect("entry").path())
        .collect();
    files.sort();
    for file in files {
        let bytes = std::fs::read(&file).expect("read file");
        let mut out =
            std::fs::File::create(target.join(file.file_name().unwrap())).expect("create");
        for piece in bytes.chunks(kb * 1024) {
            out.write_all(piece).expect("write");
            out.flush().expect("flush");
            std::thread::sleep(pause);
        }
        drop(out);
        std::thread::sleep(pause);
    }
    // Whatever arrived until now came while the copy ran.
    let core = world.core();
    let during: Vec<Event> = core.events.try_iter().collect();
    world.events_during_copy = Some(during);
}

#[then("no event came while the copy was running")]
fn nothing_during_copy(world: &mut Calando) {
    let during = world.events_during_copy.take().expect("a slow copy ran");
    assert!(during.is_empty(), "{during:?}");
}

#[when(expr = "{int} s passes")]
fn seconds_pass(_world: &mut Calando, secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
}

#[when("I send Scan again")]
fn send_scan_again(world: &mut Calando) {
    world.core().handle.send(Command::Scan);
}

#[then(expr = "within {int} s the list has {int} tracks")]
fn within_list_has(world: &mut Calando, secs: u64, count: usize) {
    let core = world.core();
    let finished_with = |core: &Core| {
        core.seen
            .iter()
            .any(|e| matches!(e, Event::ScanFinished { .. }))
            && lists_before_finished(core).last().map(|l| l.len()) == Some(count)
    };
    wait_until(core, secs as f64, finished_with);
    let sizes: Vec<usize> = core
        .seen
        .iter()
        .filter_map(|e| match e {
            Event::TrackListChanged(t) => Some(t.len()),
            Event::ScanFinished { .. } => Some(usize::MAX),
            _ => None,
        })
        .collect();
    assert!(
        finished_with(core),
        "list sizes (MAX = Scan finished): {sizes:?}"
    );
}

#[then(expr = "{int} Scan finished events arrive within {int} s")]
fn scan_finished_count(world: &mut Calando, count: usize, secs: u64) {
    let core = world.core();
    let finished = |core: &Core| {
        core.seen
            .iter()
            .filter(|e| matches!(e, Event::ScanFinished { .. }))
            .count()
    };
    wait_until(core, secs as f64, |c| finished(c) >= count);
    assert_eq!(finished(core), count);
}

#[then("no error event arrived")]
fn no_error_arrived(world: &mut Calando) {
    let core = world.core();
    core.seen.extend(core.events.try_iter());
    let errors: Vec<&Event> = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::Error(_)))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[when("every file in the music folder is read from start to end")]
fn read_every_file(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    for file in walk(&folder) {
        if file.is_file() {
            std::fs::read(&file).expect("read file");
        }
    }
}

#[given(expr = "{string} is renamed to {string}")]
#[when(expr = "{string} is renamed to {string}")]
fn rename_in_music_folder(world: &mut Calando, from: String, to: String) {
    let (from, to) = (world.in_music_folder(&from), world.in_music_folder(&to));
    std::fs::create_dir_all(to.parent().expect("parent")).expect("create folder");
    std::fs::rename(from, to).expect("rename");
}

#[given(expr = "{string} is deleted")]
#[when(expr = "{string} is deleted")]
fn delete_in_music_folder(world: &mut Calando, file: String) {
    let path = world.in_music_folder(&file);
    if path.is_dir() {
        std::fs::remove_dir_all(path).expect("delete folder");
    } else {
        std::fs::remove_file(path).expect("delete file");
    }
}

#[given(expr = "a copy of {string} with the same modification time is added as {string}")]
#[when(expr = "a copy of {string} with the same modification time is added as {string}")]
fn copy_same_time(world: &mut Calando, from: String, to: String) {
    let (from, to) = (world.in_music_folder(&from), world.in_music_folder(&to));
    std::fs::create_dir_all(to.parent().expect("parent")).expect("create folder");
    std::fs::copy(&from, &to).expect("copy file");
    let modified = std::fs::metadata(&from)
        .and_then(|m| m.modified())
        .expect("modification time");
    std::fs::File::options()
        .write(true)
        .open(&to)
        .expect("open file")
        .set_modified(modified)
        .expect("set modification time");
}

#[when("the core is stopped for good")]
fn stop_for_good(world: &mut Calando) {
    let old = world.core.take().expect("the core was started");
    world.stopped = Some((old.folders.clone(), old.database.clone()));
    drop(old);
}

#[when("the core is started again")]
fn start_again(world: &mut Calando) {
    let (folders, database) = world.stopped.take().expect("the core was stopped");
    world.core = Some(Core::start(folders, database, None, world.watching));
}

#[then(expr = "{string} has the same database id it had after the first scan")]
fn same_id_by_title(world: &mut Calando, title: String) {
    let before = world.ids_by_title.get(&title).copied();
    assert!(before.is_some(), "{title:?} had an id after the first scan");
    let now = ids_by_title(&world.database().path).get(&title).copied();
    assert_eq!(now, before);
}

#[then(expr = "{string} has a database id no file had after the first scan")]
fn new_id(world: &mut Calando, file: String) {
    let path = world.in_music_folder(&file);
    let id = *database_ids(&world.database().path)
        .get(&path)
        .unwrap_or_else(|| panic!("no row for {}", path.display()));
    assert!(
        !world.ids_before.values().any(|&before| before == id),
        "id {id} was in use after the first scan"
    );
}

#[then(expr = "the error mentions {string}")]
fn error_mentions(world: &mut Calando, text: String) {
    let message = world
        .last_error
        .clone()
        .expect("an error event was checked");
    assert!(message.contains(&text), "{message}");
}

#[given(expr = "the next scan will fail unexpectedly after {int} files")]
fn scan_will_panic(world: &mut Calando, after: usize) {
    let hold = ScanHold {
        after,
        held: Arc::new(AtomicBool::new(false)),
        released: Arc::new(AtomicBool::new(true)),
        panic: Arc::new(AtomicBool::new(true)),
        before_thumbnails: false,
    };
    let held = hold.clone();
    world.restart_core_with(|r| r.hold = Some(held));
    world.hold = Some(hold);
}
