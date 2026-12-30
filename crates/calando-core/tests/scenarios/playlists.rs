use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use calando_core::control::{Command, Entry, Event, Kind, Node};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::world::*;

#[derive(Debug, Default)]
pub(crate) struct PlaylistTest {
    /// Every playlist or folder's id, deleted ones too.
    ids: HashMap<String, i64>,
    made: Option<i64>,
    /// The tree before the last command, and each entry's date by playlist.
    before: Arc<Vec<Node>>,
    /// How many Problems changed events came before the last command.
    pub(crate) problems_seen: usize,
    dates: Vec<i64>,
    pub(crate) noted_ms: i64,
    last: Arc<Vec<Node>>,
    /// The error the last command got instead of a change.
    refused: Option<String>,
    edits: u8,
    chosen: Option<(i64, PathBuf)>,
    lock: Option<rusqlite::Connection>,
    /// The database file as a newer Calando left it.
    newer: Vec<u8>,
}

/// Quoted titles: "Loud" and "Neon Rain".
fn titles(text: &str) -> Vec<String> {
    let parts = text.split('"').skip(1).step_by(2);
    parts.map(str::to_string).collect()
}

pub(crate) fn entries(node: &Node) -> &[Entry] {
    match &node.kind {
        Kind::Playlist(entries) => entries,
        Kind::Folder => panic!("{} is a folder", node.name),
    }
}

impl Calando {
    /// Sends a command and waits until it is answered, by the changed playlists or an error.
    pub(crate) fn edit(&mut self, command: Command) {
        self.playlists.before = self.core().playlists.clone();
        self.playlists.problems_seen = self.core().problems_seen.len();
        self.core().handle.send(command);
        // Commands are answered in order: what comes before this volume answers the edit.
        self.playlists.edits += 1;
        let mark = self.playlists.edits;
        self.core().handle.send(Command::SetVolume(mark));
        let core = self.core();
        let seen = core.seen.len();
        let done = core.wait_for(
            Duration::from_secs(10),
            |e| matches!(e, Event::VolumeChanged { volume, .. } if *volume == mark),
        );
        assert!(done.is_some(), "the core answers");
        let refused = core.seen[seen..].iter().find_map(|e| match e {
            Event::Error(message) => Some(message.clone()),
            _ => None,
        });
        let last = core.playlists.clone();
        self.playlists.refused = refused;
        self.playlists.last = last;
        let core = self.core();
        for node in core.playlists.clone().iter() {
            self.playlists.ids.insert(node.name.clone(), node.id);
        }
        let made = self.core().seen.iter().rev().find_map(|e| match e {
            Event::PlaylistMade(id) => Some(*id),
            _ => None,
        });
        self.playlists.made = made;
    }

    pub(crate) fn id(&self, name: &str) -> i64 {
        self.playlists.ids[name]
    }

    pub(crate) fn node(&mut self, name: &str) -> Node {
        let nodes = self.core().playlists.clone();
        let mut found = nodes.iter().filter(|n| n.name == name);
        let node = found
            .next()
            .unwrap_or_else(|| panic!("no {name:?} in {nodes:#?}"));
        assert!(found.next().is_none(), "one {name:?}");
        node.clone()
    }

    fn paths(&mut self, tracks: &str) -> Vec<PathBuf> {
        let core = self.core();
        let path = |title: &String| core.tracks[core.number(title)].path.clone();
        titles(tracks).iter().map(path).collect()
    }

    fn create(&mut self, name: &str, folder: Option<&str>, tracks: &str) {
        let folder = folder.map(|f| self.id(f));
        let tracks = self.paths(tracks);
        self.edit(Command::CreatePlaylist {
            name: name.to_string(),
            folder,
            tracks,
        });
    }

    fn sidebar(&mut self) -> Vec<String> {
        let nodes = self.core().playlists.clone();
        let depth = |node: &Node| {
            let mut depth = 0;
            let mut parent = node.parent;
            while let Some(id) = parent {
                depth += 1;
                parent = nodes.iter().find(|n| n.id == id).and_then(|n| n.parent);
            }
            depth
        };
        let line = |n: &Node| match depth(n) {
            0 => n.name.clone(),
            d => format!("{} {}", "-".repeat(d), n.name),
        };
        nodes.iter().map(line).collect()
    }
}

#[given(regex = r#"^a playlist "([^"]*)" with (.+)$"#)]
#[when(regex = r#"^I create the playlist "([^"]*)" with (.+)$"#)]
fn create_with(world: &mut Calando, name: String, tracks: String) {
    world.create(&name, None, &tracks);
    world.playlists.dates = entries(&world.node(&name))
        .iter()
        .map(|e| e.added_ms)
        .collect();
}

#[given(expr = "I create the playlist {string}")]
#[when(expr = "I create the playlist {string}")]
fn create_empty(world: &mut Calando, name: String) {
    world.create(&name, None, "");
}

#[given(expr = "I create the playlist {string} in {string}")]
fn create_inside(world: &mut Calando, name: String, folder: String) {
    world.create(&name, Some(&folder), "");
}

#[given(expr = "I create the folder {string}")]
#[when(expr = "I create the folder {string}")]
fn create_folder(world: &mut Calando, name: String) {
    world.edit(Command::CreateFolder { name, folder: None });
}

#[given(expr = "I create the folder {string} in {string}")]
fn create_folder_inside(world: &mut Calando, name: String, parent: String) {
    let folder = Some(world.id(&parent));
    world.edit(Command::CreateFolder { name, folder });
}

#[when(expr = "I rename {string} to {string}")]
fn rename(world: &mut Calando, name: String, to: String) {
    let id = world.id(&name);
    world.edit(Command::RenameNode(id, to));
}

#[given(expr = "I delete {string}")]
#[when(expr = "I delete {string}")]
fn delete(world: &mut Calando, name: String) {
    let id = world.id(&name);
    world.edit(Command::DeleteNode(id));
}

#[given(regex = r#"^I add (.+) to "([^"]*)"$"#)]
#[when(regex = r#"^I add (.+) to (?:the deleted playlist )?"([^"]*)"$"#)]
fn add(world: &mut Calando, tracks: String, name: String) {
    let paths = world.paths(&tracks);
    let id = world.id(&name);
    world.edit(Command::AddToPlaylist(id, paths));
}

#[when(regex = r#"^I remove rows? (\d+)(?: and (\d+))? of "([^"]*)"$"#)]
fn remove(world: &mut Calando, one: usize, two: String, name: String) {
    let node = world.node(&name);
    let places = [Some(one), two.parse().ok()];
    let ids = places.iter().flatten().map(|p| entries(&node)[p - 1].id);
    world.edit(Command::RemoveFromPlaylist {
        playlist: node.id,
        entries: ids.collect(),
    });
}

#[when("I undo the removal")]
fn undo(world: &mut Calando) {
    world.edit(Command::UndoRemove);
}

#[when(regex = r#"^I move row (\d+) of "([^"]*)" to place (\d+)$"#)]
fn move_track(world: &mut Calando, from: usize, name: String, to: usize) {
    let node = world.node(&name);
    world.edit(Command::MoveInPlaylist {
        playlist: node.id,
        entry: entries(&node)[from - 1].id,
        to: to - 1,
    });
}

#[given(expr = "I move {string} into {string}")]
#[when(expr = "I move {string} into {string}")]
fn move_into(world: &mut Calando, name: String, folder: String) {
    let (node, folder) = (world.id(&name), Some(world.id(&folder)));
    world.edit(Command::MoveNode {
        node,
        folder,
        place: usize::MAX,
    });
}

#[when(expr = "I move {string} to the top level at place {int}")]
fn move_to_top(world: &mut Calando, name: String, place: usize) {
    let node = world.id(&name);
    world.edit(Command::MoveNode {
        node,
        folder: None,
        place: place - 1,
    });
}

#[given("I scan")]
#[when("I scan")]
fn scan(world: &mut Calando) {
    world.core().scan();
}

#[given("the library database cannot be written")]
#[when("the library database cannot be written")]
fn read_only(world: &mut Calando) {
    set_writable(world, false);
}

#[given("the library database can be written again")]
#[when("the library database can be written again")]
fn writable_again(world: &mut Calando) {
    set_writable(world, true);
}

fn set_writable(world: &Calando, writable: bool) {
    let path = world.database().path;
    let folder = path.parent().expect("a folder").to_path_buf();
    let (file_mode, folder_mode) = if writable {
        (0o644, 0o755)
    } else {
        (0o444, 0o555)
    };
    let mode = std::fs::Permissions::from_mode;
    std::fs::set_permissions(folder, mode(folder_mode)).expect("chmod");
    std::fs::set_permissions(&path, mode(file_mode)).expect("chmod");
}

#[then(regex = r#"^the change is refused: "([^"]*)"$"#)]
fn refused(world: &mut Calando, message: String) {
    let refused = world.playlists.refused.clone().expect("an error event");
    assert!(refused.starts_with(&message), "{refused}");
    let now = world.core().playlists.clone();
    assert_eq!(now, world.playlists.before);
}

#[given(expr = "{string} is chosen for {string}")]
fn choose(world: &mut Calando, track: String, name: String) {
    let path = world.paths(&format!("{track:?}")).remove(0);
    world.playlists.chosen = Some((world.id(&name), path));
}

#[when("the chosen track is added")]
fn add_chosen(world: &mut Calando) {
    let (id, path) = world.playlists.chosen.take().expect("a track was chosen");
    world.edit(Command::AddToPlaylist(id, vec![path]));
}

#[when(expr = "the file {string} is added to {string}")]
fn add_file(world: &mut Calando, file: String, name: String) {
    let path = world.in_music_folder(&file);
    let id = world.id(&name);
    world.edit(Command::AddToPlaylist(id, vec![path]));
}

#[then(expr = "the last track of {string} is the file {string}")]
fn last_is_file(world: &mut Calando, name: String, file: String) {
    loaded(world);
    let node = world.node(&name);
    let last = entries(&node).last().expect("a track");
    assert_eq!(last.path, world.in_music_folder(&file));
    assert!(last.track.is_some());
}

#[then(expr = "{string} was never shown as missing")]
fn never_missing(world: &mut Calando, title: String) {
    for event in &world.core().seen {
        if let Event::PlaylistsChanged(nodes) = event {
            let lists = nodes.iter().filter(|n| n.kind != Kind::Folder);
            let missing = lists
                .flat_map(entries)
                .any(|e| e.missing && e.title == title);
            assert!(!missing, "{nodes:#?}");
        }
    }
}

#[when("every file is taken out of the music folder")]
fn empty_folder(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::rename(&folder, folder.with_file_name("Unmounted")).expect("rename folder");
    std::fs::create_dir(&folder).expect("create folder");
}

#[when("every file is put back")]
fn fill_folder(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::remove_dir(&folder).expect("remove the empty folder");
    std::fs::rename(folder.with_file_name("Unmounted"), &folder).expect("rename folder");
}

#[when("the core is restarted on its database as schema version 10 left it")]
fn restart_from_version_10(world: &mut Calando) {
    let path = world.database().path;
    world.restart_core_with(|_| {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        db.execute_batch(
            "DROP TABLE home_page; ALTER TABLE queue_state DROP COLUMN from_origin;
             ALTER TABLE queue_state DROP COLUMN from_playlist;
             ALTER TABLE queue_state DROP COLUMN picked;
             ALTER TABLE plays DROP COLUMN origin; ALTER TABLE plays DROP COLUMN playlist;
             DROP TABLE artist_page; ALTER TABLE queue_state DROP COLUMN from_artist;
             ALTER TABLE tracks DROP COLUMN release_type;
             ALTER TABLE tracks DROP COLUMN read_again;
             DROP TABLE plays; ALTER TABLE queue_state DROP COLUMN heard_ns;
             DROP TABLE playlist_entries; DROP TABLE playlist_nodes; 
             ALTER TABLE tracks DROP COLUMN unscanned;
             ALTER TABLE queue_state DROP COLUMN goes_on; PRAGMA user_version = 10;",
        )
        .expect("take schema steps 11 to 15 back");
    });
}

#[when("the core is restarted while another program locks the database")]
fn restart_locked(world: &mut Calando) {
    let path = world.database().path;
    let mut lock = None;
    world.restart_core_with(|_| {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        db.execute_batch("BEGIN EXCLUSIVE").expect("lock");
        lock = Some(db);
    });
    world.playlists.lock = lock;
}

/// The core waits 5 s for the lock before it gives up.
#[then("the locked database is reported")]
fn lock_reported(world: &mut Calando) {
    let error = world
        .core()
        .wait_for(Duration::from_secs(10), |e| matches!(e, Event::Error(_)));
    let Some(Event::Error(message)) = error else {
        panic!("no error event");
    };
    assert!(message.ends_with("it was left as it is"), "{message}");
}

#[when("the database is unlocked")]
fn unlock(world: &mut Calando) {
    world.playlists.lock = None;
}

/// The playlists may still be on their way after a restart.
fn loaded(world: &mut Calando) {
    let core = world.core();
    if core.playlists.is_empty() {
        core.wait_for(Duration::from_secs(2), |e| {
            matches!(e, Event::PlaylistsChanged(_))
        });
    }
}

#[then(regex = r#"^the playlist "([^"]*)" holds (.+)$"#)]
fn holds(world: &mut Calando, name: String, tracks: String) {
    loaded(world);
    let node = world.node(&name);
    let tracks_now = world.core().tracks.clone();
    let shown: Vec<String> = (entries(&node).iter())
        .map(|e| match e.track {
            Some(n) => {
                assert!(!e.missing);
                assert_eq!(tracks_now[n].path, e.path);
                tracks_now[n].title.clone()
            }
            None if e.missing => format!("{} (missing)", e.title),
            None => format!("{} (not in the list)", e.title),
        })
        .collect();
    assert_eq!(shown, titles(&tracks));
}

#[then(expr = "the playlist {string} is empty")]
fn is_empty(world: &mut Calando, name: String) {
    assert!(entries(&world.node(&name)).is_empty());
}

#[then(expr = "the core named {string} as the new playlist")]
fn named_as_made(world: &mut Calando, name: String) {
    assert_eq!(world.playlists.made, Some(world.id(&name)));
}

#[then(expr = "there is no playlist {string}")]
fn no_playlist(world: &mut Calando, name: String) {
    assert!(world.core().playlists.iter().all(|n| n.name != name));
}

#[then("there are no playlists or folders")]
fn none_at_all(world: &mut Calando) {
    assert_eq!(world.sidebar(), Vec::<String>::new());
}

#[then("the sidebar shows:")]
fn sidebar_shows(world: &mut Calando, step: &Step) {
    let rows = &step.table.as_ref().expect("a table").rows;
    let want: Vec<String> = rows.iter().map(|r| r[0].clone()).collect();
    assert_eq!(world.sidebar(), want);
}

#[then("the sidebar is as it was")]
fn sidebar_unchanged(world: &mut Calando) {
    assert!(!world.playlists.before.is_empty());
    let now = world.core().playlists.clone();
    assert_eq!(now, world.playlists.before);
}

#[then(regex = r#"^track (\d+) of "([^"]*)" is the file "([^"]*)"$"#)]
fn is_file(world: &mut Calando, number: usize, name: String, file: String) {
    let node = world.node(&name);
    let path = world.in_music_folder(&file);
    assert_eq!(entries(&node)[number - 1].path, path);
}

#[then(expr = "every track of {string} has the date it was first added")]
fn dates_kept(world: &mut Calando, name: String) {
    let node = world.node(&name);
    let dates: Vec<i64> = entries(&node).iter().map(|e| e.added_ms).collect();
    assert_eq!(dates, world.playlists.dates);
}

#[then("the playlists are the same as before the restart")]
fn same_after_restart(world: &mut Calando) {
    loaded(world);
    // The last edit's tree, read before the restart took the old core away.
    let before = world.playlists.last.clone();
    assert!(before.len() > 2);
    assert_eq!(world.core().playlists, before);
}

fn copy_on_second(world: &Calando) -> PathBuf {
    world.home.path("~/More/Copy of Loud.mp3")
}

/// Copies a file with its modification time.
fn copy_kept(from: PathBuf, to: PathBuf) {
    let modified = std::fs::metadata(&from)
        .and_then(|m| m.modified())
        .expect("modification time");
    std::fs::copy(from, &to).expect("copy file");
    let file = std::fs::File::options().write(true).open(to);
    file.and_then(|f| f.set_modified(modified))
        .expect("set modification time");
}

#[given(expr = "a copy of {string} with its modification time is in the second music folder")]
fn copy_to_second(world: &mut Calando, file: String) {
    copy_kept(world.in_music_folder(&file), copy_on_second(world));
}

#[given(expr = "the playlist {string} is made of the copy in the second music folder")]
fn made_of_copy(world: &mut Calando, name: String) {
    let tracks = vec![copy_on_second(world)];
    world.edit(Command::CreatePlaylist {
        name,
        folder: None,
        tracks,
    });
    assert_eq!(world.playlists.refused, None);
}

#[when(expr = "the copy is copied back as {string}")]
fn copy_back(world: &mut Calando, file: String) {
    let copy = copy_on_second(world);
    let folder = copy.parent().expect("a folder").to_path_buf();
    let mode = std::fs::Permissions::from_mode;
    let now = std::fs::metadata(&folder).expect("metadata").permissions();
    std::fs::set_permissions(&folder, mode(0o755)).expect("chmod");
    copy_kept(copy, world.in_music_folder(&file));
    std::fs::set_permissions(&folder, now).expect("chmod");
}

#[then(regex = r#"^track (\d+) of "([^"]*)" is the copy in the second music folder$"#)]
fn is_copy(world: &mut Calando, number: usize, name: String) {
    let node = world.node(&name);
    assert_eq!(entries(&node)[number - 1].path, copy_on_second(world));
    assert!(entries(&node)[number - 1].track.is_some());
}

#[then("the library database has a first seen date for every track")]
fn all_first_seen(world: &mut Calando) {
    let db = rusqlite::Connection::open(world.database().path).expect("open the database");
    let count = |sql| {
        db.query_row(sql, [], |row| row.get::<_, i64>(0))
            .expect(sql)
    };
    assert!(count("SELECT COUNT(*) FROM tracks") > 0);
    let without = "SELECT COUNT(*) FROM tracks WHERE first_seen_ms IS NULL OR unscanned";
    assert_eq!(count(without), 0);
}

#[when(expr = "another program writes to the database for {int} s")]
fn write_for(world: &mut Calando, secs: u64) {
    let db = rusqlite::Connection::open(world.database().path).expect("open the database");
    db.execute_batch("BEGIN IMMEDIATE")
        .expect("take the write lock");
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs));
        drop(db);
    });
}

fn set_version(path: &std::path::Path, version: i64) {
    let db = rusqlite::Connection::open(path).expect("open the database");
    db.pragma_update(None, "user_version", version)
        .expect("set version");
}

#[when("the core is restarted on a database a newer Calando has used")]
fn restart_newer(world: &mut Calando) {
    let path = world.database().path;
    let mut bytes = Vec::new();
    world.restart_core_with(|_| {
        set_version(&path, 99);
        bytes = std::fs::read(&path).expect("read the database");
    });
    world.playlists.newer = bytes;
}

#[then("only one error event arrived")]
fn one_error(world: &mut Calando) {
    let errors = world.core().seen.iter().filter_map(|e| match e {
        Event::Error(message) => Some(message),
        _ => None,
    });
    let errors: Vec<_> = errors.collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
}

#[then(expr = "the scanned list has {int} tracks")]
fn scanned_list(world: &mut Calando, count: usize) {
    assert_eq!(world.core().tracks.len(), count);
}

#[then("quitting leaves the library database file as the newer Calando left it")]
fn untouched(world: &mut Calando) {
    let path = world.database().path;
    let mut now = Vec::new();
    world.restart_core_with(|_| now = std::fs::read(&path).expect("read the database"));
    assert!(now == world.playlists.newer, "the file changed");
}

#[when("the core is restarted on its own version of the database")]
fn restart_own(world: &mut Calando) {
    let path = world.database().path;
    let version = calando_core::library::SCHEMA.len() as i64;
    world.restart_core_with(|_| set_version(&path, version));
}
