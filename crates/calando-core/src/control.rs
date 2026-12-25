use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::library::Database;
use crate::player::{Player, PlayerEvent};
use crate::scan::{self, Library, Progress, Track};

/// Scan progress is sent at most this often, plus once at the start and once at the end.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// While a scan reads tags, the list so far is sent at most this often.
const PARTIAL_EVERY: Duration = Duration::from_secs(1);

/// What a front-end can ask of the core. Tracks are named by their number in the latest
/// track list, counted from 0.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Scan,
    Play(usize),
    Pause,
    Resume,
    Next,
    Seek(Duration),
}

/// What the core tells a front-end.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ScanProgress(Progress),
    ScanFinished {
        tracks: usize,
        failed: usize,
    },
    TrackListChanged(Arc<Vec<Track>>),
    /// The number of the track now playing, in the latest track list.
    TrackChanged(usize),
    Playing,
    Paused,
    Stopped,
    Position(Duration),
    Error(String),
}

/// Starts the core on its own thread. Commands go in through the handle; events come out of
/// the receiver. Dropping the handle stops the core. The track list stored in `database` is
/// sent at once, before any scan.
pub fn start(config: Config, database: PathBuf) -> (CoreHandle, Receiver<Event>) {
    start_with(config, Database::new(database), None)
}

/// As `start`, with a database whose schema can be changed, for testing upgrades, and a
/// point where scans wait, for testing what happens during a scan.
#[cfg(feature = "test-internals")]
pub fn start_with_database(
    config: Config,
    database: Database,
    hold: Option<ScanHold>,
) -> (CoreHandle, Receiver<Event>) {
    start_with(config, database, hold)
}

/// Makes a scan wait once `after` files are done, until `released` is set or the core quits.
#[cfg(feature = "test-internals")]
#[derive(Debug, Clone)]
pub struct ScanHold {
    pub after: usize,
    pub held: Arc<AtomicBool>,
    pub released: Arc<AtomicBool>,
}

#[cfg(not(feature = "test-internals"))]
#[derive(Debug, Clone)]
enum ScanHold {}

fn start_with(
    config: Config,
    database: Database,
    hold: Option<ScanHold>,
) -> (CoreHandle, Receiver<Event>) {
    let (input, inputs) = mpsc::channel();
    let (events, received) = mpsc::channel();
    let core = {
        let input = input.clone();
        std::thread::spawn(move || Core::new(config, database, hold, input, events).run(inputs))
    };
    (
        CoreHandle {
            input,
            core: Some(core),
        },
        received,
    )
}

pub struct CoreHandle {
    input: Sender<Input>,
    core: Option<JoinHandle<()>>,
}

impl CoreHandle {
    pub fn send(&self, command: Command) {
        let _ = self.input.send(Input::Command(command));
    }
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Quit);
        if let Some(core) = self.core.take() {
            let _ = core.join();
        }
    }
}

/// Everything the core thread reacts to, in the order it arrived.
enum Input {
    Command(Command),
    Player(u64, PlayerEvent),
    /// The list so far, while a scan runs.
    Partial(Vec<Track>),
    /// A finished scan; whether its list must be sent (it differs from the list before the
    /// scan, or a partial list was sent); and whether the database now holds it.
    Scanned(Library, bool, bool),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Stopped,
    Playing,
    Paused,
}

struct Core {
    music_folders: Vec<PathBuf>,
    database: Database,
    input: Sender<Input>,
    events: Sender<Event>,
    player: Player,
    tracks: Arc<Vec<Track>>,
    /// Whether the database holds `tracks`; when it does not, the next scan saves even if
    /// nothing changed on disk.
    stored: bool,
    hold: Option<ScanHold>,
    /// The running scan, with the flag that stops it.
    scan: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    scanning: bool,
    current: Option<usize>,
    /// The player's number for the current play; events from older plays are dropped.
    play: u64,
    state: State,
}

impl Core {
    fn new(
        config: Config,
        database: Database,
        hold: Option<ScanHold>,
        input: Sender<Input>,
        events: Sender<Event>,
    ) -> Self {
        let player = {
            let input = input.clone();
            Player::new(move |play, event| {
                let _ = input.send(Input::Player(play, event));
            })
        };
        Self {
            music_folders: config.music_folders,
            database,
            input,
            events,
            player,
            tracks: Arc::new(Vec::new()),
            stored: true,
            hold,
            scan: None,
            scanning: false,
            current: None,
            play: 0,
            state: State::Stopped,
        }
    }

    fn run(mut self, inputs: Receiver<Input>) {
        self.load();
        for input in inputs {
            match input {
                Input::Command(command) => self.command(command),
                Input::Player(play, event) if play == self.play => self.player_event(event),
                Input::Player(..) => {}
                Input::Partial(tracks) => self.set_tracks(tracks),
                Input::Scanned(library, send_list, stored) => {
                    self.stored = stored;
                    self.scanned(library, send_list);
                }
                Input::Quit => {
                    if let Some((stop, scan)) = self.scan.take() {
                        stop.store(true, Ordering::Relaxed);
                        let _ = scan.join();
                    }
                    return;
                }
            }
        }
    }

    fn load(&mut self) {
        match self.database.load() {
            Ok(tracks) if tracks.is_empty() => {}
            Ok(tracks) => {
                self.tracks = Arc::new(tracks);
                self.send(Event::TrackListChanged(self.tracks.clone()));
            }
            Err(message) => {
                self.stored = false;
                self.send(Event::Error(message));
            }
        }
    }

    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Scan => self.scan(),
            Command::Play(number) => self.play(number),
            Command::Pause => {
                if self.state == State::Playing {
                    self.player.pause();
                    self.set_state(State::Paused);
                }
            }
            Command::Resume => {
                if self.state == State::Paused {
                    self.player.resume();
                    self.set_state(State::Playing);
                }
            }
            Command::Next => {
                if let Some(next) = self.next() {
                    self.play(next);
                }
            }
            Command::Seek(position) => {
                if self.current.is_some() {
                    self.player.seek(position);
                }
            }
        }
    }

    fn scan(&mut self) {
        if self.scanning {
            self.send(Event::Error("A scan is already running".to_string()));
            return;
        }
        self.scanning = true;
        let stop = Arc::new(AtomicBool::new(false));
        let stored = self.stored;
        let (folders, known, database, input, events, hold) = (
            self.music_folders.clone(),
            self.tracks.clone(),
            self.database.clone(),
            self.input.clone(),
            self.events.clone(),
            self.hold.clone(),
        );
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut last_sent: Option<Instant> = None;
            let mut sent_partial = false;
            let progress = |progress: Progress| {
                let due = last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
                if due || progress.done == progress.total {
                    last_sent = Some(Instant::now());
                    let _ = events.send(Event::ScanProgress(progress));
                }
                wait_at_hold(hold.as_ref(), progress.done, &stopped);
                !stopped.load(Ordering::Relaxed)
            };
            let partial = |tracks| {
                sent_partial = true;
                let _ = input.send(Input::Partial(tracks));
            };
            let Some(library) = scan::rescan(&folders, &known, PARTIAL_EVERY, progress, partial)
            else {
                return;
            };
            let changed = library.tracks != *known;
            // A folder that is missing or unmounted would otherwise wipe its tracks from the
            // stored library; the list in memory still shows what the scan found.
            let unreachable: Vec<String> = folders
                .iter()
                .filter(|folder| std::fs::read_dir(folder).is_err())
                .map(|folder| folder.display().to_string())
                .collect();
            let saved = if !unreachable.is_empty() {
                Err(format!(
                    "Could not open the music folder {}; the stored library was kept as it was",
                    unreachable.join(", ")
                ))
            } else if changed || !stored {
                database.save(&library.tracks)
            } else {
                Ok(())
            };
            let stored = saved.is_ok();
            if let Err(message) = saved {
                let _ = events.send(Event::Error(message));
            }
            let _ = input.send(Input::Scanned(library, changed || sent_partial, stored));
        });
        self.scan = Some((stop, thread));
    }

    fn scanned(&mut self, library: Library, send_list: bool) {
        self.scanning = false;
        if let Some((_, scan)) = self.scan.take() {
            let _ = scan.join();
        }
        let failed = library.failed.len();
        if send_list {
            self.set_tracks(library.tracks);
        }
        self.send(Event::ScanFinished {
            tracks: self.tracks.len(),
            failed,
        });
    }

    fn set_tracks(&mut self, tracks: Vec<Track>) {
        let playing = self.current.map(|n| self.tracks[n].path.clone());
        self.tracks = Arc::new(tracks);
        self.send(Event::TrackListChanged(self.tracks.clone()));
        // The playing track may have a new number in the new list, or be gone from it.
        self.current = playing.and_then(|path| self.tracks.iter().position(|t| t.path == path));
        if let Some(number) = self.current {
            self.send(Event::TrackChanged(number));
        }
    }

    fn play(&mut self, number: usize) {
        let Some(track) = self.tracks.get(number) else {
            self.send(Event::Error(format!("There is no track {number}")));
            return;
        };
        let path = track.path.clone();
        self.current = Some(number);
        self.send(Event::TrackChanged(number));
        self.play = self.player.play(&path);
    }

    fn next(&self) -> Option<usize> {
        self.current
            .map(|n| n + 1)
            .filter(|&n| n < self.tracks.len())
    }

    fn set_state(&mut self, state: State) {
        if self.state != state {
            self.state = state;
            self.send(match state {
                State::Stopped => Event::Stopped,
                State::Playing => Event::Playing,
                State::Paused => Event::Paused,
            });
        }
    }

    fn player_event(&mut self, event: PlayerEvent) {
        match event {
            // A new play always starts unpaused, even if the previous track was paused.
            PlayerEvent::Started => self.set_state(State::Playing),
            PlayerEvent::Position(position) => self.send(Event::Position(position)),
            PlayerEvent::Finished => match self.next() {
                Some(next) => self.play(next),
                None => {
                    self.player.stop();
                    self.current = None;
                    self.set_state(State::Stopped);
                }
            },
            PlayerEvent::Error(message) => {
                self.send(Event::Error(message));
                // A file that could not be opened leaves nothing playing.
                if self.player.position().is_none() {
                    self.current = None;
                    self.set_state(State::Stopped);
                }
            }
        }
    }
}

#[cfg(feature = "test-internals")]
fn wait_at_hold(hold: Option<&ScanHold>, done: usize, stopped: &AtomicBool) {
    if let Some(hold) = hold.filter(|h| h.after == done) {
        hold.held.store(true, Ordering::Relaxed);
        while !hold.released.load(Ordering::Relaxed) && !stopped.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(not(feature = "test-internals"))]
fn wait_at_hold(_: Option<&ScanHold>, _: usize, _: &AtomicBool) {}
