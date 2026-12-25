use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use calando_core::Track;
use calando_core::albums::{self, Album};
use calando_core::config::{self, Config, Env, Warning};
use calando_core::control::{self as core, Command, CoreHandle, Event, ScanHold};
use calando_core::library::{Database, SCHEMA};
use calando_core::player::{Player, PlayerEvent};
use calando_core::problems::{Group, Problem, Subject};
use calando_core::scan::{self, Library};
use calando_core::watch::Watching;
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
    xdg_data_home: Option<OsString>,
    xdg_cache_home: Option<OsString>,
    data_dir: Option<PathBuf>,
    art_dir: Option<PathBuf>,
    /// The art folder's file names, and each album's thumbnail name by title, read when "the
    /// scan has finished".
    art_files_before: Vec<String>,
    thumbnails_before: HashMap<String, String>,
    /// The messy library folder a "copy of" step copied.
    copied_from: Option<PathBuf>,
    tracks_before: Option<std::sync::Arc<Vec<Track>>>,
    problems_before: Option<Arc<Vec<Problem>>>,
    last_error: Option<String>,
    version: Option<String>,
    config: Option<Config>,
    warnings: Vec<Warning>,
    music_folder: Option<PathBuf>,
    library: Option<Library>,
    albums: Option<Vec<Album>>,
    playback: Option<Playback>,
    core: Option<Core>,
    /// Database ids by path, read when "the scan has finished".
    ids_before: HashMap<PathBuf, i64>,
    first_scan_last_progress: Option<calando_core::Progress>,
    hold: Option<ScanHold>,
    watching: Watching,
    /// Database ids by title, read when "the scan has finished".
    ids_by_title: HashMap<String, i64>,
    /// The folders and database of a core stopped for good, to start it again.
    stopped: Option<(Vec<PathBuf>, Database)>,
    events_during_copy: Option<Vec<Event>>,
    /// Where a file moved out of the music folder went, by its place in the folder.
    moved: Option<(PathBuf, PathBuf)>,
    /// A core being stopped: when the stop began, a signal for when it ended, and its events.
    stopping: Option<(Instant, Receiver<()>, Receiver<Event>)>,
}

impl Calando {
    fn new() -> Self {
        Self {
            home: TestHome::new(),
            xdg_config_home: None,
            xdg_data_home: None,
            xdg_cache_home: None,
            data_dir: None,
            art_dir: None,
            art_files_before: Vec::new(),
            thumbnails_before: HashMap::new(),
            copied_from: None,
            tracks_before: None,
            problems_before: None,
            last_error: None,
            version: None,
            config: None,
            warnings: Vec::new(),
            music_folder: None,
            library: None,
            albums: None,
            playback: None,
            core: None,
            ids_before: HashMap::new(),
            first_scan_last_progress: None,
            hold: None,
            watching: Watching::Off,
            ids_by_title: HashMap::new(),
            stopped: None,
            events_during_copy: None,
            moved: None,
            stopping: None,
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
        xdg_data_home: None,
        xdg_cache_home: None,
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
    world.library = Some(scan::scan(&[folder], |_| {}));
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

// --- Playback --------------------------------------------------------------

struct Playback {
    sound: PathBuf,
    player: Player,
    events: Receiver<PlayerEvent>,
    started: Option<Instant>,
    paused_at: Option<Duration>,
    seeked: Option<Instant>,
}

impl std::fmt::Debug for Playback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playback")
            .field("sound", &self.sound)
            .finish()
    }
}

impl Playback {
    fn new(sound: PathBuf) -> Self {
        let (sender, events) = mpsc::channel();
        Self {
            sound,
            player: Player::new(move |_, event| {
                let _ = sender.send(event);
            }),
            events,
            started: None,
            paused_at: None,
            seeked: None,
        }
    }

    /// Waits for the first event `wanted` accepts; the events before it are dropped.
    fn wait_for(
        &self,
        timeout: Duration,
        wanted: impl Fn(&PlayerEvent) -> bool,
    ) -> Option<PlayerEvent> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(event) if wanted(&event) => return Some(event),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        None
    }

    fn play_until_started(&mut self) {
        self.player.play(&self.sound);
        let event = self.wait_for(Duration::from_secs(2), |e| {
            matches!(e, PlayerEvent::Started | PlayerEvent::Error(_))
        });
        assert_eq!(event, Some(PlayerEvent::Started));
        self.started = Some(Instant::now());
    }

    fn position(&self) -> Duration {
        self.player.position().expect("a file is playing")
    }
}

impl Calando {
    fn playback(&mut self) -> &mut Playback {
        self.playback.as_mut().expect("a sound was chosen")
    }
}

fn seconds(minutes: u64, seconds: u64) -> Duration {
    Duration::from_secs(minutes * 60 + seconds)
}

fn assert_near(got: Duration, want: f64, tolerance: f64) {
    let got = got.as_secs_f64();
    assert!(
        (got - want).abs() <= tolerance,
        "position {got:.3} s, wanted {want} s ± {tolerance} s"
    );
}

#[given(expr = "the test sound {string}")]
fn test_sound(world: &mut Calando, file: String) {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/sounds"
    ))
    .join(file);
    assert!(
        path.is_file(),
        "{} is missing: run python3 tools/make-test-sounds.py",
        path.display()
    );
    world.playback = Some(Playback::new(path));
}

#[given(expr = "{string} from the messy library")]
fn messy_file(world: &mut Calando, file: String) {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/messy"
    ))
    .join(file);
    assert!(
        path.is_file(),
        "{} is missing: run python3 tools/make-test-library.py --messy",
        path.display()
    );
    world.playback = Some(Playback::new(path));
}

#[when("I play it")]
fn play_it(world: &mut Calando) {
    let playback = world.playback();
    playback.started = Some(Instant::now());
    let sound = playback.sound.clone();
    playback.player.play(&sound);
}

#[given(expr = "it has played for {int} s")]
fn has_played(world: &mut Calando, secs: u64) {
    world.playback().play_until_started();
    std::thread::sleep(Duration::from_secs(secs));
}

#[then(expr = "sound starts within {float} s")]
fn sound_starts(world: &mut Calando, limit: f64) {
    let playback = world.playback();
    let asked = playback.started.expect("play was asked");
    let event = playback.wait_for(Duration::from_secs(2), |e| {
        matches!(e, PlayerEvent::Started | PlayerEvent::Error(_))
    });
    assert_eq!(event, Some(PlayerEvent::Started));
    let took = asked.elapsed().as_secs_f64();
    assert!(took <= limit, "sound started after {took:.3} s");
    playback.started = Some(Instant::now());
}

#[then(expr = "after {int} s the position is between {float} and {float} s")]
fn position_after(world: &mut Calando, secs: u64, low: f64, high: f64) {
    let playback = world.playback();
    let started = playback.started.expect("sound started");
    std::thread::sleep(
        (started + Duration::from_secs(secs)).saturating_duration_since(Instant::now()),
    );
    let got = playback.position().as_secs_f64();
    assert!((low..=high).contains(&got), "position {got:.3} s");
}

#[when("I pause")]
fn pause(world: &mut Calando) {
    let playback = world.playback();
    playback.player.pause();
    // The output may finish the block it is playing.
    std::thread::sleep(Duration::from_millis(100));
    playback.paused_at = Some(playback.position());
}

#[when("I resume")]
fn resume(world: &mut Calando) {
    world.playback().player.resume();
}

#[when(expr = "I wait {int} s")]
fn wait(_world: &mut Calando, secs: u64) {
    std::thread::sleep(Duration::from_secs(secs));
}

#[then("the position has not moved")]
fn not_moved(world: &mut Calando) {
    let playback = world.playback();
    assert_eq!(Some(playback.position()), playback.paused_at);
}

#[then(expr = "the position is about {int} s past where it was paused")]
fn past_paused(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let paused_at = playback.paused_at.expect("was paused").as_secs_f64();
    assert_near(playback.position(), paused_at + secs as f64, 0.2);
}

#[when(expr = "I seek to {int}:{int}")]
fn seek_to(world: &mut Calando, minutes: u64, secs: u64) {
    let playback = world.playback();
    playback.seeked = Some(Instant::now());
    playback.player.seek(seconds(minutes, secs));
}

#[then(expr = "the position is within {float} s of {int}:{int}")]
fn position_near(world: &mut Calando, tolerance: f64, minutes: u64, secs: u64) {
    let playback = world.playback();
    let target = seconds(minutes, secs);
    let seeked = playback.seeked.expect("seek was asked");
    // The seek is done on the decoding thread; watch for the jump, then read at once.
    let far = target.saturating_sub(Duration::from_secs(5));
    while playback.position() < far {
        assert!(
            seeked.elapsed() < Duration::from_secs(1),
            "the seek did not happen within 1 s"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_near(playback.position(), target.as_secs_f64(), tolerance);
}

#[when("I stop")]
fn stop(world: &mut Calando) {
    let playback = world.playback();
    playback.player.stop();
    // stop() returns once the player's threads have ended, so what is queued now came before it.
    while playback.events.try_recv().is_ok() {}
}

#[then("no more position updates arrive")]
fn no_more_positions(world: &mut Calando) {
    let playback = world.playback();
    let late = playback.wait_for(Duration::from_secs(1), |e| {
        matches!(e, PlayerEvent::Position(_))
    });
    assert_eq!(late, None);
    assert_eq!(playback.player.position(), None);
}

#[then(expr = "\"finished\" arrives within {int} s")]
fn finished_within(world: &mut Calando, secs: u64) {
    let playback = world.playback();
    let event = playback.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, PlayerEvent::Finished | PlayerEvent::Error(_))
    });
    assert_eq!(event, Some(PlayerEvent::Finished));
}

#[then("an error names the file, and no sound starts")]
fn error_names_file(world: &mut Calando) {
    let playback = world.playback();
    let name = playback
        .sound
        .file_name()
        .expect("file name")
        .to_string_lossy()
        .into_owned();
    let event = playback.wait_for(Duration::from_secs(1), |e| {
        matches!(e, PlayerEvent::Started | PlayerEvent::Error(_))
    });
    match event {
        Some(PlayerEvent::Error(message)) => assert!(message.contains(&name), "error: {message}"),
        other => panic!("wanted an error, got {other:?}"),
    }
    let started = playback.wait_for(Duration::from_millis(500), |e| *e == PlayerEvent::Started);
    assert_eq!(started, None);
}

// --- Commands and events ---------------------------------------------------

struct Core {
    folders: Vec<PathBuf>,
    database: Database,
    hold: Option<ScanHold>,
    watching: Watching,
    /// Whether Scan was sent to this core since it started.
    scan_sent: bool,
    handle: CoreHandle,
    events: Receiver<Event>,
    /// Events already taken off the channel by a step that looked through them.
    seen: Vec<Event>,
    tracks: std::sync::Arc<Vec<Track>>,
    asked_to_play: Option<String>,
    /// Every Problems changed list, in the order they came.
    problems_seen: Vec<Arc<Vec<Problem>>>,
    /// How many lists had come when the last command was sent; "the next" list is the one after.
    problems_mark: usize,
    /// The problem the last step checked, for "it is not marked as ignored".
    checked: Option<Problem>,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("seen", &self.seen.len())
            .finish()
    }
}

/// Every test core keeps its database in the test home's ~/.local/share/calando, so its art
/// folder is that home's ~/.cache/calando/art.
fn art_folder_beside(database: &Database) -> PathBuf {
    assert!(
        database.path.ends_with(".local/share/calando/library.db"),
        "test databases live in the test home: {}",
        database.path.display()
    );
    let home = database.path.ancestors().nth(4).expect("the test home");
    home.join(".cache/calando/art")
}

impl Core {
    fn start(
        folders: Vec<PathBuf>,
        database: Database,
        hold: Option<ScanHold>,
        watching: Watching,
    ) -> Self {
        let config = Config {
            music_folders: folders.clone(),
        };
        let (handle, events) = core::start_with_database(
            config,
            database.clone(),
            art_folder_beside(&database),
            hold.clone(),
            watching,
        );
        Self {
            folders,
            database,
            hold,
            watching,
            scan_sent: false,
            handle,
            events,
            seen: Vec::new(),
            tracks: Default::default(),
            asked_to_play: None,
            problems_seen: Vec::new(),
            problems_mark: 0,
            checked: None,
        }
    }

    fn note(&mut self, event: &Event) {
        match event {
            Event::TrackListChanged(tracks) => self.tracks = tracks.clone(),
            Event::ProblemsChanged(problems) => self.problems_seen.push(problems.clone()),
            _ => {}
        }
    }

    fn problems(&self) -> Arc<Vec<Problem>> {
        self.problems_seen.last().cloned().unwrap_or_default()
    }

    /// Waits for the first event `wanted` accepts, keeping the ones before it in `seen`.
    fn wait_for(&mut self, timeout: Duration, wanted: impl Fn(&Event) -> bool) -> Option<Event> {
        let until = Instant::now() + timeout;
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            match self.events.recv_timeout(left) {
                Ok(event) if wanted(&event) => {
                    self.note(&event);
                    return Some(event);
                }
                Ok(event) => {
                    self.note(&event);
                    self.seen.push(event);
                }
                Err(_) => return None,
            }
        }
        None
    }

    /// Scans and waits for the end, keeping every event in `seen`.
    fn scan(&mut self) {
        self.scan_sent = true;
        self.handle.send(Command::Scan);
        let finished = self.wait_for(Duration::from_secs(30), |e| {
            matches!(e, Event::ScanFinished { .. })
        });
        let finished = finished.expect("the scan finished within 30 s");
        self.seen.push(finished);
    }

    fn number(&self, title: &str) -> usize {
        self.tracks
            .iter()
            .position(|t| t.title == title)
            .unwrap_or_else(|| panic!("no track {title:?} in the list"))
    }

    fn title(&self, number: usize) -> &str {
        &self.tracks[number].title
    }
}

impl Calando {
    fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("the core was started")
    }

    /// The test user's default database: ~/.local/share/calando/library.db.
    fn database(&self) -> Database {
        let env = Env {
            home: self.home.0.clone(),
            xdg_config_home: None,
            xdg_data_home: None,
            xdg_cache_home: None,
        };
        Database::new(env.library_database())
    }

    fn start_core(&mut self, folder: PathBuf) {
        let database = self.database();
        self.core = Some(Core::start(vec![folder], database, None, self.watching));
    }

    /// Stops the core and starts a new one on the same folders, with `change` applied first.
    fn restart_core_with(&mut self, change: impl FnOnce(&mut Restart)) {
        let old = self.core.take().expect("the core was started");
        let mut restart = Restart {
            folders: old.folders.clone(),
            database: old.database.clone(),
            hold: old.hold.clone(),
            watching: old.watching,
        };
        self.tracks_before = Some(old.tracks.clone());
        self.problems_before = Some(old.problems());
        drop(old);
        change(&mut restart);
        self.core = Some(Core::start(
            restart.folders,
            restart.database,
            restart.hold,
            restart.watching,
        ));
    }
}

#[given("the music folder is the messy test library")]
fn core_messy(world: &mut Calando) {
    messy_library(world);
    let folder = world.music_folder.clone().expect("music folder set");
    world.start_core(folder);
}

#[given(expr = "the music folder is {string} from the messy library")]
fn core_messy_folder(world: &mut Calando, sub: String) {
    messy_library(world);
    let folder = world
        .music_folder
        .clone()
        .expect("music folder set")
        .join(sub);
    world.start_core(folder);
}

#[when("I send Scan")]
fn send_scan(world: &mut Calando) {
    // A held scan does not finish until released, so the scenario goes on at once.
    if world.hold.is_some() {
        let core = world.core();
        core.scan_sent = true;
        core.handle.send(Command::Scan);
        return;
    }
    world.core().scan();
}

#[given("the scan has finished")]
#[when("the scan has finished")]
fn scan_finished(world: &mut Calando) {
    let core = world.core();
    core.scan();
    let last = progress_events(core).last().copied();
    core.seen.clear();
    world.first_scan_last_progress = last;
    world.ids_before = database_ids(&world.core().database.path);
    world.ids_by_title = ids_by_title(&world.core().database.path);
    world.art_files_before = world.art_files();
    world.thumbnails_before = world.thumbnails_by_album();
}

fn progress_events(core: &Core) -> Vec<calando_core::Progress> {
    core.seen
        .iter()
        .filter_map(|e| match e {
            Event::ScanProgress(p) => Some(*p),
            _ => None,
        })
        .collect()
}

#[then(expr = "the first progress event says {int} of {int} files")]
fn first_progress(world: &mut Calando, done: usize, total: usize) {
    let first = progress_events(world.core())
        .first()
        .copied()
        .expect("a progress event");
    assert_eq!((first.done, first.total), (done, total));
}

#[then(expr = "the last progress event says {int} of {int} files, {int} failed")]
fn last_progress(world: &mut Calando, done: usize, total: usize, failed: usize) {
    let last = progress_events(world.core())
        .last()
        .copied()
        .expect("a progress event");
    assert_eq!((last.done, last.total, last.failed), (done, total, failed));
}

#[then(expr = "a Scan finished event says {int} tracks, {int} failed")]
fn scan_finished_says(world: &mut Calando, tracks: usize, failed: usize) {
    assert!(
        world
            .core()
            .seen
            .contains(&Event::ScanFinished { tracks, failed }),
        "events: {:?}",
        world
            .core()
            .seen
            .iter()
            .filter(|e| !matches!(e, Event::TrackListChanged(_)))
            .collect::<Vec<_>>()
    );
}

#[then(expr = "a Track list changed event lists {int} tracks")]
fn track_list_lists(world: &mut Calando, count: usize) {
    let core = world.core();
    let is_list = |e: &Event| matches!(e, Event::TrackListChanged(_));
    if !core.seen.iter().any(is_list) {
        // After a restart the stored list comes by itself, without a command.
        if let Some(event) = core.wait_for(Duration::from_secs(2), is_list) {
            core.seen.push(event);
        }
    }
    // A scan sends lists while it reads; what counts is the last one before Scan finished.
    if core
        .seen
        .iter()
        .any(|e| matches!(e, Event::ScanFinished { .. }))
    {
        assert_eq!(final_list(core).len(), count);
        return;
    }
    let lists: Vec<usize> = core
        .seen
        .iter()
        .filter_map(|e| match e {
            Event::TrackListChanged(tracks) => Some(tracks.len()),
            _ => None,
        })
        .collect();
    assert_eq!(lists, [count]);
}

#[when(expr = "I send Play for track {int}")]
fn send_play_number(world: &mut Calando, number: usize) {
    world.core().handle.send(Command::Play(number));
}

#[then(expr = "an error event says {string}")]
fn error_says(world: &mut Calando, message: String) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(1), |e| matches!(e, Event::Error(_)));
    assert_eq!(event, Some(Event::Error(message)));
}

#[then("the core still answers: Scan sends Scan finished again")]
fn still_answers(world: &mut Calando) {
    world.core().scan();
}

#[when(expr = "I send Play for {string}")]
fn send_play_title(world: &mut Calando, title: String) {
    let core = world.core();
    let number = core.number(&title);
    core.asked_to_play = Some(title);
    core.handle.send(Command::Play(number));
}

fn track_changed_to(world: &mut Calando, title: &str, within: Duration) {
    let core = world.core();
    let tracks = core.tracks.clone();
    let event = core.wait_for(
        within,
        |e| matches!(e, Event::TrackChanged(n) if tracks[*n].title == title),
    );
    assert!(
        event.is_some(),
        "no Track changed event for {title:?}; before it: {:?}",
        core.seen
    );
}

#[then(expr = "a Track changed event names {string}")]
fn track_changed(world: &mut Calando, title: String) {
    track_changed_to(world, &title, Duration::from_secs(2));
}

#[then(expr = "within {int} s a Track changed event names {string}")]
fn track_changed_within(world: &mut Calando, secs: u64, title: String) {
    track_changed_to(world, &title, Duration::from_secs(secs));
}

#[then("a Playing event follows")]
fn playing_follows(world: &mut Calando) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(2), |e| *e == Event::Playing);
    assert_eq!(event, Some(Event::Playing));
}

#[then(expr = "over the next {int} s position events arrive {float} to {float} s apart")]
fn positions_apart(world: &mut Calando, secs: u64, low: f64, high: f64) {
    let core = world.core();
    let until = Instant::now() + Duration::from_secs(secs);
    let mut arrivals = Vec::new();
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        if core
            .wait_for(left, |e| matches!(e, Event::Position(_)))
            .is_some()
        {
            arrivals.push(Instant::now());
        }
    }
    assert!(
        arrivals.len() >= 2,
        "only {} position events in {secs} s",
        arrivals.len()
    );
    for pair in arrivals.windows(2) {
        let gap = (pair[1] - pair[0]).as_secs_f64();
        assert!(
            (low..=high).contains(&gap),
            "position events {gap:.3} s apart"
        );
    }
}

#[when("I send Pause")]
fn send_pause(world: &mut Calando) {
    world.core().handle.send(Command::Pause);
}

#[when("I send Resume")]
fn send_resume(world: &mut Calando) {
    world.core().handle.send(Command::Resume);
}

#[when("I send Next")]
fn send_next(world: &mut Calando) {
    world.core().handle.send(Command::Next);
}

#[when(expr = "I send Seek to {int}:{int}")]
fn send_seek(world: &mut Calando, minutes: u64, secs: u64) {
    world
        .core()
        .handle
        .send(Command::Seek(seconds(minutes, secs)));
}

#[then("a Paused event arrives")]
fn paused_arrives(world: &mut Calando) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(1), |e| *e == Event::Paused);
    assert_eq!(event, Some(Event::Paused));
}

#[then(expr = "no position events arrive for {int} s")]
fn no_positions(world: &mut Calando, secs: u64) {
    let event = world.core().wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::Position(_))
    });
    assert_eq!(event, None);
}

#[then(expr = "position events arrive again within {float} s")]
fn positions_again(world: &mut Calando, secs: f64) {
    let event = world.core().wait_for(Duration::from_secs_f64(secs), |e| {
        matches!(e, Event::Position(_))
    });
    assert!(event.is_some(), "no position event within {secs} s");
}

#[then(expr = "within {float} s a position event says between {float} and {float} s")]
fn position_between(world: &mut Calando, within: f64, low: f64, high: f64) {
    let event = world.core().wait_for(
        Duration::from_secs_f64(within),
        |e| matches!(e, Event::Position(p) if (low..=high).contains(&p.as_secs_f64())),
    );
    assert!(
        event.is_some(),
        "no position between {low} and {high} s; got {:?}",
        world.core().seen
    );
}

#[then(expr = "no Track changed event arrives within {int} s")]
fn no_track_changed(world: &mut Calando, secs: u64) {
    let core = world.core();
    let asked = core.asked_to_play.clone().expect("a track was played");
    let tracks = core.tracks.clone();
    let other = core.wait_for(
        Duration::from_secs(secs),
        |e| matches!(e, Event::TrackChanged(n) if tracks[*n].title != asked),
    );
    assert_eq!(
        other.map(|e| match e {
            Event::TrackChanged(n) => core.title(n).to_string(),
            _ => unreachable!(),
        }),
        None
    );
}

#[then(expr = "within {int} s a Stopped event arrives")]
fn stopped_within(world: &mut Calando, secs: u64) {
    let event = world
        .core()
        .wait_for(Duration::from_secs(secs), |e| *e == Event::Stopped);
    assert_eq!(event, Some(Event::Stopped));
}

// --- Library database ------------------------------------------------------

/// The current schema plus a test-only step, to check that an older database is upgraded.
static TEST_SCHEMA_6: [&str; 6] = [
    SCHEMA[0],
    SCHEMA[1],
    SCHEMA[2],
    SCHEMA[3],
    SCHEMA[4],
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

struct Restart {
    folders: Vec<PathBuf>,
    database: Database,
    hold: Option<ScanHold>,
    watching: Watching,
}

#[when("the core is restarted")]
fn restart_core(world: &mut Calando) {
    world.restart_core_with(|_| {});
}

#[when("the core is restarted with a test schema version 6 that adds a column")]
fn restart_core_schema_6(world: &mut Calando) {
    world.restart_core_with(|r| r.database.schema = &TEST_SCHEMA_6);
}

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

#[then(expr = "the set-aside file still records schema version {int}")]
fn set_aside_version(world: &mut Calando, version: i64) {
    assert_eq!(schema_version(&set_aside_file(world)), version);
}

#[when("the music folder is renamed away")]
fn rename_music_folder(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::rename(&folder, folder.with_file_name("Music-unplugged")).expect("rename folder");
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

// --- Grouping --------------------------------------------------------------

/// An album as the spec writes it: title, artist, compilation, and per track
/// (disc, number, title, artist), with no disc or number for unnumbered tracks.
type AlbumShape = (
    String,
    String,
    bool,
    Vec<(Option<i64>, Option<i64>, String, String)>,
);

fn spec() -> toml::Table {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/messy-library.toml");
    std::fs::read_to_string(path)
        .expect("read messy-library.toml")
        .parse()
        .expect("messy-library.toml parses")
}

fn spec_cases(spec: &toml::Table) -> &Vec<toml::Value> {
    spec["case"].as_array().expect("[[case]] entries")
}

fn spec_case<'a>(spec: &'a toml::Table, id: &str) -> &'a toml::Table {
    let found: Vec<&toml::Table> = spec_cases(spec)
        .iter()
        .filter_map(|c| c.as_table())
        .filter(|c| c.get("id").and_then(|v| v.as_str()) == Some(id))
        .collect();
    assert_eq!(found.len(), 1, "case {id:?} in messy-library.toml");
    found[0]
}

fn spec_albums(case: &toml::Table) -> Vec<AlbumShape> {
    let text = |t: &toml::Table, key: &str| t[key].as_str().expect(key).to_string();
    let Some(albums) = case.get("album").and_then(|a| a.as_array()) else {
        return Vec::new();
    };
    albums
        .iter()
        .map(|a| {
            let a = a.as_table().expect("album table");
            let tracks = a["tracks"]
                .as_array()
                .expect("tracks")
                .iter()
                .map(|t| {
                    let t = t.as_table().expect("track table");
                    (
                        t.get("disc").and_then(|v| v.as_integer()),
                        t.get("n").and_then(|v| v.as_integer()),
                        text(t, "title"),
                        text(t, "artist"),
                    )
                })
                .collect();
            let compilation = a
                .get("compilation")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            (text(a, "title"), text(a, "artist"), compilation, tracks)
        })
        .collect()
}

impl Calando {
    fn albums(&self) -> &[Album] {
        self.albums.as_deref().expect("the tracks were grouped")
    }

    fn album_shapes(&self) -> Vec<AlbumShape> {
        let tracks = &self.library().tracks;
        self.albums()
            .iter()
            .map(|album| {
                let rows = album
                    .tracks
                    .iter()
                    .map(|&n| {
                        let t = &tracks[n];
                        let number = t.number.map(i64::from);
                        let disc = number.map(|_| i64::from(t.disc.unwrap_or(1)));
                        (disc, number, t.title.clone(), albums::artist_text(t))
                    })
                    .collect();
                (
                    album.title.clone(),
                    album.artist.clone(),
                    album.compilation,
                    rows,
                )
            })
            .collect()
    }
}

#[when("Calando groups the tracks into albums")]
fn group_albums(world: &mut Calando) {
    world.albums = Some(albums::group(&world.library().tracks));
}

#[then(expr = "the albums of case {string} come out as written in messy-library.toml")]
fn case_albums(world: &mut Calando, id: String) {
    let spec = spec();
    let expected = spec_albums(spec_case(&spec, &id));
    assert!(!expected.is_empty(), "case {id:?} lists no albums");
    let actual = world.album_shapes();
    for album in &expected {
        let matches = actual.iter().filter(|a| *a == album).count();
        assert_eq!(
            matches,
            1,
            "spec album {album:?}\nalbums with that title: {:?}",
            actual.iter().filter(|a| a.0 == album.0).collect::<Vec<_>>()
        );
    }
}

#[then(
    "each track_artists entry's title names exactly one track of its case, listed under exactly those artists"
)]
fn track_artists_hold(world: &mut Calando) {
    let spec = spec();
    let mut checked = 0;
    for case in spec_cases(&spec).iter().filter_map(|c| c.as_table()) {
        let Some(entries) = case.get("track_artists").and_then(|v| v.as_array()) else {
            continue;
        };
        let files: Vec<&str> = case["file"]
            .as_array()
            .expect("case files")
            .iter()
            .filter_map(|f| f.get("path").and_then(|p| p.as_str()))
            .collect();
        for entry in entries {
            let title = entry["title"].as_str().expect("title");
            let listed: Vec<&str> = entry["listed_under"]
                .as_array()
                .expect("listed_under")
                .iter()
                .map(|v| v.as_str().expect("artist"))
                .collect();
            let found: Vec<&Track> = world
                .library()
                .tracks
                .iter()
                .filter(|t| t.title == title && files.contains(&world.relative(&t.path).as_str()))
                .collect();
            assert_eq!(found.len(), 1, "tracks called {title:?} in its case");
            assert_eq!(found[0].artists, listed, "{title}");
            checked += 1;
        }
    }
    assert!(checked > 0, "no track_artists entries found");
}

#[then(expr = "there are {int} albums holding {int} tracks, as the spec's library section says")]
fn album_totals(world: &mut Calando, albums: usize, tracks: usize) {
    let spec = spec();
    let library = spec["library"].as_table().expect("[library]");
    assert_eq!(library["albums"].as_integer(), Some(albums as i64));
    assert_eq!(library["tracks"].as_integer(), Some(tracks as i64));
    assert_eq!(world.albums().len(), albums);
    let held: usize = world.albums().iter().map(|a| a.tracks.len()).sum();
    assert_eq!(held, tracks);
}

#[then("every album the spec lists comes out exactly once, and no other album comes out")]
fn albums_exactly_the_spec(world: &mut Calando) {
    let spec = spec();
    let expected: Vec<AlbumShape> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table())
        .flat_map(spec_albums)
        .collect();
    let mut actual = world.album_shapes();
    for album in &expected {
        let at = actual.iter().position(|a| a == album);
        let at = at.unwrap_or_else(|| panic!("spec album did not come out: {album:?}"));
        actual.remove(at);
    }
    assert!(actual.is_empty(), "albums not in the spec: {actual:?}");
}

#[then("the album artists in sort order are the spec's artist_order")]
fn artist_order(world: &mut Calando) {
    let spec = spec();
    let expected: Vec<&str> = spec["library"]["artist_order"]
        .as_array()
        .expect("artist_order")
        .iter()
        .map(|v| v.as_str().expect("artist"))
        .collect();
    assert_eq!(albums::album_artists(world.albums()), expected);
}

// --- Album art ---------------------------------------------------------------

/// The generator's art colours (tools/make-test-library.py), as RGB.
const ART_COLOURS: &[(&str, [u8; 3])] = &[
    ("black", [0x00, 0x00, 0x00]),
    ("blue", [0x00, 0x00, 0xff]),
    ("green", [0x00, 0xa0, 0x00]),
    ("grey", [0x80, 0x80, 0x80]),
    ("navy", [0x00, 0x00, 0x80]),
    ("orange", [0xff, 0x80, 0x00]),
    ("pink", [0xff, 0x80, 0xc0]),
    ("purple", [0x80, 0x00, 0x80]),
    ("red", [0xff, 0x00, 0x00]),
    ("teal", [0x00, 0x80, 0x80]),
    ("white", [0xff, 0xff, 0xff]),
    ("yellow", [0xff, 0xff, 0x00]),
];
/// JPEG shifts colours a little; the test colours are much further apart than this.
const COLOUR_TOLERANCE: i32 = 24;

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

impl Calando {
    fn art_folder(&self) -> PathBuf {
        self.home.path("~/.cache/calando/art")
    }

    /// The art folder's file names, sorted; none when the folder is missing.
    fn art_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.art_folder()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn current_albums(&self) -> Vec<Album> {
        albums::group(&self.core.as_ref().expect("the core was started").tracks)
    }

    /// The one album with this title, and with this artist when one is given.
    fn album_named(&self, title: &str, artist: Option<&str>) -> Album {
        let found: Vec<Album> = self
            .current_albums()
            .into_iter()
            .filter(|a| a.title == title && artist.is_none_or(|artist| a.artist == artist))
            .collect();
        assert_eq!(found.len(), 1, "albums called {title:?} by {artist:?}");
        found.into_iter().next().expect("one album")
    }

    fn thumbnails_by_album(&self) -> HashMap<String, String> {
        let Some(core) = &self.core else {
            return HashMap::new();
        };
        albums::group(&core.tracks)
            .into_iter()
            .filter_map(|a| Some((a.title, thumbnail_name(&a.art?.hash))))
            .collect()
    }

    /// Checks the album's art: "none", or a thumbnail in the art folder of that colour.
    fn assert_art(&self, album: &Album, colour: &str) {
        let label = format!("{} by {}", album.title, album.artist);
        if colour == "none" {
            assert_eq!(album.art, None, "{label} has no art");
            return;
        }
        let art = album
            .art
            .as_ref()
            .unwrap_or_else(|| panic!("{label} has no art, but the spec says {colour}"));
        let path = self.art_folder().join(thumbnail_name(&art.hash));
        let thumbnail = image::open(&path)
            .unwrap_or_else(|e| panic!("{label}: thumbnail {}: {e}", path.display()))
            .to_rgb8();
        let middle = thumbnail
            .get_pixel(thumbnail.width() / 2, thumbnail.height() / 2)
            .0;
        let want = ART_COLOURS
            .iter()
            .find(|(name, _)| *name == colour)
            .unwrap_or_else(|| panic!("unknown colour {colour:?}"))
            .1;
        let near = middle
            .iter()
            .zip(want)
            .all(|(&got, want)| (i32::from(got) - i32::from(want)).abs() <= COLOUR_TOLERANCE);
        assert!(
            near,
            "{label}: middle pixel {middle:?}, {colour} is {want:?}"
        );
    }
}

fn thumbnail_name(hash: &str) -> String {
    format!("{hash}-160.jpg")
}

/// Each spec album of the case with its art colour.
fn spec_album_art(case: &toml::Table) -> Vec<(String, String, String)> {
    case.get("album")
        .and_then(|a| a.as_array())
        .map(|albums| {
            albums
                .iter()
                .map(|a| {
                    let text = |key: &str| a[key].as_str().expect(key).to_string();
                    (text("title"), text("artist"), text("art"))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[given("XDG_CACHE_HOME is not set")]
fn xdg_cache_not_set(world: &mut Calando) {
    world.xdg_cache_home = None;
}

#[given(expr = "XDG_CACHE_HOME is {string}")]
fn xdg_cache_is(world: &mut Calando, value: String) {
    let value = if value.starts_with('~') {
        world.home.path(&value).into_os_string()
    } else {
        OsString::from(value)
    };
    world.xdg_cache_home = Some(value);
}

#[then(expr = "the art folder is {string}")]
fn art_folder_is(world: &mut Calando, expected: String) {
    assert_eq!(world.art_dir, Some(world.home.path(&expected)));
}

#[then(expr = "each album of case {string} has the art written in messy-library.toml")]
fn case_album_art(world: &mut Calando, id: String) {
    let spec = spec();
    let expected = spec_album_art(spec_case(&spec, &id));
    assert!(!expected.is_empty(), "case {id:?} lists no albums");
    for (title, artist, colour) in expected {
        let album = world.album_named(&title, Some(&artist));
        world.assert_art(&album, &colour);
    }
}

#[then(
    expr = "every album the spec lists has the art it gives, and the art folder holds {int} files, one per different picture the spec uses"
)]
fn library_art(world: &mut Calando, files: usize) {
    let spec = spec();
    let expected: Vec<(String, String, String)> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table())
        .flat_map(spec_album_art)
        .collect();
    assert_eq!(expected.len(), world.current_albums().len());
    for (title, artist, colour) in &expected {
        let album = world.album_named(title, Some(artist));
        world.assert_art(&album, colour);
    }
    assert_eq!(world.art_files().len(), files, "{:?}", world.art_files());
}

#[then(expr = "the album {string} has {word} art")]
fn album_has_art(world: &mut Calando, title: String, colour: String) {
    let album = world.album_named(&title, None);
    world.assert_art(&album, &colour);
}

#[when(expr = "{string} is replaced by a copy of {string} with a modification time {int} s later")]
fn replace_with_copy(world: &mut Calando, target: String, source: String, secs: u64) {
    let target = world.in_music_folder(&target);
    let modified = std::fs::metadata(&target)
        .and_then(|m| m.modified())
        .expect("modification time");
    std::fs::copy(world.in_music_folder(&source), &target).expect("copy file");
    let file = std::fs::File::options()
        .write(true)
        .open(&target)
        .expect("open file");
    file.set_modified(modified + Duration::from_secs(secs))
        .expect("set modification time");
}

#[then("its thumbnail has a different name from before")]
fn thumbnail_renamed(world: &mut Calando) {
    let now = world.thumbnails_by_album();
    let changed: Vec<&String> = now
        .iter()
        .filter(|(title, name)| {
            world
                .thumbnails_before
                .get(*title)
                .is_some_and(|b| b != *name)
        })
        .map(|(title, _)| title)
        .collect();
    assert_eq!(
        changed.len(),
        1,
        "albums whose thumbnail changed: {changed:?}"
    );
}

#[then("the thumbnail it had before is gone from the art folder")]
fn old_thumbnail_gone(world: &mut Calando) {
    let now = world.thumbnails_by_album();
    let files = world.art_files();
    let old: Vec<&String> = world
        .thumbnails_before
        .iter()
        .filter(|(title, name)| now.get(*title).is_some_and(|n| n != *name))
        .map(|(_, name)| name)
        .collect();
    assert_eq!(old.len(), 1, "albums whose thumbnail changed");
    assert!(!files.contains(old[0]), "{} is still there", old[0]);
}

#[when(expr = "the embedded art of {string} is replaced by the picture {string}")]
fn replace_embedded_art(world: &mut Calando, file: String, picture: String) {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::TagExt;
    let path = world.in_music_folder(&file);
    let data = std::fs::read(world.in_music_folder(&picture)).expect("read picture");
    let mut tagged = lofty::read_from_path(&path).expect("read tags");
    let tag = tagged.primary_tag_mut().expect("a primary tag");
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
    tag.push_picture(
        Picture::unchecked(data)
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&path, WriteOptions::default())
        .expect("save tags");
}

#[then(expr = "the art folder holds {int} file(s)")]
#[given(expr = "the art folder holds {int} file(s)")]
fn art_folder_holds(world: &mut Calando, count: usize) {
    let files = world.art_files();
    assert_eq!(files.len(), count, "{files:?}");
}

#[then(expr = "its name is the BLAKE3 hash of {string} followed by {string}")]
fn named_after_hash(world: &mut Calando, file: String, ending: String) {
    let bytes = std::fs::read(world.in_music_folder(&file)).expect("read file");
    assert_eq!(
        world.art_files(),
        vec![format!("{}{ending}", blake3_hex(&bytes))]
    );
}

#[then(expr = "it is a JPEG image {int} by {int} px")]
fn jpeg_of_size(world: &mut Calando, width: u32, height: u32) {
    let files = world.art_files();
    let path = world.art_folder().join(&files[0]);
    let bytes = std::fs::read(&path).expect("read thumbnail");
    assert_eq!(
        image::guess_format(&bytes).expect("an image format"),
        image::ImageFormat::Jpeg
    );
    let decoded = image::load_from_memory(&bytes).expect("decode thumbnail");
    assert_eq!((decoded.width(), decoded.height()), (width, height));
}

#[then(expr = "the albums {string} and {string} use the same thumbnail file")]
fn same_thumbnail(world: &mut Calando, a: String, b: String) {
    let (a, b) = (world.album_named(&a, None), world.album_named(&b, None));
    assert_same_thumbnail(world, &a, &b);
}

#[then(expr = "the albums {string} by {string} and {string} use the same thumbnail file")]
fn same_thumbnail_by(world: &mut Calando, a: String, artist: String, b: String) {
    let (a, b) = (
        world.album_named(&a, Some(&artist)),
        world.album_named(&b, None),
    );
    assert_same_thumbnail(world, &a, &b);
}

fn assert_same_thumbnail(world: &Calando, a: &Album, b: &Album) {
    let (a, b) = (
        a.art.as_ref().expect("first album has art"),
        b.art.as_ref().expect("second album has art"),
    );
    assert_ne!(a.source, b.source, "the art comes from two different files");
    assert_eq!(a.hash, b.hash);
    assert!(world.art_files().contains(&thumbnail_name(&a.hash)));
}

#[then(expr = "no file in the art folder is the thumbnail of {string}")]
fn not_the_thumbnail_of(world: &mut Calando, file: String) {
    let source = world
        .copied_from
        .clone()
        .expect("the music folder is a copy");
    let bytes = std::fs::read(source.join(file)).expect("read the original");
    let name = thumbnail_name(&blake3_hex(&bytes));
    assert!(!world.art_files().contains(&name), "{name} is still there");
}

#[given(expr = "a file {string} holding {string} is in the art folder")]
fn file_in_art_folder(world: &mut Calando, name: String, text: String) {
    let folder = world.art_folder();
    std::fs::create_dir_all(&folder).expect("create art folder");
    std::fs::write(folder.join(name), text).expect("write file");
}

#[then(expr = "{string} in the art folder still holds {string}")]
fn art_file_still_holds(world: &mut Calando, name: String, text: String) {
    let found = std::fs::read_to_string(world.art_folder().join(&name)).expect("read file");
    assert_eq!(found, text);
}

#[then(expr = "{string} is gone from the art folder")]
fn gone_from_art_folder(world: &mut Calando, name: String) {
    assert!(
        !world.art_folder().join(&name).exists(),
        "{name} is still there"
    );
}

#[when("the art folder is deleted")]
fn delete_art_folder(world: &mut Calando) {
    std::fs::remove_dir_all(world.art_folder()).expect("delete the art folder");
}

#[then(expr = "the art folder holds the same {int} file names as after the first scan")]
fn same_art_files(world: &mut Calando, count: usize) {
    assert_eq!(
        world.art_files_before.len(),
        count,
        "{:?}",
        world.art_files_before
    );
    assert_eq!(world.art_files(), world.art_files_before);
}

#[then(expr = "the scan finishes within {int} s")]
fn scan_finishes_within(world: &mut Calando, secs: u64) {
    let core = world.core();
    let finished = core.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::ScanFinished { .. })
    });
    core.seen.push(finished.expect("the scan finished"));
}

fn main() {
    let features = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/features");
    // Scenarios that play sound need PipeWire, which the sandbox blocks: tools/audio-check.py
    // runs them, one at a time so they do not disturb each other's timing.
    let audio = std::env::var_os("CALANDO_AUDIO").is_some();
    let cucumber = Calando::cucumber().fail_on_skipped();
    let cucumber = if audio {
        cucumber.max_concurrent_scenarios(1)
    } else {
        cucumber
    };
    futures::executor::block_on(cucumber.filter_run_and_exit(
        features,
        move |feature, rule, scenario| {
            let tagged = |tags: &[String]| tags.iter().any(|t| t == "audio");
            audio
                || !(tagged(&feature.tags)
                    || rule.is_some_and(|r| tagged(&r.tags))
                    || tagged(&scenario.tags))
        },
    ));
}

// --- Fast rescans ----------------------------------------------------------

/// Every list event of the latest scan, in order: after the scan before it, up to its Scan
/// finished.
fn lists_before_finished(core: &Core) -> Vec<Arc<Vec<Track>>> {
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

fn final_list(core: &Core) -> Arc<Vec<Track>> {
    lists_before_finished(core)
        .pop()
        .expect("a Track list changed event before Scan finished")
}

fn database_ids(path: &Path) -> HashMap<PathBuf, i64> {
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
fn copy_tree(from: &Path, to: &Path) {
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
    fn in_music_folder(&self, file: &str) -> PathBuf {
        self.music_folder
            .clone()
            .expect("music folder set")
            .join(file)
    }

    fn messy_source(&self, sub: &str) -> PathBuf {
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
fn hold_scan(world: &mut Calando, after: usize) {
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
fn scan_is_held(world: &mut Calando) {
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

// --- Watching folders -------------------------------------------------------

fn ids_by_title(path: &Path) -> HashMap<String, i64> {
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
fn wait_until(core: &mut Core, secs: f64, done: impl Fn(&Core) -> bool) {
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

#[when(expr = "{string} is renamed to {string}")]
fn rename_in_music_folder(world: &mut Calando, from: String, to: String) {
    let (from, to) = (world.in_music_folder(&from), world.in_music_folder(&to));
    std::fs::create_dir_all(to.parent().expect("parent")).expect("create folder");
    std::fs::rename(from, to).expect("rename");
}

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

// --- Problems --------------------------------------------------------------

fn group_named(name: &str) -> Group {
    match name {
        "Failed" => Group::Failed,
        "Tags" => Group::Tags,
        "Art" => Group::Art,
        "Duplicates" => Group::Duplicates,
        _ => panic!("no problem group {name:?}"),
    }
}

/// What a step names, as `the file "x"`, `the folder "x"`, `the album "t" by "a"` or
/// `"t" by "a"` (a set of copies).
enum What {
    File(String),
    Folder(String),
    Album(String, String),
    Copies(String, String),
}

fn what(text: &str) -> What {
    let parts: Vec<&str> = text.split('"').collect();
    match parts.as_slice() {
        ["the file ", path, ""] => What::File(path.to_string()),
        ["the folder ", path, ""] => What::Folder(path.to_string()),
        ["the album ", title, " by ", artist, ""] => {
            What::Album(title.to_string(), artist.to_string())
        }
        ["", title, " by ", artist, ""] => What::Copies(title.to_string(), artist.to_string()),
        _ => panic!("cannot tell what {text:?} names"),
    }
}

impl Calando {
    fn music_path(&self, written: &str) -> PathBuf {
        let folder = self.music_folder.clone().expect("music folder set");
        if written == "." {
            folder
        } else {
            folder.join(written)
        }
    }

    fn is_named(&self, problem: &Problem, group: Group, named: &What) -> bool {
        problem.group == group
            && match (&problem.subject, named) {
                (Subject::File(path), What::File(p)) => *path == self.music_path(p),
                (Subject::Folder(path), What::Folder(p)) => *path == self.music_path(p),
                (Subject::Album { title, artist, .. }, What::Album(t, a))
                | (Subject::Copies { title, artist, .. }, What::Copies(t, a)) => {
                    title == t && artist == a
                }
                _ => false,
            }
    }

    fn find_problem(&self, problems: &[Problem], group: &str, named: &str) -> Option<Problem> {
        let (group, named) = (group_named(group), what(named));
        let found: Vec<&Problem> = problems
            .iter()
            .filter(|p| self.is_named(p, group, &named))
            .collect();
        assert!(found.len() <= 1, "more than one problem matches: {found:?}");
        found.first().map(|p| (*p).clone())
    }

    /// A problem as the spec and the tables write it: group, what, reason; copies as their files.
    fn written(&self, problem: &Problem) -> (String, String, String) {
        let group = format!("{:?}", problem.group);
        let what = match &problem.subject {
            Subject::File(path) | Subject::Folder(path) => {
                let relative = self.relative(path);
                if relative.is_empty() {
                    ".".to_string()
                } else {
                    relative
                }
            }
            Subject::Album { title, .. } => title.clone(),
            Subject::Copies {
                title,
                artist,
                files,
            } => {
                let files: Vec<String> = files.iter().map(|f| self.relative(f)).collect();
                format!("{title} by {artist}: {}", files.join(", "))
            }
        };
        (group, what, problem.reason.clone())
    }
}

#[then(regex = r#"^the (\w+) problems are exactly those in messy-library\.toml, none ignored$"#)]
fn problems_as_spec(world: &mut Calando, group: String) {
    let problems = world.core().problems();
    let in_group: Vec<&Problem> = problems
        .iter()
        .filter(|p| p.group == group_named(&group))
        .collect();
    let ignored: Vec<&&Problem> = in_group.iter().filter(|p| p.ignored).collect();
    assert!(ignored.is_empty(), "ignored: {ignored:?}");
    let mut got: Vec<(String, String, String)> =
        in_group.iter().map(|p| world.written(p)).collect();
    got.sort();
    let spec = spec();
    let text = |t: &toml::Table, key: &str| t.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let mut want: Vec<(String, String, String)> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table()?.get("problem")?.as_array())
        .flatten()
        .filter_map(|p| p.as_table())
        .filter(|p| text(p, "group").as_deref() == Some(group.to_lowercase().as_str()))
        .map(|p| {
            if let Some(files) = p.get("files").and_then(|f| f.as_array()) {
                let mut files: Vec<&str> = files.iter().filter_map(|f| f.as_str()).collect();
                files.sort();
                let what = format!(
                    "{} by {}: {}",
                    text(p, "title").expect("title"),
                    text(p, "artist").expect("artist"),
                    files.join(", ")
                );
                (group.clone(), what, format!("{} copies", files.len()))
            } else {
                let what = text(p, "file")
                    .or_else(|| text(p, "folder"))
                    .or_else(|| text(p, "album"))
                    .expect("file, folder or album");
                (group.clone(), what, text(p, "reason").expect("reason"))
            }
        })
        .collect();
    want.sort();
    assert!(!want.is_empty(), "the spec lists no {group} problems");
    assert_eq!(got, want);
}

#[then(regex = r#"^the (\w+) problems include the (file|folder) "(.+)" with "(.+)"$"#)]
fn problems_include(
    world: &mut Calando,
    group: String,
    kind: String,
    path: String,
    reason: String,
) {
    let problems = world.core().problems();
    let named = format!("the {kind} \"{path}\"");
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert_eq!(problem.reason, reason);
}

#[then(
    "the last Problems changed event lists Failed, then Tags, then Art, then Duplicates, each sorted by path"
)]
fn problems_sorted(world: &mut Calando) {
    let problems = world.core().problems();
    let order: Vec<(Group, &Path)> = problems.iter().map(|p| (p.group, p.path())).collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted);
    let mut groups: Vec<Group> = order.iter().map(|(g, _)| *g).collect();
    groups.dedup();
    assert_eq!(
        groups,
        [Group::Failed, Group::Tags, Group::Art, Group::Duplicates]
    );
}

#[given("the music folder's read permission is removed")]
fn music_folder_unreadable(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o300)).expect("chmod");
}

#[then("the problems are:")]
fn problems_are(world: &mut Calando, step: &Step) {
    let problems = world.core().problems();
    let got: Vec<(String, String, String)> = problems.iter().map(|p| world.written(p)).collect();
    let want: Vec<(String, String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "group").to_string(),
                cell(row, "what").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}

#[then("a Problems changed event arrives within 1 s, before any Scan is sent")]
fn problems_at_start(world: &mut Calando) {
    let core = world.core();
    wait_until(core, 1.0, |c| !c.problems_seen.is_empty());
    assert!(!core.problems_seen.is_empty(), "no Problems changed event");
    assert!(!core.scan_sent);
}

#[then("it lists the same problems as before the restart")]
fn same_problems_as_before(world: &mut Calando) {
    let before = world.problems_before.clone().expect("a restart");
    assert!(!before.is_empty());
    assert_eq!(world.core().problems_seen[0], before);
}

#[then("no Problems changed event came after the Scan was sent")]
fn no_problems_event(world: &mut Calando) {
    let core = world.core();
    let came: Vec<&Event> = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::ProblemsChanged(_)))
        .collect();
    assert!(came.is_empty(), "{came:?}");
}

#[given(regex = r#"^I sent (Ignore|Stop ignoring) for the (\w+) problem of (.+)$"#)]
#[when(regex = r#"^I send (Ignore|Stop ignoring) for the (\w+) problem of (.+)$"#)]
fn send_ignore(world: &mut Calando, command: String, group: String, named: String) {
    let problems = world.core().problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    let core = world.core();
    core.problems_mark = core.problems_seen.len();
    core.handle.send(match command.as_str() {
        "Ignore" => Command::Ignore(problem),
        _ => Command::StopIgnoring(problem),
    });
    // Given: the change has been made before the scenario goes on.
    wait_until(core, 2.0, |c| c.problems_seen.len() > c.problems_mark);
}

impl Core {
    /// The first list after the last command, or after the start.
    fn next_problems(&mut self) -> Arc<Vec<Problem>> {
        wait_until(self, 2.0, |c| c.problems_seen.len() > c.problems_mark);
        self.problems_seen
            .get(self.problems_mark)
            .cloned()
            .expect("a Problems changed event within 2 s")
    }
}

#[then(regex = r#"^the next Problems changed event marks the (\w+) problem of (.+) as ignored$"#)]
fn next_marks_ignored(world: &mut Calando, group: String, named: String) {
    let problems = world.core().next_problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert!(problem.ignored, "{problem:?}");
    world.core().checked = Some(problem);
}

#[then("no other problem is marked as ignored")]
fn no_other_ignored(world: &mut Calando) {
    let core = world.core();
    let checked = core.checked.clone().expect("a problem was checked");
    let list = core.problems_seen[core.problems_mark].clone();
    let others: Vec<&Problem> = list
        .iter()
        .filter(|p| p.ignored && **p != checked)
        .collect();
    assert!(others.is_empty(), "{others:?}");
}

#[then("the next Problems changed event marks no problem as ignored")]
fn next_marks_none(world: &mut Calando) {
    let problems = world.core().next_problems();
    assert!(!problems.is_empty());
    let ignored: Vec<&Problem> = problems.iter().filter(|p| p.ignored).collect();
    assert!(ignored.is_empty(), "{ignored:?}");
}

fn retag(path: &Path, change: impl FnOnce(&mut lofty::tag::Tag)) {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::tag::TagExt;
    let mut file = lofty::read_from_path(path).expect("read tags");
    let tag = file.primary_tag_mut().expect("a tag");
    change(tag);
    tag.save_to_path(path, WriteOptions::default())
        .expect("write tags");
}

#[when(expr = "the title of {string} is set to {string}")]
fn set_title(world: &mut Calando, file: String, title: String) {
    use lofty::tag::Accessor;
    retag(&world.in_music_folder(&file), |tag| tag.set_title(title));
}

#[when(expr = "the album of {string} is set to {string}")]
fn set_album(world: &mut Calando, file: String, album: String) {
    use lofty::tag::Accessor;
    let core = world.core();
    core.problems_mark = core.problems_seen.len();
    retag(&world.in_music_folder(&file), |tag| tag.set_album(album));
}

#[when(expr = "the artist of {string} is removed")]
fn remove_artist(world: &mut Calando, file: String) {
    use lofty::tag::Accessor;
    retag(&world.in_music_folder(&file), |tag| tag.remove_artist());
}

#[then(expr = "within {int} s a track in the list is called {string}")]
fn within_track_called(world: &mut Calando, secs: u64, title: String) {
    // Until Scan finished, the problems of the scan that read the file have not come yet.
    let core = world.core();
    let done = |c: &Core| {
        c.tracks.iter().any(|t| t.title == title)
            && c.seen
                .iter()
                .any(|e| matches!(e, Event::ScanFinished { .. }))
    };
    wait_until(core, secs as f64, done);
    assert!(done(core), "no track {title:?} after a finished scan");
}

#[then(regex = r#"^the (\w+) problem of (.+) says "(.+)" and is marked as ignored$"#)]
fn problem_says_ignored(world: &mut Calando, group: String, named: String, reason: String) {
    let problems = world.core().problems();
    let problem = world
        .find_problem(&problems, &group, &named)
        .unwrap_or_else(|| panic!("no {group} problem of {named}: {problems:?}"));
    assert_eq!(
        (problem.reason.as_str(), problem.ignored),
        (reason.as_str(), true)
    );
}

/// Waits until the latest list has the problem `done` accepts, or none when `done` takes `None`.
fn within_problem(
    world: &mut Calando,
    secs: u64,
    group: &str,
    named: &str,
    done: impl Fn(Option<&Problem>) -> bool,
) -> Option<Problem> {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        let problems = world.core().problems();
        let found = world.find_problem(&problems, group, named);
        if done(found.as_ref()) {
            return found;
        }
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            panic!("within {secs} s: {group} problem of {named} is {found:?}");
        };
        let core = world.core();
        let seen = core.problems_seen.len();
        wait_until(core, left.as_secs_f64(), |c| c.problems_seen.len() > seen);
    }
}

#[then(regex = r#"^within (\d+) s the (\w+) problem of (.+) says "(.+)"$"#)]
fn within_problem_says(
    world: &mut Calando,
    secs: u64,
    group: String,
    named: String,
    reason: String,
) {
    let found = within_problem(world, secs, &group, &named, |p| {
        p.is_some_and(|p| p.reason == reason)
    });
    world.core().checked = found;
}

#[then(regex = r#"^within (\d+) s the (\w+) problem of (.+) lists (\d+) copies$"#)]
fn within_copies(world: &mut Calando, secs: u64, group: String, named: String, copies: usize) {
    let found = within_problem(world, secs, &group, &named, |p| {
        p.is_some_and(
            |p| matches!(&p.subject, Subject::Copies { files, .. } if files.len() == copies),
        )
    });
    world.core().checked = found;
}

#[then("it is not marked as ignored")]
fn checked_not_ignored(world: &mut Calando) {
    let checked = world.core().checked.clone().expect("a problem was checked");
    assert!(!checked.ignored, "{checked:?}");
}

#[when(expr = "the file {string} from the messy library is copied in as {string}")]
fn copy_messy_file_in_as(world: &mut Calando, file: String, name: String) {
    std::fs::copy(world.messy_source(&file), world.in_music_folder(&name)).expect("copy file");
}

#[then(regex = r#"^within (\d+) s there is no (\w+) problem of (.+)$"#)]
fn within_no_problem(world: &mut Calando, secs: u64, group: String, named: String) {
    within_problem(world, secs, &group, &named, |p| p.is_none());
}

#[then("the other Tags problems are unchanged")]
fn other_tags_unchanged(world: &mut Calando) {
    let core = world.core();
    let before = core.problems_seen[..core.problems_mark]
        .last()
        .cloned()
        .expect("a list before the change");
    let after = core.problems();
    let tags = |list: &[Problem]| -> Vec<Problem> {
        list.iter()
            .filter(|p| p.group == Group::Tags)
            .cloned()
            .collect()
    };
    let (before, after) = (tags(&before), tags(&after));
    assert_eq!(
        before.len(),
        after.len() + 1,
        "before {before:?}, after {after:?}"
    );
    assert!(after.iter().all(|p| before.contains(p)), "after {after:?}");
}

#[when(expr = "a cover image {string} is added to the music folder")]
fn add_cover(world: &mut Calando, name: String) {
    std::fs::copy(
        world.messy_source("Art/Cover Wins/cover.jpg"),
        world.in_music_folder(&name),
    )
    .expect("copy cover");
}
