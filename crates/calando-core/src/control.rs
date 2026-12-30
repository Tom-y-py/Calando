use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rusqlite::Transaction;

use crate::albums;
use crate::art;
use crate::config::Config;
use crate::gain;
use crate::history::{self, Listening, Origin, Play, Played};
use crate::library::{Database, Stored, now_ms};
use crate::m3u;
use crate::player::{FileProblem, Player, PlayerEvent};
use crate::playlists::{self, Chosen, Refused, Removed};
use crate::problems::{self, Found, Key, Problem};
use crate::queue::{Previous, Queue};
use crate::scan::{self, Library, Progress, Track};
use crate::search;
use crate::watch::{self, Watch, Watching};

// What the window builds its pages from, for front-ends, which reach only this module.
pub use crate::albums::{
    Album, Sort, TrackSort, artist_text, group as albums, key as album_key, length_text, sorted,
    sorted_tracks, totals,
};
pub use crate::art::{read_big as read_big_art, read_photo};
pub use crate::artists::{
    Artist, ArtistPage, ArtistSort, ListedArtist, artist, artist_photo, artist_play_list,
    artist_size, artist_totals, artists, artists_of_album, artists_of_track, top_tracks,
};
pub use crate::details::{Details, album_format, read as details};
pub use crate::history::{RecentPlays, Span, Started};
pub use crate::home::{HomePage, QuickTile, most_played_albums, quick_tiles, recent_albums};
pub use crate::playlists::{Entry, Kind, Node};
pub use crate::search::{
    AlbumHit, ArtistHit, Index as SearchIndex, PlaylistHit, Results as SearchResults, Top, TrackHit,
};

/// `docs/design.md` section 5: the last 10 searches are kept.
const RECENT_SEARCHES: usize = 10;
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
    /// Plays `tracks` (track list numbers) from the one at `start`, the rest becoming "Next
    /// from" under `name`: an album's title, "Tracks", "Search results". Without a `start` the
    /// whole list plays: from its first track, or from any with shuffle on.
    PlayList {
        name: String,
        tracks: Vec<usize>,
        start: Option<usize>,
    },
    /// Plays an album. After its last track the whole library follows, shuffled,
    /// unless repeat is on.
    PlayAlbum {
        name: String,
        tracks: Vec<usize>,
        start: Start,
    },
    /// The same for a playlist, or for what a folder holds, by id.
    PlayPlaylist {
        id: i64,
        name: String,
        tracks: Vec<usize>,
        start: Start,
    },
    /// The same for an artist's tracks, so that the queue does not take a self-titled album for
    /// its artist.
    PlayArtist {
        name: String,
        tracks: Vec<usize>,
        start: Start,
    },
    Pause,
    /// Goes on with a paused track; with nothing playing, starts the tracks waiting in the queue.
    Resume,
    Next,
    /// Goes back a track, or starts the track again once it has played 3 s.
    Previous,
    Seek(Duration),
    /// Adds tracks to the start of "Next in queue", in this order.
    AddToQueue(Vec<usize>),
    /// Removes track `index` of a part, counted from 0.
    RemoveFromQueue(QueuePart, usize),
    /// Moves track `from` of a part to place `to`, both counted from 0.
    MoveInQueue {
        part: QueuePart,
        from: usize,
        to: usize,
    },
    /// Moves track `from` of "Next from" to place `to` of "Next in queue" (its length is the
    /// end), both counted from 0: it becomes hand-added.
    MoveToQueue {
        from: usize,
        to: usize,
    },
    /// Empties "Next in queue"; "Next from" stays.
    ClearQueue,
    /// Plays track `index` of a part, skipping the ones before it in that part.
    JumpTo(QueuePart, usize),
    /// Plays this track at once; the queue then carries on where it was.
    PlayNow(usize),
    /// Asks how often each track was played.
    CountPlays(Span),
    /// Asks for the plays Home shows.
    FindRecentPlays,
    SetRepeat(Repeat),
    SetShuffle(bool),
    /// Percent, 0 to 100; more counts as 100.
    SetVolume(u8),
    /// Silences the sound and keeps the volume, or brings it back.
    SetMute(bool),
    /// The choices that hold for all artist pages.
    SetArtistPage(ArtistPage),
    /// The time spans of Home.
    SetHomePage(HomePage),
    /// Hides this problem for good: it is still listed, marked as ignored.
    Ignore(Problem),
    StopIgnoring(Problem),
    /// Puts a search at the top of the recent searches, as in `docs/design.md` section 5.
    RememberSearch(String),
    ForgetSearch(String),
    ClearSearches,
    /// Makes a playlist at the end of a folder, or of the top level. Playlists, folders and
    /// their entries are named by id. Tracks are named by path, not by number: a playlist keeps
    /// what it is given, and a number could mean another track by the time it arrives.
    CreatePlaylist {
        name: String,
        folder: Option<i64>,
        tracks: Vec<PathBuf>,
    },
    CreateFolder {
        name: String,
        folder: Option<i64>,
    },
    /// Renames a playlist or folder.
    RenameNode(i64, String),
    /// Deletes a playlist, or a folder: what it holds moves up one level.
    DeleteNode(i64),
    /// Moves a playlist or folder to place `place`, counted from 0 without it, of a folder or
    /// of the top level; a place past the end is the end.
    MoveNode {
        node: i64,
        folder: Option<i64>,
        place: usize,
    },
    /// Adds tracks to the end of a playlist, also ones it holds already.
    AddToPlaylist(i64, Vec<PathBuf>),
    RemoveFromPlaylist {
        playlist: i64,
        entries: Vec<i64>,
    },
    /// Puts the entries last removed back in their places.
    UndoRemove,
    /// Moves an entry to place `to`, counted from 0; a place past the end is the end.
    MoveInPlaylist {
        playlist: i64,
        entry: i64,
        to: usize,
    },
    /// Makes a playlist of each .m3u file, at the end of a folder or of the top level.
    ImportPlaylists {
        files: Vec<PathBuf>,
        folder: Option<i64>,
    },
    /// Writes a playlist to an .m3u file, over one that is there.
    ExportPlaylist {
        playlist: i64,
        file: PathBuf,
    },
    /// Acts as if no audio output were left (`false`) or one had come back.
    #[cfg(feature = "test-internals")]
    PretendOutput(bool),
    /// Acts as if this much more of the playing track had been heard.
    #[cfg(feature = "test-internals")]
    PretendHeard(Duration),
    /// Acts as if it were this time, in milliseconds since 1970.
    #[cfg(feature = "test-internals")]
    PretendTime(i64),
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
    /// After every scan, once its thumbnails are made: the art hashes whose thumbnail is new,
    /// so the window loads those again. Empty when no art changed.
    ThumbnailsReady(Vec<String>),
    /// The whole problem list, sorted by group and then by path.
    ProblemsChanged(Arc<Vec<Problem>>),
    /// The number of the track now playing, in the latest track list.
    TrackChanged(usize),
    QueueChanged(Arc<QueueView>),
    /// The last 50 plays, newest first, of tracks the list holds; a track joins once it is over.
    /// Sent at the start when there are any, and after every change.
    HistoryChanged(Arc<Vec<usize>>),
    /// Each track played in the span and how often, most played first.
    PlaysCounted(Span, Arc<Vec<(usize, usize)>>),
    RecentPlaysFound(Arc<RecentPlays>),
    /// Sent at the start and after every change.
    VolumeChanged {
        volume: u8,
        muted: bool,
    },
    /// Sent at the start when something other than the defaults was ever chosen, and after every
    /// change.
    ArtistPageChanged(ArtistPage),
    /// The same for Home.
    HomePageChanged(HomePage),
    Playing,
    Paused,
    Stopped,
    Position(Duration),
    /// Newest first; sent at the start when there are any, and after every change.
    RecentSearches(Arc<Vec<String>>),
    /// The whole tree, each folder followed by what it holds; sent at the start when there is
    /// one, and after every change.
    PlaylistsChanged(Arc<Vec<Node>>),
    /// The id of the playlist or folder just made; its Playlists changed came before.
    PlaylistMade(i64),
    /// The .m3u files that became playlists, whose Playlists changed came before, and what went
    /// wrong with the others. When none did, each gives an Error instead.
    PlaylistsImported {
        made: Vec<Imported>,
        failed: Vec<String>,
    },
    PlaylistExported {
        name: String,
        tracks: usize,
    },
    Error(String),
}

/// The two parts of the queue, as in `docs/design.md` section 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueuePart {
    /// Tracks added by hand; they play first.
    NextInQueue,
    /// The rest of the list that was started.
    NextFrom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::All => "all",
            Repeat::One => "one",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Repeat::Off, Repeat::All, Repeat::One]
            .into_iter()
            .find(|r| r.name() == name)
    }
}

/// The whole queue as a front-end shows it. Tracks are numbers in the latest track list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueueView {
    pub playing: Option<usize>,
    pub next_in_queue: Vec<usize>,
    /// The place in the queue of each track of `next_in_queue`, for the commands that name a
    /// place. They differ while the track list lacks some queued tracks (during a scan): those
    /// stay in the queue but are not shown.
    pub next_in_queue_places: Vec<usize>,
    pub next_from_name: String,
    /// The name is an artist's.
    pub next_from_artist: bool,
    pub next_from: Vec<usize>,
    /// The same for `next_from`.
    pub next_from_places: Vec<usize>,
    /// The track Next goes to, if the track list holds it: Repeat All wraps to the list's
    /// first track, which `next_from` does not show.
    pub next_up: Option<usize>,
    pub repeat: Repeat,
    pub shuffle: bool,
}

/// Where the thumbnail of the art with this hash is, in the art cache given to `start`; the
/// file exists once a Thumbnails ready event has named the hash, or an earlier scan made it.
pub fn thumbnail_file(art_cache: &Path, hash: &str) -> PathBuf {
    art_cache.join(art::thumbnail_name(hash, art::THUMBNAIL_SIZE))
}

/// The thumbnail's pixels (RGBA) with its width and height, if its file is there.
pub fn read_thumbnail(art_cache: &Path, hash: &str) -> Option<(u32, u32, Vec<u8>)> {
    art::read_thumbnail(&thumbnail_file(art_cache, hash))
}

/// The name of "Next from" when a track is played from the whole track list.
pub const ALL_TRACKS: &str = "Tracks";
/// The name "Next from" gets for the library that follows an album.
pub const ALBUM_END: &str = "All tracks";

/// What came of an .m3u file.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub id: i64,
    pub name: String,
    /// Entries that are library tracks.
    pub found: usize,
    /// Entries kept as missing files.
    pub missing: usize,
    /// Web addresses, which were skipped.
    pub addresses: usize,
}

/// How an album or playlist starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Start {
    /// From its first track, in order, with nothing else queued: "Next in queue" is emptied.
    Whole,
    /// From any track, with shuffle turned on.
    Shuffled,
    /// From this track of it (from 0) on, in order.
    At(usize),
}

/// Starts the core on its own thread. Commands go in through the handle; events come out of
/// the receiver. Dropping the handle stops the core. The track list stored in `database` is
/// sent at once, before any scan. Album art thumbnails go in `art_cache`.
pub fn start(
    config: Config,
    database: PathBuf,
    art_cache: PathBuf,
) -> (CoreHandle, Receiver<Event>) {
    start_with(
        config,
        Database::new(database),
        art_cache,
        None,
        Watching::On,
    )
}

/// As `start`, with a database whose schema can be changed, for testing upgrades, a point
/// where scans wait, for testing what happens during a scan, and watching of the music
/// folders on or off.
#[cfg(feature = "test-internals")]
pub fn start_with_database(
    config: Config,
    database: Database,
    art_cache: PathBuf,
    hold: Option<ScanHold>,
    watching: Watching,
) -> (CoreHandle, Receiver<Event>) {
    start_with(config, database, art_cache, hold, watching)
}

/// Makes a scan wait once `after` files are done, or before it makes thumbnails when
/// `before_thumbnails` is set, until `released` is set or the core quits.
#[cfg(feature = "test-internals")]
#[derive(Debug, Clone)]
pub struct ScanHold {
    pub after: usize,
    pub before_thumbnails: bool,
    pub held: Arc<AtomicBool>,
    pub released: Arc<AtomicBool>,
    /// Makes the next scan to reach the hold panic there instead, as a broken tag library might.
    pub panic: Arc<AtomicBool>,
}

#[cfg(not(feature = "test-internals"))]
#[derive(Debug, Clone)]
enum ScanHold {}

fn start_with(
    config: Config,
    database: Database,
    art_cache: PathBuf,
    hold: Option<ScanHold>,
    watching: Watching,
) -> (CoreHandle, Receiver<Event>) {
    let (input, inputs) = mpsc::channel();
    let (events, received) = mpsc::channel();
    let core = {
        let input = input.clone();
        std::thread::spawn(move || {
            Core::new(config, database, art_cache, hold, input, events).run(inputs, watching)
        })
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
    /// Something changed in the music folders.
    Changed,
    /// The scan thread panicked, with this reason.
    ScanFailed(String),
    /// A finished scan, with its problems; whether its list must be sent (it differs from the
    /// list before the scan, or a partial list was sent); and whether the database now holds it.
    Scanned(Library, Vec<Problem>, bool, bool),
    /// The scan thread made these thumbnails, named by art hash, and has finished.
    ThumbnailsMade(Vec<String>),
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
    art_cache: PathBuf,
    input: Sender<Input>,
    events: Sender<Event>,
    player: Player,
    tracks: Arc<Vec<Track>>,
    found: Found,
    ignored: HashSet<Key>,
    /// The problems found in the track list and the last scan.
    library_problems: Vec<Problem>,
    /// All problems, as last sent.
    problems: Arc<Vec<Problem>>,
    /// Whether the database holds `tracks`; when it does not, the next scan saves even if
    /// nothing changed on disk.
    stored: bool,
    /// The tracks whose files the next scan reads even if they have not changed.
    read_again: HashSet<PathBuf>,
    artist_page: ArtistPage,
    /// The choices of the artist pages changed since they were last stored.
    artist_page_changed: bool,
    /// A save of them failed and was reported; the next failures are not.
    artist_page_unsaved: bool,
    /// The same for Home.
    home_page: HomePage,
    home_page_changed: bool,
    home_page_unsaved: bool,
    hold: Option<ScanHold>,
    /// The running scan, with the flag that stops it.
    scan: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
    scanning: bool,
    /// A scan was asked for while one ran; one more runs after it, however often it was asked.
    scan_again: bool,
    queue: Queue,
    /// How far the playing track has played, as last reported.
    position: Duration,
    /// Whether the player holds the queue's playing track. After a restart it does not: the
    /// track comes back paused, and Resume opens it at `position`.
    loaded: bool,
    /// The queue's track lists as last stored, so unchanged lists are not written again.
    saved_lists: Option<(Vec<PathBuf>, Vec<PathBuf>, Vec<usize>)>,
    /// Each track's number in `tracks`, by path.
    numbers: HashMap<PathBuf, usize>,
    /// A queue save failed and was reported; the next failures are not.
    queue_unsaved: bool,
    /// The player's number for the current play; events from older plays are dropped.
    play: u64,
    state: State,
    volume: u8,
    muted: bool,
    /// The volume changed since it was last stored.
    volume_changed: bool,
    /// A volume save failed and was reported; the next failures are not.
    volume_unsaved: bool,
    recent_searches: Vec<String>,
    /// Whether `recent_searches` came from the database. When the database could not be
    /// read, searches are kept for this run only, so saving cannot wipe the stored ones.
    searches_loaded: bool,
    /// The recent searches changed since they were last stored.
    searches_changed: bool,
    /// A save of them failed and was reported; the next failures are not.
    searches_unsaved: bool,
    /// A newer Calando made the database: nothing is saved, and that was reported once.
    newer_database: bool,
    playlists: Arc<Vec<Node>>,
    /// The track list is not one sent during a scan, which may lack tracks.
    list_complete: bool,
    /// The entries last removed from a playlist, until they are put back.
    removed: Option<Removed>,
    /// Tracks that could not be played since a track last started; meeting one again means
    /// none in the queue can be played.
    skipped: HashSet<PathBuf>,
    /// A play was asked for, its sound has not started yet, and it was not paused meanwhile.
    starting: bool,
    /// Losing the output paused the playing track; it goes on when an output comes back.
    resume_when_back: bool,
    listening: Listening,
    /// Newest first, with the playing track's own play once that counts.
    history: Vec<Played>,
    /// The history as last sent.
    history_sent: Arc<Vec<usize>>,
    /// Plays that are not stored yet.
    plays: Vec<Play>,
    /// Storing plays failed and was reported; the next failures are not.
    plays_unsaved: bool,
    /// The playing track of the stored queue.
    saved_playing: Option<PathBuf>,
    #[cfg(feature = "test-internals")]
    pretend_time: Option<i64>,
}

impl Core {
    fn new(
        config: Config,
        database: Database,
        art_cache: PathBuf,
        hold: Option<ScanHold>,
        input: Sender<Input>,
        events: Sender<Event>,
    ) -> Self {
        let mut player = {
            let input = input.clone();
            Player::new(move |play, event| {
                let _ = input.send(Input::Player(play, event));
            })
        };
        player.set_levelling(config.volume_levelling);
        Self {
            music_folders: config.music_folders,
            database,
            art_cache,
            input,
            events,
            player,
            tracks: Arc::new(Vec::new()),
            found: Found::default(),
            ignored: HashSet::new(),
            library_problems: Vec::new(),
            problems: Arc::new(Vec::new()),
            stored: true,
            read_again: HashSet::new(),
            artist_page: ArtistPage::default(),
            home_page: HomePage::default(),
            home_page_changed: false,
            home_page_unsaved: false,
            artist_page_changed: false,
            artist_page_unsaved: false,
            hold,
            scan: None,
            scanning: false,
            scan_again: false,
            queue: Queue::default(),
            position: Duration::ZERO,
            loaded: false,
            saved_lists: None,
            numbers: HashMap::new(),
            queue_unsaved: false,
            play: 0,
            state: State::Stopped,
            volume: 100,
            muted: false,
            volume_changed: false,
            volume_unsaved: false,
            recent_searches: Vec::new(),
            searches_loaded: false,
            searches_changed: false,
            searches_unsaved: false,
            newer_database: false,
            playlists: Arc::new(Vec::new()),
            list_complete: true,
            removed: None,
            skipped: HashSet::new(),
            starting: false,
            resume_when_back: false,
            listening: Listening::default(),
            history: Vec::new(),
            history_sent: Arc::default(),
            plays: Vec::new(),
            plays_unsaved: false,
            saved_playing: None,
            #[cfg(feature = "test-internals")]
            pretend_time: None,
        }
    }

    fn run(mut self, inputs: Receiver<Input>, watching: Watching) {
        self.load();
        let _watch: Watch = {
            let (input, events) = (self.input.clone(), self.events.clone());
            watch::start(
                &self.music_folders,
                watching,
                move || {
                    let _ = input.send(Input::Changed);
                },
                move |message| {
                    let _ = events.send(Event::Error(message));
                },
            )
        };
        for input in inputs {
            match input {
                Input::Command(command) => self.command(command),
                Input::Player(_, event @ (PlayerEvent::OutputLost | PlayerEvent::OutputBack)) => {
                    self.player_event(event)
                }
                Input::Player(play, event) if play == self.play => self.player_event(event),
                Input::Player(..) => {}
                Input::Partial(tracks) => {
                    self.set_tracks(tracks, false);
                    self.list_complete = false;
                    self.set_playlists(self.playlists.to_vec());
                }
                Input::Changed => self.scan(),
                Input::ScanFailed(reason) => self.scan_failed(reason),
                Input::Scanned(library, problems, send_list, stored) => {
                    self.stored = stored;
                    self.scanned(library, problems, send_list);
                }
                Input::ThumbnailsMade(made) => self.thumbnails_made(made),
                Input::Quit => {
                    self.count_heard(self.heard());
                    if self.queue != Queue::default() {
                        self.save_queue();
                    }
                    self.store_volume();
                    self.store_artist_page();
                    self.store_home_page();
                    self.store_recent_searches();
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
            Ok(Stored {
                newer: Some(message),
                ..
            }) => {
                self.stored = false;
                self.newer_database = true;
                self.send(Event::Error(message));
            }
            Ok(stored) => {
                if !stored.tracks.is_empty() {
                    self.tracks = Arc::new(stored.tracks);
                    self.numbers = numbers(&self.tracks);
                    self.send(Event::TrackListChanged(self.tracks.clone()));
                }
                self.ignored = stored.ignored;
                self.read_again = stored.read_again;
                if let Some(page) = stored.artist_page {
                    self.artist_page = page;
                    self.send(Event::ArtistPageChanged(page));
                }
                if let Some(page) = stored.home_page {
                    self.home_page = page;
                    self.send(Event::HomePageChanged(page));
                }
                self.library_problems = problems::find(&self.tracks, &stored.found);
                self.found = stored.found;
                self.history = stored.history;
                self.restore_queue(stored.queue, stored.position);
                self.restore_listening(stored.heard);
                self.send_history();
                self.set_playlists(stored.playlists);
                self.send_problems();
                if let Some((volume, muted)) = stored.volume {
                    (self.volume, self.muted) = (volume, muted);
                }
                self.searches_loaded = true;
                if !stored.recent_searches.is_empty() {
                    self.recent_searches = stored.recent_searches;
                    self.send(Event::RecentSearches(Arc::new(
                        self.recent_searches.clone(),
                    )));
                }
            }
            Err(message) => {
                self.stored = false;
                self.send(Event::Error(message));
            }
        }
        self.apply_volume();
    }

    fn apply_volume(&mut self) {
        let factor = if self.muted {
            0.0
        } else {
            gain::volume(self.volume)
        };
        self.player.set_volume(factor);
        self.send(Event::VolumeChanged {
            volume: self.volume,
            muted: self.muted,
        });
    }

    /// Stored with the queue, not at every change: a dragged slider sends many changes, and
    /// a save can wait seconds while a scan writes the database.
    fn store_volume(&mut self) {
        if !self.stored || !self.volume_changed {
            return;
        }
        match self.database.save_volume(self.volume, self.muted) {
            Ok(()) => (self.volume_changed, self.volume_unsaved) = (false, false),
            Err(message) => {
                if !std::mem::replace(&mut self.volume_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    fn store_artist_page(&mut self) {
        if !self.stored || !self.artist_page_changed {
            return;
        }
        match self.database.save_artist_page(self.artist_page) {
            Ok(()) => (self.artist_page_changed, self.artist_page_unsaved) = (false, false),
            Err(message) => {
                if !std::mem::replace(&mut self.artist_page_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    fn store_home_page(&mut self) {
        if !self.stored || !self.home_page_changed {
            return;
        }
        match self.database.save_home_page(self.home_page) {
            Ok(()) => (self.home_page_changed, self.home_page_unsaved) = (false, false),
            Err(message) => {
                if !std::mem::replace(&mut self.home_page_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    /// The stored queue comes back with its playing track paused where it was.
    fn restore_queue(&mut self, mut queue: Queue, position: Duration) {
        queue.keep_only(&self.tracks.iter().map(|t| t.path.as_path()).collect());
        if queue.current().is_some_and(|p| self.number_of(p).is_none()) {
            queue.playing = None;
        }
        self.queue = queue;
        if self.queue == Queue::default() {
            return;
        }
        if let Some(number) = self.playing_number() {
            self.position = position;
            self.send(Event::TrackChanged(number));
            self.set_state(State::Paused);
            self.send(Event::Position(position));
        }
        self.send_queue();
    }

    /// A track that already counted before the restart is still playing, so its play is not
    /// shown yet.
    fn restore_listening(&mut self, heard: Duration) {
        let Some(path) = self.queue.current().map(Path::to_path_buf) else {
            return;
        };
        self.saved_playing = Some(path.clone());
        self.start_listening(path);
        self.listening.before = heard;
        self.find_row();
        if self.listened_enough(heard) {
            let newest = self.history.first();
            let own = newest.filter(|played| played.path == self.listening.path);
            self.listening.counted_ms = own.map(|played| played.at_ms);
        }
    }

    fn start_listening(&mut self, path: PathBuf) {
        self.listening = Listening {
            path,
            origin: self.queue.origin(),
            ..Listening::default()
        };
    }

    /// How much of the playing track has been heard.
    fn heard(&self) -> Duration {
        self.listening.before + self.player.heard()
    }

    fn listened_enough(&mut self, heard: Duration) -> bool {
        if let Some(number) = self.number_of(&self.listening.path) {
            self.listening.track = Some(self.tracks[number].clone());
        }
        (self.listening.track.as_ref()).is_some_and(|t| history::counts(heard, t.length))
    }

    /// Makes a play of the playing track once enough of it was heard, and tells whether it did.
    /// `store_plays` stores it.
    fn count_heard(&mut self, heard: Duration) -> bool {
        if self.listening.counted_ms.is_some() || !self.listened_enough(heard) {
            return false;
        }
        let at_ms = self.now_ms();
        self.listening.counted_ms = Some(at_ms);
        let path = self.listening.path.clone();
        self.history.insert(
            0,
            Played {
                path: path.clone(),
                at_ms,
            },
        );
        self.plays.push(Play {
            path,
            row: self.listening.row,
            origin: self.listening.origin,
            track: self.listening.track.clone(),
            at_ms,
        });
        true
    }

    fn now_ms(&self) -> i64 {
        #[cfg(feature = "test-internals")]
        if let Some(time) = self.pretend_time {
            return time;
        }
        now_ms()
    }

    /// Stores the plays that are not stored yet. Ones that cannot be are tried again with the
    /// queue's next save, reported once.
    fn store_plays(&mut self) {
        if self.newer_database {
            self.plays.clear();
        }
        if self.plays.is_empty() {
            return;
        }
        // The stored queue can be older than this one, and name another track.
        let same = self.saved_playing.as_ref() == Some(&self.listening.path);
        let heard = same.then(|| self.heard());
        match self.database.save_plays(&self.plays, heard) {
            Ok(history) => {
                self.plays.clear();
                self.plays_unsaved = false;
                self.history = history;
                self.send_history();
            }
            Err(message) => {
                if !std::mem::replace(&mut self.plays_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    /// Found when a track starts, as a scan can move the row to the file's new path.
    fn find_row(&mut self) {
        if self.listening.row.is_none() && !self.newer_database && self.queue.current().is_some() {
            // Without it the play is stored by the file's path.
            self.listening.row = self
                .database
                .track_row(&self.listening.path)
                .unwrap_or_default();
        }
    }

    /// Sends the history when it differs from the last one sent, without the play of the track
    /// still playing.
    fn send_history(&mut self) {
        let shown = self.shown_history();
        if shown != *self.history_sent {
            self.history_sent = Arc::new(shown);
            self.send(Event::HistoryChanged(self.history_sent.clone()));
        }
    }

    /// Each track once, at its last play.
    fn shown_history(&self) -> Vec<usize> {
        let mut listed = HashSet::new();
        let playing = (self.history.first())
            .is_some_and(|newest| self.listening.counted_ms == Some(newest.at_ms));
        (self.history.iter().skip(usize::from(playing)))
            .filter_map(|played| self.number_of(&played.path))
            .filter(|&number| listed.insert(number))
            .take(history::SHOWN)
            .collect()
    }

    fn number_of(&self, path: &Path) -> Option<usize> {
        self.numbers.get(path).copied()
    }

    fn playing_number(&self) -> Option<usize> {
        self.queue.current().and_then(|p| self.number_of(p))
    }

    /// The files of these tracks, or an error event when `first` is not among them.
    fn list(&self, name: &str, tracks: &[usize], first: usize) -> Option<Vec<PathBuf>> {
        let list: Option<Vec<PathBuf>> = tracks
            .iter()
            .map(|&n| self.tracks.get(n).map(|t| t.path.clone()))
            .collect();
        let list = list.filter(|list| first < list.len());
        if list.is_none() {
            self.send(Event::Error(format!("There is no track {first} in {name}")));
        }
        list
    }

    /// Moves the queue on. Where the library follows an album, all of it goes into the queue.
    fn advance(&mut self, ended: bool) -> Option<PathBuf> {
        let in_album = self.queue.goes_on;
        let next = self.queue.advance(ended)?;
        if in_album && !self.queue.goes_on {
            let library = self.tracks.iter().map(|t| t.path.clone()).collect();
            let first = self.number_of(&next);
            self.queue.start_after(library, first);
        }
        Some(next)
    }

    /// Sends the queue, and tells the player what to go on with at the end of the track.
    fn send_queue(&mut self) {
        let library = self.tracks.iter().map(|t| t.path.as_path());
        self.queue.choose_after(library);
        self.player
            .set_next(self.queue.peek().map(Path::to_path_buf));
        let shown = |paths: &[PathBuf]| -> (Vec<usize>, Vec<usize>) {
            (paths.iter().enumerate())
                .filter_map(|(place, p)| Some((self.number_of(p)?, place)))
                .unzip()
        };
        let (next_in_queue, next_in_queue_places) = shown(&self.queue.added);
        let (next_from, next_from_places) = shown(self.queue.upcoming());
        self.send(Event::QueueChanged(Arc::new(QueueView {
            playing: self.playing_number(),
            next_in_queue,
            next_in_queue_places,
            next_from_name: self.queue.from_name.clone(),
            next_from_artist: self.queue.from_artist,
            next_from,
            next_from_places,
            next_up: self.queue.next_up().and_then(|p| self.number_of(p)),
            repeat: self.queue.repeat,
            shuffle: self.queue.shuffle,
        })));
    }

    /// Sends the queue and stores it with how far its track has played.
    fn queue_changed(&mut self) {
        self.send_queue();
        self.save_queue();
    }

    fn save_queue(&mut self) {
        if let Some(position) = self.player.position().filter(|_| self.loaded) {
            self.position = position;
        }
        self.store_queue();
    }

    /// Stores the queue with `position`. The track lists are written only when they changed:
    /// "Next from" can hold the whole library. A failing save is reported once, not after
    /// every track change, until a save works again.
    fn store_queue(&mut self) {
        self.store_plays();
        self.find_row();
        // Not while the database does not hold the whole track list (it could not be read,
        // or a music folder could not be opened): the queue in memory may lack its tracks.
        if !self.stored {
            return;
        }
        self.store_volume();
        self.store_artist_page();
        self.store_home_page();
        self.store_recent_searches();
        let lists = (&self.queue.added, &self.queue.from, &self.queue.places);
        let changed = self
            .saved_lists
            .as_ref()
            .is_none_or(|(a, f, p)| (a, f, p) != lists);
        match (self.database).save_queue(&self.queue, self.position, self.heard(), changed) {
            Ok(()) => {
                if changed {
                    self.saved_lists = Some((
                        self.queue.added.clone(),
                        self.queue.from.clone(),
                        self.queue.places.clone(),
                    ));
                }
                self.saved_playing = self.queue.current().map(Path::to_path_buf);
                self.queue_unsaved = false;
            }
            Err(message) => {
                if !std::mem::replace(&mut self.queue_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Scan => self.scan(),
            #[cfg(feature = "test-internals")]
            Command::PretendOutput(present) => self.player.pretend_output(present),
            #[cfg(feature = "test-internals")]
            Command::PretendHeard(more) => {
                self.listening.before += more;
                self.count_heard(self.heard());
                self.store_plays();
            }
            #[cfg(feature = "test-internals")]
            Command::PretendTime(time) => self.pretend_time = Some(time),
            Command::Play(number) => {
                if number >= self.tracks.len() {
                    self.send(Event::Error(format!("There is no track {number}")));
                    return;
                }
                let list = self.tracks.iter().map(|t| t.path.clone()).collect();
                if let Some(path) = self.queue.start(ALL_TRACKS.to_string(), list, number) {
                    self.play(&path);
                }
            }
            Command::PlayList {
                name,
                tracks,
                start,
            } => {
                if let Some(list) = self.list(&name, &tracks, start.unwrap_or(0))
                    && let Some(path) = self.queue.start(name, list, start)
                {
                    self.play(&path);
                }
            }
            Command::PlayAlbum {
                name,
                tracks,
                start,
            } => self.play_whole(name, &tracks, start, Origin::Album, false),
            Command::PlayPlaylist {
                id,
                name,
                tracks,
                start,
            } => self.play_whole(name, &tracks, start, Origin::Playlist(id), false),
            Command::PlayArtist {
                name,
                tracks,
                start,
            } => self.play_whole(name, &tracks, start, Origin::Chosen, true),
            Command::Pause => {
                self.resume_when_back = false;
                if self.state == State::Playing {
                    self.player.pause();
                    self.starting = false;
                    self.set_state(State::Paused);
                    self.save_queue();
                }
            }
            Command::Resume => {
                self.resume_when_back = false;
                if self.state == State::Paused {
                    if self.loaded {
                        self.player.resume();
                        self.set_state(State::Playing);
                    } else if let Some(path) = self.queue.current().map(Path::to_path_buf) {
                        self.play_at(&path, self.position);
                    }
                } else if self.state == State::Stopped
                    && !self.starting
                    && let Some(path) = self.advance(false)
                {
                    self.play(&path);
                }
            }
            Command::Next => {
                if let Some(path) = self.advance(false) {
                    self.play(&path);
                }
            }
            Command::Previous => {
                let played = match self.loaded {
                    true => self.player.position().unwrap_or_default(),
                    false => self.position,
                };
                match self.queue.previous(played) {
                    Some(Previous::Play(path)) => self.play(&path),
                    Some(Previous::Restart) => {
                        self.count_heard(self.heard());
                        self.player.forget_heard();
                        self.start_listening(self.listening.path.clone());
                        self.seek(Duration::ZERO);
                        self.store_queue();
                        self.send_history();
                    }
                    None => {}
                }
            }
            Command::Seek(position) => self.seek(position),
            Command::AddToQueue(numbers) => {
                let paths: Option<Vec<PathBuf>> = (numbers.iter())
                    .map(|&n| self.tracks.get(n).map(|t| t.path.clone()))
                    .collect();
                match paths {
                    Some(paths) => {
                        self.queue.add(paths);
                        self.queue_changed();
                    }
                    None => self.send(Event::Error("There is no such track to add".to_string())),
                }
            }
            Command::RemoveFromQueue(part, index) => {
                if self.queue.remove(part, index) {
                    self.queue_changed();
                }
            }
            Command::MoveInQueue { part, from, to } => {
                if self.queue.move_track(part, from, to) {
                    self.queue_changed();
                }
            }
            Command::MoveToQueue { from, to } => {
                if self.queue.move_to_queue(from, to) {
                    self.queue_changed();
                }
            }
            Command::ClearQueue => {
                self.queue.clear();
                self.queue_changed();
            }
            Command::JumpTo(part, index) => {
                if let Some(path) = self.queue.jump(part, index) {
                    self.play(&path);
                }
            }
            Command::PlayNow(number) => match self.tracks.get(number) {
                Some(track) => {
                    let path = track.path.clone();
                    self.queue.play_now(path.clone());
                    self.play(&path);
                }
                None => self.send(Event::Error(format!("There is no track {number}"))),
            },
            Command::CountPlays(span) => {
                let counted = match self.newer_database {
                    true => Ok(Vec::new()),
                    false => (self.database).count_plays(span, self.now_ms(), &self.numbers),
                };
                match counted {
                    Ok(counts) => self.send(Event::PlaysCounted(span, Arc::new(counts))),
                    Err(message) => self.send(Event::Error(message)),
                }
            }
            Command::FindRecentPlays => {
                let found = match self.newer_database {
                    true => Ok(RecentPlays::default()),
                    false => self.database.recent_plays(&self.numbers),
                };
                match found {
                    Ok(recent) => self.send(Event::RecentPlaysFound(Arc::new(recent))),
                    Err(message) => self.send(Event::Error(message)),
                }
            }
            Command::SetRepeat(repeat) => {
                self.queue.repeat = repeat;
                self.queue_changed();
            }
            Command::SetShuffle(on) => {
                if self.queue.set_shuffle(on) {
                    self.queue_changed();
                }
            }
            Command::SetVolume(volume) => {
                self.volume = volume.min(100);
                self.volume_changed = true;
                self.apply_volume();
            }
            Command::SetArtistPage(page) => {
                if page != self.artist_page {
                    self.artist_page = page;
                    self.artist_page_changed = true;
                    self.send(Event::ArtistPageChanged(page));
                }
            }
            Command::SetHomePage(page) => {
                if page != self.home_page {
                    self.home_page = page;
                    self.home_page_changed = true;
                    self.send(Event::HomePageChanged(page));
                }
            }
            Command::SetMute(muted) => {
                self.muted = muted;
                self.volume_changed = true;
                self.apply_volume();
            }
            Command::Ignore(problem) => self.ignore(&problem, true),
            Command::StopIgnoring(problem) => self.ignore(&problem, false),
            Command::RememberSearch(text) => {
                let Some(text) = search::recent_text(&text) else {
                    return;
                };
                let mut searches = self.recent_searches.clone();
                searches.retain(|s| !search::same_search(s, &text));
                searches.insert(0, text);
                searches.truncate(RECENT_SEARCHES);
                self.set_recent_searches(searches);
            }
            Command::ForgetSearch(text) => {
                let mut searches = self.recent_searches.clone();
                searches.retain(|s| !search::same_search(s, &text));
                self.set_recent_searches(searches);
            }
            Command::ClearSearches => self.set_recent_searches(Vec::new()),
            Command::CreatePlaylist {
                name,
                folder,
                tracks,
            } => self.make_node(false, &name, folder, &tracks),
            Command::CreateFolder { name, folder } => self.make_node(true, &name, folder, &[]),
            Command::RenameNode(node, name) => {
                self.edit_playlists(|t| playlists::rename(t, node, &name));
            }
            Command::DeleteNode(node) => {
                self.edit_playlists(|t| playlists::delete(t, node));
            }
            Command::MoveNode {
                node,
                folder,
                place,
            } => {
                self.edit_playlists(|t| playlists::move_node(t, node, folder, place));
            }
            Command::AddToPlaylist(playlist, paths) => {
                let (list, numbers) = (self.tracks.clone(), self.numbers.clone());
                let chosen = Chosen {
                    paths: &paths,
                    list: &list,
                    numbers: &numbers,
                };
                self.edit_playlists(|t| playlists::add(t, playlist, &chosen));
            }
            Command::RemoveFromPlaylist { playlist, entries } => {
                let removed = self.edit_playlists(|t| playlists::remove(t, playlist, &entries));
                if let Some(removed @ Some(_)) = removed {
                    self.removed = removed;
                }
            }
            Command::UndoRemove => {
                if let Some(removed) = self.removed.take()
                    && self
                        .edit_playlists(|t| playlists::undo(t, &removed))
                        .is_none()
                {
                    self.removed = Some(removed);
                }
            }
            Command::MoveInPlaylist {
                playlist,
                entry,
                to,
            } => {
                self.edit_playlists(|t| playlists::move_entry(t, playlist, entry, to));
            }
            Command::ImportPlaylists { files, folder } => {
                let (mut made, mut failed) = (Vec::new(), Vec::new());
                for file in &files {
                    match self.import_playlist(file, folder) {
                        Ok(imported) => made.push(imported),
                        Err(why) => failed.push(why),
                    }
                }
                if made.is_empty() {
                    for why in failed {
                        self.send(Event::Error(why));
                    }
                } else {
                    self.send(Event::PlaylistsImported { made, failed });
                }
            }
            Command::ExportPlaylist { playlist, file } => self.export_playlist(playlist, &file),
        }
    }

    fn make_node(&mut self, folder: bool, name: &str, parent: Option<i64>, paths: &[PathBuf]) {
        let (list, numbers) = (self.tracks.clone(), self.numbers.clone());
        let chosen = Chosen {
            paths,
            list: &list,
            numbers: &numbers,
        };
        let made = self.edit_playlists(|t| playlists::create(t, folder, name, parent, &chosen));
        if let Some(id) = made {
            self.send(Event::PlaylistMade(id));
        }
    }

    fn import_playlist(&mut self, file: &Path, folder: Option<i64>) -> Result<Imported, String> {
        let shown = file.file_name().unwrap_or(file.as_os_str());
        let failed = |why| format!("Could not import {}: {why}", shown.to_string_lossy());
        // A list that lacks tracks would match the wrong ones by file name, or none.
        if !self.list_complete || (self.scanning && self.tracks.is_empty()) {
            return Err(failed("wait until the library is scanned".to_string()));
        }
        let list = m3u::read(file).map_err(failed)?;
        let (tracks, numbers) = (self.tracks.clone(), self.numbers.clone());
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let (id, name, found) = self
            .try_edit_playlists(|t| {
                playlists::import(t, &name, folder, &list.entries, &tracks, &numbers)
            })
            .map_err(failed)?;
        Ok(Imported {
            id,
            name,
            found,
            missing: list.entries.len() - found,
            addresses: list.addresses,
        })
    }

    fn export_playlist(&mut self, playlist: i64, file: &Path) {
        let node = self.playlists.iter().find(|n| n.id == playlist);
        let Some((name, Kind::Playlist(entries))) = node.map(|n| (n.name.clone(), &n.kind)) else {
            self.send(Event::Error("That playlist no longer exists".to_string()));
            return;
        };
        let tracks = entries.len();
        let text = m3u::text(entries, file, &self.music_folders);
        self.send(match std::fs::write(file, text) {
            Ok(()) => Event::PlaylistExported { name, tracks },
            Err(e) => Event::Error(format!(
                "Could not export {name} to {}: {e}",
                file.display()
            )),
        });
    }

    /// Shown only once stored, as ignored problems are.
    fn edit_playlists<T>(
        &mut self,
        edit: impl FnOnce(&Transaction) -> Result<T, Refused>,
    ) -> Option<T> {
        match self.try_edit_playlists(edit) {
            Ok(given) => Some(given),
            Err(message) => {
                self.send(Event::Error(message));
                None
            }
        }
    }

    fn try_edit_playlists<T>(
        &mut self,
        edit: impl FnOnce(&Transaction) -> Result<T, Refused>,
    ) -> Result<T, String> {
        let (nodes, given) = self.database.edit_playlists(edit)?;
        self.set_playlists(nodes);
        Ok(given)
    }

    /// Sends the playlists when they differ from the last ones sent.
    fn set_playlists(&mut self, mut nodes: Vec<Node>) {
        playlists::number(&mut nodes, &self.numbers, self.list_complete);
        if nodes != *self.playlists {
            self.playlists = Arc::new(nodes);
            self.send(Event::PlaylistsChanged(self.playlists.clone()));
            self.send_problems();
        }
    }

    /// Shown only once stored, as ignored problems are.
    fn set_recent_searches(&mut self, searches: Vec<String>) {
        if searches == self.recent_searches {
            return;
        }
        self.recent_searches = searches;
        self.searches_changed = true;
        self.send(Event::RecentSearches(Arc::new(
            self.recent_searches.clone(),
        )));
    }

    /// Stored with the queue and at quit, as the volume is: a save can wait seconds while a
    /// scan writes the database, and the window remembers a search after each one.
    fn store_recent_searches(&mut self) {
        if !self.searches_loaded || !self.searches_changed {
            return;
        }
        match self.database.save_recent_searches(&self.recent_searches) {
            Ok(()) => (self.searches_changed, self.searches_unsaved) = (false, false),
            Err(message) => {
                if !std::mem::replace(&mut self.searches_unsaved, true) {
                    self.send(Event::Error(message));
                }
            }
        }
    }

    fn ignore(&mut self, problem: &Problem, ignored: bool) {
        let key = problem.key();
        // Shown only once stored, so the list never promises what a restart would undo.
        if let Err(message) = self.database.set_ignored(&key, ignored) {
            self.send(Event::Error(message));
            return;
        }
        if ignored {
            self.ignored.insert(key);
        } else {
            self.ignored.remove(&key);
        }
        self.send_problems();
    }

    /// Sends the library's problems and the playlists' missing files, marked by what is ignored,
    /// when they differ from the last ones sent.
    fn send_problems(&mut self) {
        let mut problems = self.library_problems.clone();
        problems.extend(problems::missing(&self.playlists));
        problems::mark_ignored(&mut problems, &self.ignored);
        if problems != *self.problems {
            self.problems = Arc::new(problems);
            self.send(Event::ProblemsChanged(self.problems.clone()));
        }
    }

    fn scan(&mut self) {
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let stop = Arc::new(AtomicBool::new(false));
        let stored = self.stored;
        let read_again = self.read_again.clone();
        let newer_database = self.newer_database;
        let (folders, known, known_found, database, art_cache, input, events, hold) = (
            self.music_folders.clone(),
            self.tracks.clone(),
            self.found.clone(),
            self.database.clone(),
            self.art_cache.clone(),
            self.input.clone(),
            self.events.clone(),
            self.hold.clone(),
        );
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let failed = input.clone();
            // A panic in a tag library on a strange file must not leave the core thinking a
            // scan still runs, which would quietly stop every later scan.
            let scanned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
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
                // A track without a stamp is read again.
                let mut read_from = known.clone();
                if !read_again.is_empty() {
                    for track in Arc::make_mut(&mut read_from) {
                        if read_again.contains(&track.path) {
                            track.stamp = None;
                        }
                    }
                }
                let Some(library) = scan::rescan(
                    &folders,
                    &read_from,
                    &known_found.encodings,
                    PARTIAL_EVERY,
                    progress,
                    partial,
                ) else {
                    return;
                };
                let changed = library.tracks != *known;
                let found = Found {
                    failed: library.failed.clone(),
                    failed_folders: library.failed_folders.clone(),
                    encodings: library.problems.clone(),
                };
                // A folder that is missing or unmounted would otherwise wipe its tracks from the
                // stored library; the list in memory still shows what the scan found.
                let unreachable: Vec<String> = folders
                    .iter()
                    .filter(|folder| std::fs::read_dir(folder).is_err())
                    .map(|folder| folder.display().to_string())
                    .collect();
                let mut library = library;
                let saved = if !unreachable.is_empty() {
                    Err(format!(
                        "Could not open the music folder {}; the stored library was kept as it was",
                        unreachable.join(", ")
                    ))
                } else if newer_database {
                    Ok(())
                } else if changed || found != known_found || !stored || !read_again.is_empty() {
                    database.save(&library.tracks, &found).map(|first_seen| {
                        for (track, first_seen) in library.tracks.iter_mut().zip(first_seen) {
                            track.first_seen_ms = Some(first_seen);
                        }
                    })
                } else {
                    Ok(())
                };
                let stored = saved.is_ok() && !newer_database;
                if let Err(message) = saved {
                    let _ = events.send(Event::Error(message));
                }
                let arts: Vec<art::Art> = albums::group(&library.tracks)
                    .into_iter()
                    .filter_map(|album| album.art)
                    .collect();
                let problems = problems::find(&library.tracks, &found);
                let _ = input.send(Input::Scanned(
                    library,
                    problems,
                    changed || sent_partial,
                    stored,
                ));
                // After Scan finished, so a big library can be browsed while its art is made.
                wait_before_thumbnails(hold.as_ref(), &stopped);
                // Without every music folder, the albums of the missing one would look unused.
                // The library is saved and shown by now, so a panic here costs only thumbnails.
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    art::make_thumbnails(&art_cache, &arts, unreachable.is_empty(), || {
                        stopped.load(Ordering::Relaxed)
                    })
                }));
                let made = match made {
                    Ok((made, written)) => {
                        if let Err(message) = written {
                            let _ = events.send(Event::Error(message));
                        }
                        made
                    }
                    Err(panic) => {
                        let reason = panic_reason(panic.as_ref());
                        let _ = events.send(Event::Error(format!(
                            "Album art thumbnails stopped because of an unexpected error ({reason})"
                        )));
                        Vec::new()
                    }
                };
                let _ = input.send(Input::ThumbnailsMade(made));
            }));
            if let Err(panic) = scanned {
                let _ = failed.send(Input::ScanFailed(panic_reason(panic.as_ref())));
            }
        });
        self.scan = Some((stop, thread));
    }

    fn play_whole(
        &mut self,
        name: String,
        tracks: &[usize],
        start: Start,
        origin: Origin,
        artist: bool,
    ) {
        let first = match start {
            Start::At(first) => first,
            Start::Whole | Start::Shuffled => 0,
        };
        if let Some(list) = self.list(&name, tracks, first)
            && let Some(path) = self.queue.start_album(name, list, start)
        {
            self.queue.from_artist = artist;
            self.queue.from_origin = origin;
            self.play(&path);
        }
    }

    /// The scan still runs until its thumbnails are made: a scan asked for meanwhile waits.
    fn scanned(&mut self, library: Library, problems: Vec<Problem>, send_list: bool) {
        self.read_again.clear();
        let failed = library.failed.len();
        self.found = Found {
            failed: library.failed,
            failed_folders: library.failed_folders,
            encodings: library.problems,
        };
        if send_list {
            // A scan that could not open every music folder is not stored; the queue keeps
            // that folder's tracks too.
            self.set_tracks(library.tracks, self.stored);
        }
        self.list_complete = true;
        self.library_problems = problems;
        let nodes = match self.stored {
            true => self.database.playlists(),
            false => Ok(self.playlists.to_vec()),
        };
        match nodes {
            Ok(nodes) => self.set_playlists(nodes),
            Err(message) => {
                self.send(Event::Error(message));
                self.set_playlists(self.playlists.to_vec());
            }
        }
        self.send_problems();
        if self.stored {
            self.store_plays();
            // A moved file has its plays under its new path now.
            if self.plays.is_empty() {
                match self.database.history() {
                    Ok(history) => self.history = history,
                    Err(message) => self.send(Event::Error(message)),
                }
            }
        }
        self.send_history();
        self.send(Event::ScanFinished {
            tracks: self.tracks.len(),
            failed,
        });
    }

    fn thumbnails_made(&mut self, made: Vec<String>) {
        self.scanning = false;
        if let Some((_, scan)) = self.scan.take() {
            let _ = scan.join();
        }
        self.send(Event::ThumbnailsReady(made));
        if std::mem::take(&mut self.scan_again) {
            self.scan();
        }
    }

    fn scan_failed(&mut self, reason: String) {
        self.scanning = false;
        if let Some((_, scan)) = self.scan.take() {
            let _ = scan.join();
        }
        self.send(Event::Error(format!(
            "The scan stopped because of an unexpected error ({reason}); the stored library was kept as it was"
        )));
        if std::mem::take(&mut self.scan_again) {
            self.scan();
        }
    }

    /// `complete` is false for a list that may lack tracks that still exist: one sent during a
    /// scan, or one from a scan that could not open a music folder. Such a list leaves the
    /// queue as it is; its tracks that the list lacks are not shown until they are back.
    fn set_tracks(&mut self, tracks: Vec<Track>, complete: bool) {
        self.tracks = Arc::new(tracks);
        self.numbers = numbers(&self.tracks);
        self.send(Event::TrackListChanged(self.tracks.clone()));
        self.renumber_queue(complete);
        // Sent also with the same numbers: they name tracks of the new list now.
        let shown = Arc::new(self.shown_history());
        if !shown.is_empty() || !self.history_sent.is_empty() {
            self.history_sent = shown.clone();
            self.send(Event::HistoryChanged(shown));
        }
    }

    fn renumber_queue(&mut self, complete: bool) {
        if self.queue == Queue::default() {
            return;
        }
        // Queued tracks may have new numbers in the new list, or be gone from it.
        let before = self.queue.clone();
        if complete {
            self.queue
                .keep_only(&self.tracks.iter().map(|t| t.path.as_path()).collect());
        }
        if let Some(number) = self.playing_number() {
            self.send(Event::TrackChanged(number));
            // A front-end shows a new track at 0:00; this one is where it was.
            if !self.loaded {
                self.send(Event::Position(self.position));
            }
        }
        self.send_queue();
        if self.queue != before {
            self.save_queue();
        }
    }

    /// Plays the queue's playing track, which is `path`.
    fn play(&mut self, path: &Path) {
        self.count_heard(self.heard());
        self.start_listening(path.to_path_buf());
        self.play_at(path, Duration::ZERO);
        self.send_history();
    }

    fn play_at(&mut self, path: &Path, start: Duration) {
        if let Some(number) = self.number_of(path) {
            self.send(Event::TrackChanged(number));
        }
        self.starting = true;
        self.play = self.player.play(path);
        if start > Duration::ZERO {
            self.player.seek(start);
        }
        self.loaded = true;
        // Stored as asked: the player has not reached `start` yet.
        self.position = start;
        self.send_queue();
        self.store_queue();
    }

    fn stop_at_end(&mut self) {
        self.skipped.clear();
        self.starting = false;
        self.count_heard(self.heard());
        self.player.stop();
        self.listening = Listening::default();
        self.loaded = false;
        self.position = Duration::ZERO;
        self.set_state(State::Stopped);
        self.queue_changed();
        self.send_history();
    }

    fn seek(&mut self, position: Duration) {
        if self.queue.current().is_none() {
            return;
        }
        if self.loaded {
            self.player.seek(position);
        } else {
            self.position = position;
            self.send(Event::Position(position));
        }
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
            // A new play always starts unpaused, even if the previous track was paused. This can
            // arrive after a Pause, which must hold.
            PlayerEvent::Started => {
                self.skipped.clear();
                if std::mem::take(&mut self.starting) {
                    self.set_state(State::Playing);
                }
            }
            PlayerEvent::Position(position) => {
                self.position = position;
                self.send(Event::Position(position));
                // Not on every event: a locked database makes each try wait.
                if self.count_heard(self.heard()) {
                    self.store_plays();
                }
            }
            PlayerEvent::Heard(heard) => {
                self.count_heard(self.listening.before + heard);
            }
            PlayerEvent::Advanced(path) => {
                self.skipped.clear();
                match self.advance(true) {
                    Some(next) if next == path => {
                        if let Some(number) = self.number_of(&path) {
                            self.send(Event::TrackChanged(number));
                        }
                        self.position = Duration::ZERO;
                        self.start_listening(path);
                        self.queue_changed();
                        self.send_history();
                    }
                    // The queue changed after the player had gone on: play what it says now.
                    Some(next) => self.play(&next),
                    None => self.stop_at_end(),
                }
            }
            PlayerEvent::Finished => {
                let mut next = self.advance(true);
                while let Some(path) = &next
                    && self.skipped.contains(path)
                {
                    if !self.queue.goes_on_past(&self.skipped) {
                        self.stop_at_end();
                        self.send(Event::Error(
                            "Stopped: no track in the queue could be played".to_string(),
                        ));
                        return;
                    }
                    next = self.advance(true);
                }
                match next {
                    Some(path) => self.play(&path),
                    None => self.stop_at_end(),
                }
            }
            PlayerEvent::Unplayable { path, problem } => {
                self.send(Event::Error(skipped_message(&path, problem)));
                // A damaged file played its first part, so it can come round again.
                if problem != FileProblem::Damaged {
                    self.skipped.insert(path);
                }
            }
            PlayerEvent::OutputLost => self.output_lost(),
            PlayerEvent::OutputBack => {
                let paused_by_loss = std::mem::take(&mut self.resume_when_back);
                if paused_by_loss
                    && self.state == State::Paused
                    && !self.loaded
                    && let Some(path) = self.queue.current().map(Path::to_path_buf)
                {
                    self.play_at(&path, self.position);
                }
            }
            PlayerEvent::Error(message) => {
                self.send(Event::Error(message));
                // The play could not start: the track stays, paused, and Resume tries again.
                if self.loaded && self.player.position().is_none() {
                    self.loaded = false;
                    self.starting = false;
                    self.set_state(State::Paused);
                }
            }
        }
    }

    /// Stops the player, so nothing plays unheard into PipeWire's Dummy Output, and keeps the
    /// track paused where it was. Resume still plays: a wrong judgement must never lock
    /// playback out.
    fn output_lost(&mut self) {
        if !self.loaded {
            return;
        }
        // Just after a play started the player has not reached its start yet.
        if self.state == State::Playing
            && let Some(position) = self.player.position()
        {
            self.position = position;
        }
        self.resume_when_back = self.state == State::Playing || self.starting;
        self.starting = false;
        self.listening.before = self.heard();
        self.player.stop();
        // Events still on their way from the stopped play are dropped: play numbers start at 1.
        self.play = 0;
        self.loaded = false;
        self.set_state(State::Paused);
        self.store_queue();
        if self.resume_when_back {
            self.send(Event::Error(
                "No audio output: paused until one comes back".to_string(),
            ));
        }
    }
}

/// The status strip's message for a file that could not be played.
fn skipped_message(path: &Path, problem: FileProblem) -> String {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy();
    match problem {
        FileProblem::Missing => format!("Skipped {name}: file is missing"),
        FileProblem::NoPermission => format!("Skipped {name}: no permission to read the file"),
        FileProblem::Unreadable => format!("Skipped {name}: file could not be read"),
        FileProblem::Damaged => format!("Skipped the rest of {name}: file is damaged"),
    }
}

fn numbers(tracks: &[Track]) -> HashMap<PathBuf, usize> {
    (tracks.iter().enumerate())
        .map(|(n, t)| (t.path.clone(), n))
        .collect()
}

#[cfg(feature = "test-internals")]
fn wait_at_hold(hold: Option<&ScanHold>, done: usize, stopped: &AtomicBool) {
    hold_here(
        hold.filter(|h| !h.before_thumbnails && h.after == done),
        stopped,
    );
}

fn panic_reason(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

#[cfg(feature = "test-internals")]
fn wait_before_thumbnails(hold: Option<&ScanHold>, stopped: &AtomicBool) {
    hold_here(hold.filter(|h| h.before_thumbnails), stopped);
}

#[cfg(feature = "test-internals")]
fn hold_here(hold: Option<&ScanHold>, stopped: &AtomicBool) {
    if let Some(hold) = hold {
        if hold.panic.swap(false, Ordering::Relaxed) {
            panic!("a test panic");
        }
        hold.held.store(true, Ordering::Relaxed);
        while !hold.released.load(Ordering::Relaxed) && !stopped.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(not(feature = "test-internals"))]
fn wait_at_hold(_: Option<&ScanHold>, _: usize, _: &AtomicBool) {}

#[cfg(not(feature = "test-internals"))]
fn wait_before_thumbnails(_: Option<&ScanHold>, _: &AtomicBool) {}
