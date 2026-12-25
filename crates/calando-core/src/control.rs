use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::player::{Player, PlayerEvent};
use crate::scan::{self, Library, Progress, Track};

/// Scan progress is sent at most this often, plus once at the start and once at the end.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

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
/// the receiver. Dropping the handle stops the core.
pub fn start(config: Config) -> (CoreHandle, Receiver<Event>) {
    let (input, inputs) = mpsc::channel();
    let (events, received) = mpsc::channel();
    let core = {
        let input = input.clone();
        std::thread::spawn(move || Core::new(config, input, events).run(inputs))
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
    Scanned(Library),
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
    input: Sender<Input>,
    events: Sender<Event>,
    player: Player,
    tracks: Arc<Vec<Track>>,
    scanning: bool,
    current: Option<usize>,
    /// The player's number for the current play; events from older plays are dropped.
    play: u64,
    state: State,
}

impl Core {
    fn new(config: Config, input: Sender<Input>, events: Sender<Event>) -> Self {
        let player = {
            let input = input.clone();
            Player::new(move |play, event| {
                let _ = input.send(Input::Player(play, event));
            })
        };
        Self {
            music_folders: config.music_folders,
            input,
            events,
            player,
            tracks: Arc::new(Vec::new()),
            scanning: false,
            current: None,
            play: 0,
            state: State::Stopped,
        }
    }

    fn run(mut self, inputs: Receiver<Input>) {
        for input in inputs {
            match input {
                Input::Command(command) => self.command(command),
                Input::Player(play, event) if play == self.play => self.player_event(event),
                Input::Player(..) => {}
                Input::Scanned(library) => self.scanned(library),
                Input::Quit => return,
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
        let (folders, input, events) = (
            self.music_folders.clone(),
            self.input.clone(),
            self.events.clone(),
        );
        std::thread::spawn(move || {
            let mut last_sent: Option<Instant> = None;
            let library = scan::scan(&folders, |progress| {
                let due = last_sent.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
                if due || progress.done == progress.total {
                    last_sent = Some(Instant::now());
                    let _ = events.send(Event::ScanProgress(progress));
                }
            });
            let _ = input.send(Input::Scanned(library));
        });
    }

    fn scanned(&mut self, library: Library) {
        self.scanning = false;
        let failed = library.failed.len();
        self.tracks = Arc::new(library.tracks);
        self.send(Event::TrackListChanged(self.tracks.clone()));
        self.send(Event::ScanFinished {
            tracks: self.tracks.len(),
            failed,
        });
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
