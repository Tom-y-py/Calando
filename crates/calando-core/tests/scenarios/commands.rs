use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use calando_core::Track;
use calando_core::config::{Config, Env};
use calando_core::control::{self as core, Command, CoreHandle, Event, Node, QueueView, ScanHold};
use calando_core::library::Database;
use calando_core::problems::Problem;
use calando_core::watch::Watching;
use cucumber::{given, then, when};

use crate::library::Restart;
use crate::playback::seconds;
use crate::rescan::{database_ids, final_list};
use crate::scan::messy_library;
use crate::watch::ids_by_title;
use crate::world::*;

pub(crate) struct Core {
    pub(crate) folders: Vec<PathBuf>,
    pub(crate) database: Database,
    pub(crate) hold: Option<ScanHold>,
    pub(crate) watching: Watching,
    /// Whether Scan was sent to this core since it started.
    pub(crate) scan_sent: bool,
    pub(crate) handle: CoreHandle,
    pub(crate) events: Receiver<Event>,
    /// Events already taken off the channel by a step that looked through them.
    pub(crate) seen: Vec<Event>,
    pub(crate) tracks: std::sync::Arc<Vec<Track>>,
    asked_to_play: Option<String>,
    /// Every Problems changed list, in the order they came.
    pub(crate) problems_seen: Vec<Arc<Vec<Problem>>>,
    /// How many lists had come when the last command was sent; "the next" list is the one after.
    pub(crate) problems_mark: usize,
    /// The problem the last step checked, for "it is not marked as ignored".
    pub(crate) checked: Option<Problem>,
    /// Every Queue changed view, in the order they came.
    pub(crate) queues_seen: Vec<Arc<QueueView>>,
    /// How many views had come when the last queue command was sent.
    pub(crate) queue_mark: usize,
    /// Every Volume changed event, as (percent, muted), and where the last command's begin.
    pub(crate) volumes_seen: Vec<(u8, bool)>,
    pub(crate) volume_mark: usize,
    pub(crate) playlists: Arc<Vec<Node>>,
    /// The last History changed, newest first.
    pub(crate) history: Arc<Vec<usize>>,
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
    pub(crate) fn start(
        folders: Vec<PathBuf>,
        database: Database,
        hold: Option<ScanHold>,
        watching: Watching,
    ) -> Self {
        let config = Config {
            music_folders: folders.clone(),
            ..Config::default()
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
            queues_seen: Vec::new(),
            queue_mark: 0,
            volumes_seen: Vec::new(),
            volume_mark: 0,
            playlists: Arc::default(),
            history: Arc::default(),
        }
    }

    pub(crate) fn note(&mut self, event: &Event) {
        match event {
            Event::TrackListChanged(tracks) => self.tracks = tracks.clone(),
            Event::ProblemsChanged(problems) => self.problems_seen.push(problems.clone()),
            Event::HistoryChanged(history) => self.history = history.clone(),
            Event::PlaylistsChanged(nodes) => self.playlists = nodes.clone(),
            Event::QueueChanged(queue) => self.queues_seen.push(queue.clone()),
            Event::VolumeChanged { volume, muted } => self.volumes_seen.push((*volume, *muted)),
            _ => {}
        }
    }

    pub(crate) fn problems(&self) -> Arc<Vec<Problem>> {
        self.problems_seen.last().cloned().unwrap_or_default()
    }

    /// Waits for the first event `wanted` accepts, keeping the ones before it in `seen`.
    pub(crate) fn wait_for(
        &mut self,
        timeout: Duration,
        wanted: impl Fn(&Event) -> bool,
    ) -> Option<Event> {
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
    pub(crate) fn scan(&mut self) {
        self.scan_sent = true;
        self.handle.send(Command::Scan);
        let finished = self.wait_for(Duration::from_secs(30), |e| {
            matches!(e, Event::ScanFinished { .. })
        });
        let finished = finished.expect("the scan finished within 30 s");
        self.seen.push(finished);
        // Thumbnails are made after Scan finished; a scan is over once they are.
        let made = self.wait_for(Duration::from_secs(30), |e| {
            matches!(e, Event::ThumbnailsReady(_))
        });
        self.seen
            .push(made.expect("the thumbnails were made within 30 s"));
    }

    pub(crate) fn number(&self, title: &str) -> usize {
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
    pub(crate) fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("the core was started")
    }

    /// The test user's default database: ~/.local/share/calando/library.db.
    pub(crate) fn database(&self) -> Database {
        let env = Env {
            home: self.home.0.clone(),
            xdg_config_home: None,
            xdg_data_home: None,
            xdg_cache_home: None,
        };
        Database::new(env.library_database())
    }

    pub(crate) fn start_core(&mut self, folder: PathBuf) {
        let database = self.database();
        self.core = Some(Core::start(vec![folder], database, None, self.watching));
    }

    /// Stops the core and starts a new one on the same folders, with `change` applied first.
    pub(crate) fn restart_core_with(&mut self, change: impl FnOnce(&mut Restart)) {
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

pub(crate) fn progress_events(core: &Core) -> Vec<calando_core::Progress> {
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

#[then("it stays paused when I send Next and then Pause, 0 to 200 ms later")]
fn pause_while_starting(world: &mut Calando) {
    let core = world.core();
    let mut undone = Vec::new();
    for delay in (0..=200).step_by(5) {
        core.handle.send(Command::Next);
        std::thread::sleep(Duration::from_millis(delay));
        core.handle.send(Command::Pause);
        let paused = core.wait_for(Duration::from_secs(1), |e| *e == Event::Paused);
        assert_eq!(paused, Some(Event::Paused), "after {delay} ms");
        let late = core.wait_for(Duration::from_millis(300), |e| *e == Event::Playing);
        if late.is_some() {
            undone.push(delay);
        } else {
            core.handle.send(Command::Resume);
            let playing = core.wait_for(Duration::from_secs(1), |e| *e == Event::Playing);
            assert_eq!(playing, Some(Event::Playing), "after {delay} ms");
        }
        let sound = core.wait_for(Duration::from_secs(2), |e| matches!(e, Event::Position(_)));
        assert!(
            sound.is_some() || undone.contains(&delay),
            "after {delay} ms"
        );
    }
    assert!(undone.is_empty(), "undone when sent after ms: {undone:?}");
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
