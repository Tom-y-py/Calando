mod adding;
mod album;
mod art;
mod artist;
mod files;
mod grid;
mod history;
mod home;
mod info;
mod list;
mod listed;
mod nowplaying;
mod playlist;
mod problems;
mod queue;
mod rows;
mod search;
mod shelf;
mod songs;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use calando_core::Track;
use calando_core::config::{self, Env};
use calando_core::control::{self, Command, Event, Node, QueueView, Repeat, Start};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel, Weak};

slint::slint! {
    #[edition = "1.19"]
    export { AppWindow, Songs, SongRow, Input, Source, Adding, Artists, Card, GridRow, TrackRow, TopRow, HomeTile, ListRow, Field, SearchRow, TopResult, Piece, QueueRow, NowPlayingInfo, PlaylistRow, TreeRow, PickRow, ProblemRow, ProblemGroup } from "src/ui.slint";
}

use album::{AlbumKey, AlbumPage};
use artist::ArtistView;
use grid::{Cards, Grid};
use history::{History, Visit};
use home::{Held, HomeView, Listing};
use list::TrackList;
use listed::Listed;
use nowplaying::NowPlaying;
use playlist::Playlists;
use problems::Problems;
use queue::QueuePanel;
use search::{Opened, Search};

/// The pages of the main area.
#[derive(Debug, Clone, PartialEq)]
enum Page {
    /// In the history also what had focus on it, as for the problems.
    Home(Option<Box<Held>>),
    /// One of Home's lists in full, and the same.
    All(Listing, Option<Box<Held>>),
    Library(Tab),
    Album(AlbumKey),
    /// By name.
    Artist(String),
    /// A playlist or a folder.
    Playlist(i64),
    /// The search results for this text, on this tab.
    Search(String, search::Tab),
    /// The library problems, on this tab. In the history also the problem that had focus: the
    /// list can be another one on the way back.
    Problems(usize, Option<Box<calando_core::problems::Problem>>),
}

/// The Library's tabs; each keeps its own focus item and scroll position.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Albums,
    Artists,
    Tracks,
}

fn tab_named(name: &str) -> Tab {
    match name {
        "Artists" => Tab::Artists,
        "Tracks" => Tab::Tracks,
        _ => Tab::Albums,
    }
}

fn main() -> Result<(), slint::PlatformError> {
    set_up_malloc();
    let Some(env) = Env::from_process() else {
        eprintln!("calando: no home folder found; the config is not read");
        std::process::exit(1);
    };
    let (config, warnings) = config::load(&env);
    for warning in &warnings {
        eprintln!("{warning}");
    }
    let no_folders = config.music_folders.is_empty();

    let app = AppWindow::new()?;
    let done = |w: Weak<AppWindow>| {
        move |hash, loaded| {
            let _ = w.upgrade_in_event_loop(move |app| {
                give_memory_back_soon();
                let changed = with_grid(|g| g.art_loaded(&app, hash, loaded)).unwrap_or_default();
                with_grid(|g| {
                    with_search(|s| {
                        for hash in &changed {
                            s.art_changed(&app, g, hash);
                        }
                    });
                    with_queue(|q| {
                        for hash in &changed {
                            q.art_changed(&app, g, hash);
                        }
                    });
                    with_playlists(|p| {
                        for hash in &changed {
                            p.art_changed(&app, g, hash);
                        }
                    });
                    with_artist(|a| {
                        for hash in &changed {
                            a.art_changed(g, hash);
                        }
                    });
                    with_listed(|l| {
                        for hash in &changed {
                            l.art_changed(g, hash);
                        }
                    });
                    with_playlists(|p| {
                        with_home(|h| {
                            for hash in &changed {
                                h.art_changed(g, p, hash);
                            }
                        })
                    });
                    with_now(|n| {
                        for hash in &changed {
                            n.art_changed(&app, g, hash);
                        }
                    })
                });
            });
        }
    };
    let loader = art::Loader::thumbnails(env.art_cache(), done(app.as_weak()));
    let photo_tracks = listed::PhotoTracks::default();
    let reader = listed::photo_reader(photo_tracks.clone(), config.music_folders.clone());
    let photos = art::Loader::start(reader, done(app.as_weak()));
    GRID.with(|g| *g.borrow_mut() = Some(Grid::new(&app, loader, photos)));
    LISTED.with(|l| *l.borrow_mut() = Some(Listed::new(&app)));
    ALBUM.with(|a| *a.borrow_mut() = Some(AlbumPage::new(&app)));
    ARTIST.with(|a| *a.borrow_mut() = Some(ArtistView::new(&app, config.music_folders.clone())));
    LIST.with(|l| *l.borrow_mut() = Some(TrackList::new(&app)));
    SEARCH.with(|s| *s.borrow_mut() = Some(Search::new(&app)));
    QUEUE.with(|q| *q.borrow_mut() = Some(QueuePanel::new(&app)));
    PLAYLISTS.with(|p| *p.borrow_mut() = Some(Playlists::new(&app)));
    let home = HomeView::new(&app, no_folders, env.config_file());
    HOME.with(|h| *h.borrow_mut() = Some(home));
    PROBLEMS.with(|p| *p.borrow_mut() = Some(Problems::new(&app, env.home.clone())));
    let (core, events) = control::start(config, env.library_database(), env.art_cache());
    let core = Rc::new(core);
    forward_events(events, app.as_weak(), photo_tracks);

    queue_callbacks(&app, &core);
    playlist_callbacks(&app, &core);
    files::callbacks(&app, &core);
    adding::connect(&app, &core);
    songs::connect(&app, &core);
    artist::connect(&app, &core);
    listed::connect(&app, &core);
    home::connect(&app, &core);
    problems::connect(&app, &core);

    let c = core.clone();
    app.on_play_album(move |pos| {
        if let Some(command) = with_grid(|g| g.play(Cards::Library, pos as usize)).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_shuffle_album(move |pos| {
        let command = with_grid(|g| g.play(Cards::Library, pos as usize)).flatten();
        play_shuffled(&c, command);
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_add_album(move |pos| {
        if let Some(command) = with_grid(|g| g.add_to_queue(Cards::Library, pos as usize)).flatten()
        {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_open_album(move |pos| open_card(&w.unwrap(), Cards::Library, pos));
    let w = app.as_weak();
    app.on_open_library(move || {
        let app = w.unwrap();
        let tab = tab_named(&app.get_library_tab());
        open(&app, Page::Library(tab));
    });
    let w = app.as_weak();
    app.on_tab_shown(move |name| {
        let tab = tab_named(&name);
        if tab == Tab::Tracks {
            show_list(&w.unwrap());
        } else if tab == Tab::Artists {
            show_artists(&w.unwrap());
        }
        INFO_ASKED.set(INFO_ASKED.get() + 1);
        NAV.with(|n| n.borrow_mut().page = Page::Library(tab));
        listed::want_art();
    });
    let w = app.as_weak();
    app.on_set_list_sort(move |name| {
        if let Some(sort) = list::sort_from_name(&name) {
            let app = w.unwrap();
            with_grid(|g| with_list(|l| l.set_sort(&app, g, sort)));
            app.invoke_list_rows_changed(true, -1);
        }
    });
    let c = core.clone();
    app.on_play_list(move |row| {
        if let Some(command) = with_list(|l| l.play_row(row as usize)).flatten() {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_add_list(move |row| {
        if let Some(t) = with_list(|l| l.track_of(row as usize)).flatten() {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(vec![t]));
        }
    });
    let w = app.as_weak();
    app.on_list_info(move |row| {
        let track = with_list(|l| l.track_of(row as usize))
            .flatten()
            .and_then(|t| with_grid(|g| g.tracks().get(t).cloned()).flatten());
        if let Some(track) = track {
            show_info(&w.unwrap(), move || info::track(&track));
        }
    });
    let w = app.as_weak();
    app.on_card_info(move |pos| card_info(&w.unwrap(), Cards::Library, pos));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_album_play_pause(move || {
        if let Some(command) = with_album(|a| a.play_pause(&w.unwrap())).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_album_shuffle(move || play_shuffled(&c, with_album(|a| a.play_all()).flatten()));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_album_add(move || {
        if let Some(command) = with_album(|a| a.add_all()).flatten() {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_album_info(move || {
        let found = with_album(|a| a.album().cloned()).flatten();
        let tracks = with_grid(|g| g.tracks().clone());
        if let (Some(album), Some(tracks)) = (found, tracks) {
            show_info(&w.unwrap(), move || info::album(&album, &tracks));
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_play_track(move |row| {
        let row = row as usize;
        // A missing file cannot play: Enter shows its last known path instead, as in playlists.
        if with_album(|a| a.is_missing(row)).unwrap_or(false) {
            w.unwrap().invoke_track_info(row as i32);
        } else if let Some(command) = with_album(|a| a.play_row(row)).flatten() {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_add_track(move |row| {
        if let Some(command) = with_album(|a| a.add_row(row as usize)).flatten() {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_track_info(move |row| {
        let track = with_album(|a| a.track_of(row as usize))
            .flatten()
            .and_then(|t| with_grid(|g| g.tracks().get(t).cloned()).flatten());
        if let Some(track) = track {
            show_info(&w.unwrap(), move || info::track(&track));
        }
    });
    let w = app.as_weak();
    app.on_set_sort(move |name| {
        if let Some(sort) = grid::sort_from_name(&name) {
            with_grid(|g| g.set_sort(&w.unwrap(), sort));
        }
    });
    app.on_rows_shown(|first, last| {
        with_grid(|g| g.rows_shown(Cards::Library, first.max(0) as usize, last.max(0) as usize));
    });
    let w = app.as_weak();
    app.on_columns_changed(move |n| {
        with_grid(|g| g.set_columns(&w.unwrap(), Cards::Library, n.max(1) as usize));
    });
    connect_search(&app, &core);
    let (c, w) = (core.clone(), app.as_weak());
    app.on_play_pause(move || {
        let app = w.unwrap();
        if app.get_playing() {
            c.send(Command::Pause);
        } else if app.get_can_play() {
            c.send(Command::Resume);
        }
    });
    let c = core.clone();
    app.on_previous(move || c.send(Command::Previous));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_cycle_repeat(move || {
        let next = match w.unwrap().get_repeat().as_str() {
            "off" => Repeat::All,
            "all" => Repeat::One,
            _ => Repeat::Off,
        };
        c.send(Command::SetRepeat(next));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_toggle_shuffle(move || c.send(Command::SetShuffle(!w.unwrap().get_shuffle())));
    let c = core.clone();
    app.on_set_volume(move |volume| c.send(Command::SetVolume(volume.clamp(0, 100) as u8)));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_toggle_mute(move || c.send(Command::SetMute(!w.unwrap().get_muted())));
    let w = app.as_weak();
    app.on_close_message(move || {
        clear_message(&w.unwrap());
    });
    let w = app.as_weak();
    app.on_message_hover(move |hovering| {
        STRIP_HOVERED.set(hovering);
        if hovering {
            MESSAGE_TIMER.with(Timer::stop);
        } else if !w.unwrap().get_message().is_empty() {
            start_message_timer(w.clone());
        }
    });
    let w = app.as_weak();
    app.global::<Input>().on_back(move || {
        let app = w.unwrap();
        let leaving = leaving(&app);
        let to = NAV.with(|n| n.borrow_mut().history.back(leaving));
        if let Some(to) = to {
            arrive(&app, to, false);
        }
    });
    let w = app.as_weak();
    app.global::<Input>().on_forward(move || {
        let app = w.unwrap();
        let leaving = leaving(&app);
        let to = NAV.with(|n| n.borrow_mut().history.forward(leaving));
        if let Some(to) = to {
            arrive(&app, to, false);
        }
    });
    app.on_quit(|| {
        let _ = slint::quit_event_loop();
    });

    let c = core.clone();
    app.on_next(move || c.send(Command::Next));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_seek(move |seconds| {
        let seconds = seconds.max(0.0);
        // While paused the core sends no position, so the bar moves here.
        w.unwrap().set_position(seconds);
        c.send(Command::Seek(Duration::from_secs_f32(seconds)));
    });

    if no_folders {
        app.set_status("No music folders in config.toml".into());
    } else {
        core.send(Command::Scan);
    }
    let result = app.run();
    if std::env::var_os("CALANDO_ART_STATS").is_some()
        && let Some(report) = with_grid(|g| g.art_report())
    {
        eprintln!("{report}");
    }
    if std::env::var_os("CALANDO_QUEUE_STATS").is_some() {
        eprintln!("{}", queue_report());
    }
    result
}

/// glibc gives each thread that allocates its own memory pool and keeps what is freed in it,
/// which left about 25 MB behind the scan threads (step 4.11, `docs/measurements.md`). A
/// malloc option given in GLIBC_TUNABLES turns these off, so others can be measured.
fn set_up_malloc() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    if !std::env::var("GLIBC_TUNABLES").is_ok_and(|t| t.contains("glibc.malloc")) {
        // SAFETY: mallopt only sets a glibc option; it runs before other threads make pools.
        unsafe {
            libc::mallopt(libc::M_ARENA_MAX, MALLOC_ARENAS);
            libc::mallopt(libc::M_MMAP_THRESHOLD, OWN_MAPPING);
        }
    }
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
const MALLOC_ARENAS: libc::c_int = 2;

/// Blocks from this size on, thumbnails among them (100 KB), go back to the system the moment
/// they are freed. In a pool they left holes: 5 MB after every page (step 5.11).
#[cfg(all(target_os = "linux", target_env = "gnu"))]
const OWN_MAPPING: libc::c_int = 64 * 1024;

/// glibc keeps most of what was freed for itself: up to 35 MB after a scan, 16 MB after a search
/// (step 5.11, `docs/measurements.md`). It is given back once the work that used it is over,
/// off the window's thread, as it can take some milliseconds.
fn give_memory_back_soon() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    GIVE_BACK.with(|timer| {
        timer.start(slint::TimerMode::SingleShot, QUIET, || {
            std::thread::spawn(|| {
                // SAFETY: malloc_trim takes glibc's own locks and touches only free memory.
                unsafe { libc::malloc_trim(0) }
            });
        });
    });
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
const QUIET: Duration = Duration::from_secs(3);

#[cfg(all(target_os = "linux", target_env = "gnu"))]
thread_local! {
    static GIVE_BACK: slint::Timer = slint::Timer::default();
}

thread_local! {
    static GRID: RefCell<Option<Grid>> = const { RefCell::new(None) };
    static ALBUM: RefCell<Option<AlbumPage>> = const { RefCell::new(None) };
    static ARTIST: RefCell<Option<ArtistView>> = const { RefCell::new(None) };
    static HOME: RefCell<Option<HomeView>> = const { RefCell::new(None) };
    static LISTED: RefCell<Option<Listed>> = const { RefCell::new(None) };
    static LIST: RefCell<Option<TrackList>> = const { RefCell::new(None) };
    static SEARCH: RefCell<Option<Search>> = const { RefCell::new(None) };
    static QUEUE: RefCell<Option<QueuePanel>> = const { RefCell::new(None) };
    static PLAYLISTS: RefCell<Option<Playlists>> = const { RefCell::new(None) };
    static PROBLEMS: RefCell<Option<Problems>> = const { RefCell::new(None) };
    static NOW: RefCell<NowPlaying> = RefCell::new(NowPlaying::default());
    static QUEUE_TIMES: RefCell<Vec<std::time::Duration>> = const { RefCell::new(Vec::new()) };
    static NAV: RefCell<Nav> = RefCell::new(Nav { history: History::default(), page: Page::Home(None) });
}

struct Nav {
    history: History<Page>,
    page: Page,
}

fn with_artist<R>(f: impl FnOnce(&mut ArtistView) -> R) -> Option<R> {
    ARTIST.with(|a| a.borrow_mut().as_mut().map(f))
}

fn with_home<R>(f: impl FnOnce(&mut HomeView) -> R) -> Option<R> {
    HOME.with(|h| h.borrow_mut().as_mut().map(f))
}

fn with_listed<R>(f: impl FnOnce(&mut Listed) -> R) -> Option<R> {
    LISTED.with(|l| l.borrow_mut().as_mut().map(f))
}

fn with_grid<R>(f: impl FnOnce(&mut Grid) -> R) -> Option<R> {
    GRID.with(|g| g.borrow_mut().as_mut().map(f))
}

fn with_list<R>(f: impl FnOnce(&mut TrackList) -> R) -> Option<R> {
    LIST.with(|l| l.borrow_mut().as_mut().map(f))
}

fn with_search<R>(f: impl FnOnce(&mut Search) -> R) -> Option<R> {
    SEARCH.with(|s| s.borrow_mut().as_mut().map(f))
}

fn with_queue<R>(f: impl FnOnce(&mut QueuePanel) -> R) -> Option<R> {
    QUEUE.with(|q| q.borrow_mut().as_mut().map(f))
}

fn with_playlists<R>(f: impl FnOnce(&mut Playlists) -> R) -> Option<R> {
    PLAYLISTS.with(|p| p.borrow_mut().as_mut().map(f))
}

fn with_problems<R>(f: impl FnOnce(&mut Problems) -> R) -> Option<R> {
    PROBLEMS.with(|p| p.borrow_mut().as_mut().map(f))
}

fn with_now<R>(f: impl FnOnce(&mut NowPlaying) -> R) -> R {
    NOW.with(|n| f(&mut n.borrow_mut()))
}

/// The queue panel's rows send their edits; the core answers with a new queue.
fn queue_callbacks(app: &AppWindow, core: &Rc<control::CoreHandle>) {
    let c = core.clone();
    app.on_now_jump_next(move || {
        if let Some(command) = with_queue(|q| q.jump_next()).flatten() {
            c.send(command);
        }
    });
    let w = app.as_weak();
    app.on_now_shown(move |shown| {
        let app = w.unwrap();
        with_grid(|g| with_now(|n| n.set_shown(&app, g, shown)));
    });
    let c = core.clone();
    app.on_queue_jump(move |part, row| {
        if let Some(command) = with_queue(|q| q.jump(part, row as usize)).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_queue_remove(move |part, row| {
        if let Some(command) = with_queue(|q| q.remove(part, row as usize)).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_queue_move(move |part, from, to| {
        if let Some(command) =
            with_queue(|q| q.move_track(part, from as usize, to as usize)).flatten()
        {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_queue_move_to_queue(move |from, to| {
        if let Some(command) = with_queue(|q| q.move_to_queue(from as usize, to as usize)).flatten()
        {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_queue_clear(move || {
        if let Some(command) = with_queue(|q| q.clear()).flatten() {
            c.send(command);
        }
    });
    let w = app.as_weak();
    app.on_queue_show_history(move |on| {
        with_queue(|q| q.show_history(on));
        show_queue_panel(&w.unwrap(), None, None);
    });
    app.on_queue_rows_shown(move |first, last| {
        let shown = (first >= 0).then_some((first as usize, last.max(0) as usize));
        with_grid(|g| with_queue(|q| q.rows_shown(g, shown)));
    });
    let w = app.as_weak();
    app.on_queue_open_now(move || {
        let key = with_queue(|q| q.now_playing())
            .flatten()
            .and_then(|n| with_grid(|g| g.album_of(n).map(album::key_of)).flatten());
        if let Some(key) = key {
            open(&w.unwrap(), Page::Album(key));
        }
    });
}

/// The sidebar's playlists and the playlist page (docs/design.md sections 8 and 14).
fn playlist_callbacks(app: &AppWindow, core: &Rc<control::CoreHandle>) {
    let (c, w) = (core.clone(), app.as_weak());
    app.on_new_playlist(move || {
        let at = w.unwrap().get_node_focus().into();
        let made = with_playlists(|p| (p.new_name("New playlist"), p.is_folder(at).then_some(at)));
        if let Some((name, folder)) = made {
            c.send(Command::CreatePlaylist {
                name,
                folder,
                tracks: Vec::new(),
            });
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_new_folder(move || {
        let at = w.unwrap().get_node_focus().into();
        let made = with_playlists(|p| (p.new_name("New folder"), p.is_folder(at).then_some(at)));
        if let Some((name, folder)) = made {
            c.send(Command::CreateFolder { name, folder });
        }
    });
    let w = app.as_weak();
    app.on_open_playlist(move |id| open(&w.unwrap(), Page::Playlist(id.into())));
    let w = app.as_weak();
    app.on_toggle_folder(move |id| {
        let app = w.unwrap();
        let selected = app.get_tree_selected();
        if let Some(line) = with_playlists(|p| p.toggle(id.into(), selected)) {
            app.invoke_tree_changed(line);
        }
    });
    let c = core.clone();
    app.on_play_playlist(move |id| {
        let command = with_grid(|g| with_playlists(|p| p.play(g.tracks(), id.into())));
        if let Some(command) = command.flatten().flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_shuffle_playlist(move |id| {
        let command = with_grid(|g| with_playlists(|p| p.play(g.tracks(), id.into())));
        play_shuffled(&c, command.flatten().flatten());
    });
    app.on_card_node(|found, pos| {
        let id = with_playlists(|p| p.card_node(found, pos as usize)).flatten();
        id.map_or(-1, |id| id as i32)
    });
    app.on_cards_shown(|found, first, last| {
        let shown = (first >= 0).then_some((first as usize, last.max(0) as usize));
        with_grid(|g| with_playlists(|p| p.cards_shown(g, found, shown)));
    });
    let w = app.as_weak();
    app.on_card_columns_changed(move |found, n| {
        let app = w.unwrap();
        with_grid(|g| with_playlists(|p| p.set_columns(&app, g, found, n.max(1) as usize)));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_add_playlist(move |id| {
        let command = with_grid(|g| with_playlists(|p| p.add_all(g.tracks(), id.into())));
        if let Some(command) = command.flatten().flatten() {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_rename_playlist(move |id| rename_playlist(&w.unwrap(), id.into()));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_delete_playlist(move |id| {
        let app = w.unwrap();
        let id = id.into();
        let Some((name, folder)) = with_playlists(|p| (p.name(id), p.is_folder(id))) else {
            return;
        };
        // What a folder holds stays, so there is nothing to ask about.
        if folder {
            c.send(Command::DeleteNode(id));
            say(
                &app,
                format!("Deleted folder {name}, what was in it moved up"),
            );
            return;
        }
        let text = with_playlists(|p| p.delete_text(id)).unwrap_or_default();
        ask(
            &app,
            Question::Delete(id),
            &format!("Delete playlist {name}?"),
            &text,
            "Cancel",
            "Delete playlist",
        );
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_answered(move |choice| match (ASKED.take(), choice) {
        (Some(Question::Delete(id)), ACTION) => c.send(Command::DeleteNode(id)),
        (Some(Question::Add { playlist, all, .. }), ACTION) => {
            adding::send_add(&w.unwrap(), &c, playlist, all);
        }
        (
            Some(Question::Add {
                playlist, fresh, ..
            }),
            SAFE,
        ) => adding::send_add(&w.unwrap(), &c, playlist, fresh),
        _ => {}
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_playlist_play_pause(move || {
        if let Some(command) = with_playlists(|p| p.play_pause(&w.unwrap())).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_playlist_shuffle(move || {
        play_shuffled(&c, with_playlists(|p| p.play_all()).flatten());
    });
    let c = core.clone();
    app.on_playlist_renamed(move |id, name| {
        c.send(Command::RenameNode(id.into(), name.to_string()));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_playlist_play_track(move |row| {
        // A missing file cannot play: Enter shows its last known path instead.
        match with_playlists(|p| p.play_row(row as usize)).flatten() {
            Some(command) => c.send(command),
            None => w.unwrap().invoke_playlist_track_info(row),
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_playlist_add_track(move |row| {
        let entry = with_playlists(|p| p.entry(row as usize)).flatten();
        if let Some(track) = entry.and_then(|e| e.track) {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(vec![track]));
        }
    });
    let w = app.as_weak();
    app.on_playlist_track_info(move |row| {
        let Some(entry) = with_playlists(|p| p.entry(row as usize)).flatten() else {
            return;
        };
        let track = entry
            .track
            .and_then(|t| with_grid(|g| g.tracks().get(t).cloned()).flatten());
        show_info(&w.unwrap(), move || match track {
            Some(track) => info::track(&track),
            None => info::missing(&entry),
        });
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_playlist_remove(move |row| {
        if let Some((command, text)) = with_playlists(|p| p.remove(row as usize)).flatten() {
            c.send(command);
            let app = w.unwrap();
            say_undo(&app, text);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_message_do(move || {
        let app = w.unwrap();
        if app.get_message_action() == SHOW_MISSING {
            problems::open_tab(&app, problems::MISSING);
            clear_message(&app);
            return;
        }
        // Focus first: the strip goes with its message, and would take focus with it.
        app.invoke_focus_main();
        clear_message(&app);
        if let Some(command) = with_playlists(|p| p.undo()) {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_playlist_move(move |from, to| {
        let command = with_playlists(|p| p.move_track(from as usize, to as usize));
        if let Some(command) = command.flatten() {
            c.send(command);
        }
    });
    app.on_playlist_rows_shown(move |first, last| {
        let shown = (first >= 0).then_some((first as usize, last.max(0) as usize));
        with_grid(|g| with_playlists(|p| p.rows_shown(g, shown)));
    });
}

/// What the open question is about.
enum Question {
    Delete(i64),
    /// Some of the tracks are in the playlist already; `fresh` are those that are not.
    Add {
        playlist: i64,
        fresh: Vec<PathBuf>,
        all: Vec<PathBuf>,
    },
}

/// Answers to a question: its safe button and its action. Escape is neither.
const SAFE: i32 = 1;
const ACTION: i32 = 2;

thread_local! {
    static ASKED: Cell<Option<Question>> = const { Cell::new(None) };
}

fn ask(app: &AppWindow, about: Question, heading: &str, text: &str, safe: &str, action: &str) {
    ASKED.set(Some(about));
    app.set_confirm_heading(heading.into());
    app.set_confirm_text(text.into());
    app.set_confirm_safe(safe.into());
    app.set_confirm_action(action.into());
    app.invoke_ask();
}

/// Opens a playlist or folder with its name ready to be edited.
fn rename_playlist(app: &AppWindow, id: i64) {
    open(app, Page::Playlist(id));
    if NAV.with(|n| n.borrow().page == Page::Playlist(id)) {
        app.invoke_rename_shown();
    }
}

fn show_playlists(app: &AppWindow, nodes: Arc<Vec<Node>>) {
    let selected = app.get_tree_selected();
    if let Some(line) = with_playlists(|p| p.set_nodes(nodes, selected)) {
        app.invoke_tree_changed(line);
    }
    songs::playlists_changed(app);
    refresh_playlist_page(app);
    with_grid(|g| with_playlists(|p| with_home(|h| h.playlists_changed(app, g, p))));
    home::want_art();
    run_search_again(app);
    prune_history(app);
}

/// New playlists or a new track list while a playlist page is shown: its rows again, or the
/// Library when the playlist is gone.
fn refresh_playlist_page(app: &AppWindow) {
    if !NAV.with(|n| matches!(n.borrow().page, Page::Playlist(_))) {
        return;
    }
    match with_grid(|g| with_playlists(|p| p.refresh(app, g)))
        .flatten()
        .flatten()
    {
        Some(at) => app.invoke_playlist_rows_changed(at.line, at.take_focus),
        None => arrive(app, library_visit(app), false),
    }
}

/// Shows a new queue in the panel, or the same one after playback stopped or the history
/// changed. `stopped` is none when that is as it was.
fn show_queue_panel(app: &AppWindow, view: Option<Arc<QueueView>>, stopped: Option<bool>) {
    let started = std::time::Instant::now();
    let focus = with_grid(|g| with_queue(|q| q.set_queue(app, g, view, stopped)))
        .flatten()
        .flatten();
    let (now, next) = with_queue(|q| (q.now_playing(), q.next_up())).unwrap_or_default();
    with_grid(|g| with_now(|n| n.show(app, g, now, next)));
    if let Some((item, line)) = focus {
        app.invoke_queue_changed(item, line);
    }
    if std::env::var_os("CALANDO_QUEUE_STATS").is_some() {
        QUEUE_TIMES.with_borrow_mut(|t| t.push(started.elapsed()));
    }
}

fn queue_report() -> String {
    QUEUE_TIMES.with_borrow_mut(|t| {
        t.sort();
        let ms = |d: Option<&std::time::Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1000.0);
        format!(
            "queue: {} rebuilds, median {:.1} ms, slowest {:.1} ms",
            t.len(),
            ms(t.get(t.len() / 2)),
            ms(t.last())
        )
    })
}

fn open_card(app: &AppWindow, cards: Cards, pos: i32) {
    if let Some(key) = with_grid(|g| {
        g.album_at(cards, pos as usize)
            .map(|a| album::key_of(&g.albums()[a]))
    })
    .flatten()
    {
        open(app, Page::Album(key));
    }
}

fn card_info(app: &AppWindow, cards: Cards, pos: i32) {
    let found = with_grid(|g| {
        g.album_at(cards, pos as usize)
            .map(|a| (g.albums()[a].clone(), g.tracks().clone()))
    });
    if let Some(Some((album, tracks))) = found {
        show_info(app, move || info::album(&album, &tracks));
    }
}

/// The search field and the results page (docs/design.md sections 5 and 14).
fn connect_search(app: &AppWindow, core: &Rc<control::CoreHandle>) {
    let w = app.as_weak();
    app.on_search_edited(move |text| search_edited(&w.unwrap(), text.as_str()));
    let w = app.as_weak();
    app.on_search_escape(move || go_back(&w.unwrap()));
    let c = core.clone();
    app.on_search_remember(move || {
        if let Some(command) = with_search(Search::remember).flatten() {
            c.send(command);
        }
    });
    let w = app.as_weak();
    app.on_search_switch_tab(move |name| {
        let app = w.unwrap();
        let tab = search::tab_named(&name);
        if !NAV.with(|n| matches!(n.borrow().page, Page::Search(..))) {
            return;
        }
        NAV.with(|n| {
            if let Page::Search(_, t) = &mut n.borrow_mut().page {
                *t = tab;
            }
        });
        app.set_search_tab(search::tab_name(tab).into());
        show_search_cards(tab);
        listed::want_art();
        app.invoke_search_tab_changed();
    });
    let c = core.clone();
    app.on_search_play_row(move |row| {
        if let Some(command) = with_search(|s| s.play_row(row as usize)).flatten() {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_search_add_row(move |row| {
        if let Some(t) = with_search(|s| s.track_of(row as usize)).flatten() {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(vec![t]));
        }
    });
    let w = app.as_weak();
    app.on_search_row_info(move |row| {
        let track = with_search(|s| s.track_of(row as usize))
            .flatten()
            .and_then(|t| with_grid(|g| g.tracks().get(t).cloned()).flatten());
        if let Some(track) = track {
            show_info(&w.unwrap(), move || info::track(&track));
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_search_open_top(move || match with_search(|s| s.open_top()).flatten() {
        Some(Opened::Album(a)) => {
            if let Some(key) = with_grid(|g| album::key_of(&g.albums()[a])) {
                open(&w.unwrap(), Page::Album(key));
            }
        }
        Some(Opened::Artist(name)) => open(&w.unwrap(), Page::Artist(name)),
        Some(Opened::Playlist(id)) => open(&w.unwrap(), Page::Playlist(id)),
        Some(Opened::Play(command)) => c.send(command),
        None => {}
    });
    let c = core.clone();
    app.on_search_play_top(move || {
        if let Some(Opened::Artist(name)) = with_search(|s| s.open_top()).flatten() {
            if let Some(command) = listed::play(&name, Start::Whole) {
                c.send(command);
            }
            return;
        }
        let command = with_grid(|g| {
            with_playlists(|p| with_search(|s| s.play_top(g.albums(), g.tracks(), p)))
        });
        if let Some(command) = command.flatten().flatten().flatten() {
            c.send(command);
        }
    });
    let w = app.as_weak();
    app.on_search_open_card(move |pos| open_card(&w.unwrap(), Cards::Search, pos));
    let c = core.clone();
    app.on_search_play_card(move |pos| {
        if let Some(command) = with_grid(|g| g.play(Cards::Search, pos as usize)).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_search_shuffle_card(move |pos| {
        let command = with_grid(|g| g.play(Cards::Search, pos as usize)).flatten();
        play_shuffled(&c, command);
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_search_add_card(move |pos| {
        if let Some(command) = with_grid(|g| g.add_to_queue(Cards::Search, pos as usize)).flatten()
        {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_search_card_info(move |pos| card_info(&w.unwrap(), Cards::Search, pos));
    app.on_search_rows_shown(|first, last| {
        with_grid(|g| {
            with_search(|s| s.rows_shown(g, first.max(0) as usize, last.max(0) as usize))
        });
    });
    app.on_search_cards_shown(|first, last| {
        SEARCH_CARDS.set((first.max(0) as usize, last.max(0) as usize));
        if let Some(Page::Search(_, tab)) = NAV.with(|n| Some(n.borrow().page.clone())) {
            show_search_cards(tab);
        }
    });
    let w = app.as_weak();
    app.on_search_columns_changed(move |n| {
        with_grid(|g| g.set_columns(&w.unwrap(), Cards::Search, n.max(1) as usize));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_run_recent(move |text| {
        search_edited(&w.unwrap(), text.as_str());
        if let Some(command) = with_search(Search::remember).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_forget_recent(move |text| {
        with_search(Search::forget_remembered);
        c.send(Command::ForgetSearch(text.to_string()));
    });
    let c = core.clone();
    app.on_clear_recent(move || {
        with_search(Search::forget_remembered);
        c.send(Command::ClearSearches);
    });
}

thread_local! {
    /// The search grid's rows on screen, while its Albums tab shows.
    static SEARCH_CARDS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// The search's cards on screen: the Albums tab's rows, or the All tab's one row.
fn show_search_cards(tab: search::Tab) {
    let (first, last) = match tab {
        search::Tab::Albums => SEARCH_CARDS.get(),
        _ => (0, 0),
    };
    with_grid(|g| g.rows_shown(Cards::Search, first, last));
}

/// Typing opens the results as one history entry and updates it on every key; a field emptied
/// by typing goes back, as Escape does, leaving focus in the field.
fn search_edited(app: &AppWindow, text: &str) {
    let on_results = NAV.with(|n| matches!(n.borrow().page, Page::Search(..)));
    if text.trim().is_empty() {
        if on_results {
            go_back(app);
        }
        return;
    }
    if !on_results {
        open(app, Page::Search(text.to_string(), search::Tab::All));
        return;
    }
    NAV.with(|n| {
        if let Page::Search(t, _) = &mut n.borrow_mut().page {
            *t = text.to_string();
        }
    });
    let fresh = run_search(app, text);
    app.invoke_search_results_changed(fresh);
}

/// Searches; gives whether the text is new.
fn run_search(app: &AppWindow, text: &str) -> bool {
    let fresh = with_grid(|g| {
        with_playlists(|p| with_listed(|l| with_search(|s| s.run(app, g, p, l, text))))
    });
    listed::want_art();
    give_memory_back_soon();
    fresh.flatten().flatten().flatten().unwrap_or(true)
}

/// The results on screen, after the tracks or playlists changed.
fn run_search_again(app: &AppWindow) {
    if let Page::Search(text, tab) = NAV.with(|n| n.borrow().page.clone()) {
        let fresh = run_search(app, &text);
        app.invoke_search_results_changed(fresh);
        show_search_cards(tab);
    }
}

/// Back, as the Back button; with no page before, the Library.
fn go_back(app: &AppWindow) {
    let leaving = leaving(app);
    let to = NAV.with(|n| n.borrow_mut().history.back(leaving));
    match to {
        Some(to) => arrive(app, to, false),
        None => arrive(app, library_visit(app), false),
    }
}

/// The Tracks tab is about to show: its rows are made if they are not yet, keeping the
/// selected track.
fn show_list(app: &AppWindow) {
    if let Some(select) = with_grid(|g| with_list(|l| l.show(g))).flatten().flatten() {
        app.invoke_list_rows_changed(false, select);
    }
}

/// The Artists tab is about to show: its cards are made if they are not yet, and the plays
/// counted, as its Play starts with the top tracks.
fn show_artists(app: &AppWindow) {
    with_grid(|g| with_listed(|l| l.show(app, g)));
    app.invoke_artist_count();
}

/// The focus item and scroll position a Library tab keeps.
fn tab_state(app: &AppWindow, tab: Tab) -> (i32, f32) {
    match tab {
        Tab::Albums => (app.get_grid_focus(), app.get_grid_scroll()),
        Tab::Artists => (app.get_listed_focus(), app.get_listed_scroll()),
        Tab::Tracks => (app.get_list_focus(), app.get_list_scroll()),
    }
}

fn with_album<R>(f: impl FnOnce(&mut AlbumPage) -> R) -> Option<R> {
    ALBUM.with(|a| a.borrow_mut().as_mut().map(f))
}

/// The page shown, with its focus item and scroll position, for the history.
fn leaving(app: &AppWindow) -> Visit<Page> {
    let page = NAV.with(|n| n.borrow().page.clone());
    let (focus, scroll) = match page {
        Page::Library(tab) => tab_state(app, tab),
        Page::Album(_) => (app.get_album_focus(), app.get_album_scroll()),
        Page::Artist(_) => (app.get_artist_focus(), app.get_artist_scroll()),
        Page::Search(..) => (app.get_search_focus(), app.get_search_scroll()),
        Page::Playlist(_) if app.get_page() == "folder" => {
            (app.get_folder_focus(), app.get_folder_scroll())
        }
        Page::Playlist(_) => (app.get_playlist_focus(), app.get_playlist_scroll()),
        Page::Problems(..) => (app.get_problems_focus(), app.get_problems_scroll()),
        Page::Home(_) => (app.get_home_focus(), app.get_home_scroll()),
        Page::All(..) => (app.get_all_focus(), app.get_all_scroll()),
    };
    let page = match page {
        Page::Problems(tab, _) => {
            let focused = with_problems(|p| p.problem(focus)).flatten();
            Page::Problems(tab, focused.map(Box::new))
        }
        Page::Home(_) => Page::Home(home::held(focus, None).map(Box::new)),
        Page::All(listing, _) => Page::All(listing, home::held(focus, Some(listing)).map(Box::new)),
        page => page,
    };
    Visit {
        page,
        focus,
        scroll,
    }
}

/// Opens a page, as a card or the sidebar does; the page shown goes into the history.
fn open(app: &AppWindow, page: Page) {
    if NAV.with(|n| n.borrow().page == page) {
        return;
    }
    if let Page::Album(key) = &page
        && with_grid(|g| album::find(g, key)).flatten().is_none()
    {
        return;
    }
    if let Page::Artist(name) = &page
        && with_grid(|g| artist::find(g, name)).flatten().is_none()
    {
        return;
    }
    if let Page::Playlist(id) = page
        && with_playlists(|p| p.has(id)) != Some(true)
    {
        return;
    }
    let leaving = leaving(app);
    NAV.with(|n| n.borrow_mut().history.open(leaving));
    let (focus, scroll) = match page {
        // The Library's tabs keep their own focus item and scroll position.
        Page::Library(tab) => tab_state(app, tab),
        Page::Home(_)
        | Page::All(..)
        | Page::Album(_)
        | Page::Artist(_)
        | Page::Search(..)
        | Page::Playlist(_)
        | Page::Problems(..) => (0, 0.0),
    };
    arrive(
        app,
        Visit {
            page,
            focus,
            scroll,
        },
        true,
    );
}

/// Shows the page of a visit. An album, artist or playlist no longer in the library shows the Library
/// instead.
fn arrive(app: &AppWindow, to: Visit<Page>, fresh: bool) {
    let mut to = to;
    if let Page::Album(key) = &to.page {
        let shown =
            with_grid(|g| album::find(g, key).map(|a| with_album(|page| page.show(app, g, a))))
                .flatten();
        if shown.is_none() {
            to = library_visit(app);
        }
    }
    if let Page::Artist(name) = &to.page
        && with_grid(|g| with_artist(|a| a.open(app, g, name))).flatten() != Some(true)
    {
        to = library_visit(app);
    }
    if let Page::Playlist(id) = to.page
        && with_grid(|g| with_playlists(|p| p.show(app, g, id))).flatten() != Some(true)
    {
        to = library_visit(app);
    }
    // The field always matches the page: leaving the results clears it, coming back puts
    // their text in it (docs/design.md section 14).
    let name = match &to.page.clone() {
        Page::Search(text, tab) => {
            if app.get_search_text().as_str() != text {
                app.set_search_text(text.as_str().into());
            }
            app.set_search_tab(search::tab_name(*tab).into());
            let fresh = run_search(app, text);
            app.invoke_search_results_changed(fresh);
            show_search_cards(*tab);
            app.invoke_artist_count();
            "search"
        }
        page => {
            if !app.get_search_text().is_empty() {
                app.set_search_text("".into());
            }
            with_grid(|g| {
                g.hide(Cards::Search);
                with_search(|s| s.hide(g));
                with_playlists(|p| p.hide_found(g));
            });
            match page {
                Page::Library(Tab::Tracks) => {
                    show_list(app);
                    "tracks"
                }
                Page::Library(Tab::Artists) => {
                    show_artists(app);
                    "artists"
                }
                Page::Album(_) => "album",
                Page::Artist(_) => "artist",
                Page::Playlist(id) if with_playlists(|p| p.is_folder(*id)) == Some(true) => {
                    "folder"
                }
                Page::Playlist(_) => "playlist",
                Page::Problems(tab, focused) => {
                    let shown = with_problems(|p| p.open(app, *tab)).unwrap_or_default();
                    let row = (focused.as_ref())
                        .and_then(|problem| with_problems(|p| p.row_of(problem)).flatten());
                    to.focus = row.map_or(to.focus, |row| row as i32);
                    to.page = Page::Problems(shown, None);
                    "problems"
                }
                Page::Home(held) => {
                    to.focus =
                        home::opening(app, None, held.as_deref(), to.focus).unwrap_or(to.focus);
                    to.page = Page::Home(None);
                    "home"
                }
                Page::All(listing, held) => {
                    let place = home::opening(app, Some(*listing), held.as_deref(), to.focus);
                    to.focus = place.unwrap_or(to.focus);
                    to.page = Page::All(*listing, None);
                    "all"
                }
                _ => "library",
            }
        }
    };
    app.invoke_show_page(name.into(), to.focus, to.scroll, fresh);
    if !matches!(to.page, Page::Problems(..)) {
        with_problems(Problems::close);
    }
    INFO_ASKED.set(INFO_ASKED.get() + 1);
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.page = to.page;
        update_history_buttons(app, &n.history);
    });
    listed::want_art();
    home::want_art();
    give_memory_back_soon();
}

/// The Library on the tab it shows, as it was left.
fn library_visit(app: &AppWindow) -> Visit<Page> {
    let tab = tab_named(&app.get_library_tab());
    let (focus, scroll) = tab_state(app, tab);
    Visit {
        page: Page::Library(tab),
        focus,
        scroll,
    }
}

/// The Shuffle buttons turn shuffle on and leave it on (docs/design.md section 14).
fn play_shuffled(core: &control::CoreHandle, play: Option<Command>) {
    if let Some(mut command) = play {
        if let Command::PlayAlbum { start, .. } | Command::PlayPlaylist { start, .. } = &mut command
        {
            *start = Start::Shuffled;
        }
        core.send(command);
    }
}

/// Shows a message in the status strip for a while. Undo is promised for its whole time, so a
/// message that comes meanwhile waits for it.
fn say(app: &AppWindow, message: String) {
    say_with(app, message, "");
}

/// Shows a message with a button.
fn say_with(app: &AppWindow, message: String, action: &'static str) {
    if !app.get_message().is_empty() && app.get_message_action() == UNDO {
        LATER.set(Some((message, action)));
        return;
    }
    app.set_message(message.into());
    app.set_message_action(action.into());
    start_message_timer(app.as_weak());
}

/// Shows what was removed, with Undo, in place of an older Undo.
fn say_undo(app: &AppWindow, message: String) {
    app.set_message_action("".into());
    say_with(app, message, UNDO);
}

/// The buttons a message can have.
const UNDO: &str = "Undo";
const SHOW_MISSING: &str = "Show missing files";

fn clear_message(app: &AppWindow) {
    MESSAGE_TIMER.with(Timer::stop);
    app.set_message("".into());
    app.set_message_action("".into());
    if let Some((message, action)) = LATER.take() {
        say_with(app, message, action);
    }
}

/// Sends Add to queue and confirms it in the status strip (docs/design.md section 14).
fn add_to_queue(app: &AppWindow, core: &control::CoreHandle, command: Command) {
    if let Command::AddToQueue(tracks) = &command {
        let text = match tracks.len() {
            1 => "Added 1 track to queue".to_string(),
            n => format!("Added {} tracks to queue", thousands(n)),
        };
        say(app, text);
    }
    core.send(command);
}

/// A dialog, a question or the "Add songs" window blocks the window.
fn dialog_shown(app: &AppWindow) -> bool {
    app.get_dialog_open() || app.get_confirm_open() || app.global::<Songs>().get_open()
}

/// Reads the dialog's details on a thread of its own, as they open files, then shows it.
/// Reading many files can take a while: a dialog whose answer comes after another request, a
/// page change or focus leaving the main area is dropped.
fn show_info(app: &AppWindow, read: impl FnOnce() -> info::Info + Send + 'static) {
    let asked = INFO_ASKED.get() + 1;
    INFO_ASKED.set(asked);
    let w = app.as_weak();
    std::thread::spawn(move || {
        let info = read();
        let _ = w.upgrade_in_event_loop(move |app| {
            if dialog_shown(&app) || INFO_ASKED.get() != asked || !app.get_main_focused() {
                return;
            }
            app.set_dialog_heading(info.heading.into());
            let fields: Vec<Field> = info
                .fields
                .into_iter()
                .map(|(label, value)| Field {
                    label: label.into(),
                    value: value.into(),
                })
                .collect();
            app.set_dialog_fields(ModelRc::from(Rc::new(VecModel::from(fields))));
            app.set_dialog_path(info.path.into());
            app.set_dialog_open(true);
        });
    });
}

/// How long a status strip message stays (docs/design.md section 14).
const MESSAGE_TIME: Duration = Duration::from_secs(10);

thread_local! {
    static MESSAGE_TIMER: Timer = Timer::default();
    /// The newest message waiting for Undo to go.
    static LATER: Cell<Option<(String, &'static str)>> = const { Cell::new(None) };
    static STRIP_HOVERED: Cell<bool> = const { Cell::new(false) };
    /// Counts info dialog requests and page changes, so a late answer is known.
    static INFO_ASKED: Cell<u64> = const { Cell::new(0) };
}

/// Clears the message after [`MESSAGE_TIME`]; a new start replaces the countdown. Hovering the
/// strip holds the message.
fn start_message_timer(window: Weak<AppWindow>) {
    if STRIP_HOVERED.get() {
        return;
    }
    MESSAGE_TIMER.with(|timer| {
        timer.start(TimerMode::SingleShot, MESSAGE_TIME, move || {
            if let Some(app) = window.upgrade() {
                clear_message(&app);
            }
        })
    });
}

/// A new track list: the next search builds its index again, and results on screen are searched
/// again with the same text.
fn refresh_search(app: &AppWindow) {
    with_search(|s| s.stale(app));
    if NAV.with(|n| matches!(n.borrow().page, Page::Search(..))) {
        run_search_again(app);
    } else {
        with_grid(|g| g.set_search(app, Vec::new()));
    }
    songs::tracks_changed(app);
}

/// A new track list while an album page is shown: its rows again, or the Library when the
/// album is gone.
fn refresh_album_page(app: &AppWindow) {
    if !NAV.with(|n| matches!(n.borrow().page, Page::Album(_))) {
        return;
    }
    let found = with_grid(|g| with_album(|a| a.refresh(app, g))).flatten();
    if found != Some(true) {
        arrive(app, library_visit(app), false);
    }
}

/// The same for an artist's page.
fn refresh_artist_page(app: &AppWindow) {
    let shown = NAV.with(|n| matches!(n.borrow().page, Page::Artist(_)));
    let found = with_grid(|g| with_artist(|a| a.refresh(app, g, shown))).flatten();
    if shown && found != Some(true) {
        arrive(app, library_visit(app), false);
    }
}

/// Visits to albums, artists and playlists that are gone go from the history.
fn prune_history(app: &AppWindow) {
    with_grid(|g| {
        NAV.with(|n| {
            let mut n = n.borrow_mut();
            let current = n.page.clone();
            let mut artists = HashMap::new();
            n.history.retain(&current, |p| match p {
                Page::Home(_)
                | Page::All(..)
                | Page::Library(_)
                | Page::Search(..)
                | Page::Problems(..) => true,
                Page::Album(key) => album::find(g, key).is_some(),
                Page::Artist(name) => *(artists.entry(name.clone()))
                    .or_insert_with(|| artist::find(g, name).is_some()),
                Page::Playlist(id) => with_playlists(|p| p.has(*id)) == Some(true),
            });
            update_history_buttons(app, &n.history);
        })
    });
}

fn update_history_buttons(app: &AppWindow, history: &History<Page>) {
    app.set_can_back(history.can_back());
    app.set_can_forward(history.can_forward());
}

/// Waits on the core's events on a thread of its own and hands each one to the window thread,
/// so nothing runs while no event arrives.
fn forward_events(
    events: Receiver<Event>,
    window: Weak<AppWindow>,
    photo_tracks: listed::PhotoTracks,
) {
    std::thread::spawn(move || {
        let mut tracks: Arc<Vec<Track>> = Arc::new(Vec::new());
        let mut current: Option<usize> = None;
        let mut stopped = false;
        for event in events {
            let update: Box<dyn FnOnce(AppWindow) + Send> = match event {
                Event::ScanProgress(p) => Box::new(move |app| {
                    let (done, total) = (thousands(p.done), thousands(p.total));
                    let failed = match p.failed {
                        0 => String::new(),
                        n => format!("   {}", failed_text(n)),
                    };
                    with_problems(|p| p.scanning(&app));
                    app.set_status(format!("Scanning {done} / {total}{failed}").into());
                    app.set_status_spoken(format!("Scanning, {done} of {total} files").into());
                    app.set_progress(match p.total {
                        0 => 0.0,
                        total => p.done as f32 / total as f32,
                    });
                }),
                // The status strip shows only while a scan runs or when the last one had failed
                // files (docs/design.md section 1).
                Event::ScanFinished { .. } => Box::new(move |app| {
                    app.set_status_spoken("".into());
                    app.set_progress(-1.0);
                    with_problems(|p| p.scanned(&app));
                    with_home(|h| h.scanned(&app));
                    give_memory_back_soon();
                }),
                Event::TrackListChanged(list) => {
                    // The playing track under its new number, which TrackChanged confirms: with
                    // none in between, the bottom bar's links would go and lose their focus.
                    let playing = current.and_then(|n| tracks.get(n));
                    let playing = playing.and_then(|t| list.iter().position(|l| l.path == t.path));
                    let playing = playing.map_or(-1, |n| n as i32);
                    tracks = list.clone();
                    // Before the window has it, so that no photo looked for by the older list is
                    // taken as missing.
                    *photo_tracks.lock().expect("photo tracks") = list.clone();
                    current = None;
                    Box::new(move |app| {
                        with_queue(|q| q.renumber_history(&list));
                        app.set_current(playing);
                        let shows =
                            |tab: &str| app.get_page() == "library" && app.get_library_tab() == tab;
                        let (shown, artists_shown) = (shows("Tracks"), shows("Artists"));
                        let selected = app.get_list_selected().max(0) as usize;
                        let kept = with_grid(|g| with_home(|h| h.keep(g))).flatten();
                        let select = with_grid(|g| {
                            g.set_tracks(&app, list.clone());
                            g.set_playing(&app, None);
                            with_list(|l| l.set_tracks(list, g, selected, shown))
                        })
                        .flatten()
                        .flatten();
                        if let Some(select) = select {
                            app.invoke_list_rows_changed(false, select);
                        }
                        with_grid(|g| with_listed(|l| l.set_tracks(&app, g, artists_shown)));
                        listed::want_art();
                        if let Some(kept) = kept {
                            with_grid(|g| {
                                with_playlists(|p| {
                                    with_home(|h| h.renumber(&app, g, p, kept));
                                })
                            });
                            home::want_art();
                        }
                        with_album(|a| a.set_current(&app, None));
                        with_grid(|g| with_artist(|a| a.set_current(&app, g, None)));
                        refresh_search(&app);
                        with_playlists(|p| p.set_current(&app, None));
                        refresh_playlist_page(&app);
                        refresh_album_page(&app);
                        refresh_artist_page(&app);
                        prune_history(&app);
                    })
                }
                Event::TrackChanged(number) => {
                    let Some(track) = tracks.get(number) else {
                        continue;
                    };
                    let length = track.length;
                    current = Some(number);
                    stopped = false;
                    let title = track.title.clone();
                    let artist = track.artists.join(", ");
                    let album = track.album.clone().unwrap_or_default();
                    let artist_link = !control::artists_of_track(track).is_empty();
                    let window_title = window_title(track);
                    Box::new(move |app| {
                        app.set_current(number as i32);
                        with_grid(|g| g.set_playing(&app, Some(number)));
                        with_list(|l| l.set_playing(Some(number)));
                        with_album(|a| a.set_current(&app, Some(number)));
                        with_grid(|g| with_artist(|a| a.set_current(&app, g, Some(number))));
                        with_playlists(|p| p.set_current(&app, Some(number)));
                        play_on_home(Some(number));
                        with_grid(|g| with_search(|s| s.set_playing(&app, g, Some(number))));
                        if app.get_playing() {
                            app.set_window_title(window_title.into());
                        }
                        app.set_track_title(title.into());
                        app.set_track_artist(artist.into());
                        app.set_track_album(album.into());
                        app.set_track_artist_link(artist_link);
                        let on_album = with_grid(|g| g.album_of(number).is_some());
                        app.set_track_album_link(on_album == Some(true));
                        app.set_length(length.as_secs_f32());
                        app.set_position(0.0);
                    })
                }
                Event::ProblemsChanged(list) => Box::new(move |app| problems::changed(&app, list)),
                Event::QueueChanged(queue) => Box::new(move |app| {
                    show_queue(&app, &queue, stopped);
                    let (artist, list) = match queue.next_from_artist {
                        true => (queue.next_from_name.as_str(), ""),
                        false => ("", queue.next_from_name.as_str()),
                    };
                    with_playlists(|p| p.set_playing_from(&app, list));
                    with_grid(|g| with_playlists(|p| with_home(|h| h.set_playlist(g, p))));
                    with_album(|a| a.set_playing_from(&app, list));
                    with_artist(|a| a.set_playing_from(&app, artist));
                    let plays = queue.playing.filter(|_| !stopped && !artist.is_empty());
                    let plays = plays.is_some_and(|track| listed::is_on_page(artist, track));
                    set_playing_artist(&app, plays.then_some(artist));
                    show_queue_panel(&app, Some(queue), Some(stopped));
                }),
                Event::HistoryChanged(played) => Box::new(move |app| {
                    with_queue(|q| q.set_history(played));
                    show_queue_panel(&app, None, None);
                }),
                Event::PlaysCounted(span, counts) => Box::new(move |app| {
                    let home_counts = counts.clone();
                    with_grid(|g| with_artist(|a| a.counted(&app, g, span, counts)));
                    artist::want_art(&app);
                    with_grid(|g| with_home(|h| h.counted(&app, g, span, &home_counts)));
                    home::want_art();
                }),
                Event::RecentPlaysFound(recent) => Box::new(move |app| {
                    with_grid(|g| {
                        with_playlists(|p| with_home(|h| h.recent_found(&app, g, p, &recent)))
                    });
                    home::want_art();
                }),
                Event::HomePageChanged(choices) => Box::new(move |app| {
                    with_home(|h| h.set_choices(&app, choices));
                }),
                Event::ArtistPageChanged(choices) => Box::new(move |app| {
                    with_grid(|g| with_artist(|a| a.set_choices(&app, g, choices)));
                    artist::want_art(&app);
                }),
                Event::VolumeChanged { volume, muted } => Box::new(move |app| {
                    app.set_volume(volume.into());
                    app.set_muted(muted);
                }),
                Event::ThumbnailsReady(hashes) => Box::new(move |_| {
                    with_grid(|g| g.thumbnails_ready(&hashes));
                }),
                Event::PlaylistsChanged(nodes) => Box::new(move |app| show_playlists(&app, nodes)),
                Event::PlaylistMade(id) => Box::new(move |app| {
                    // Made late, while a dialog is open: it is in the tree, and focus stays.
                    if !dialog_shown(&app) {
                        rename_playlist(&app, id);
                    }
                }),
                Event::PlaylistsImported { made, failed } => Box::new(move |app| {
                    if let Some(last) = made.last()
                        && !dialog_shown(&app)
                    {
                        open(&app, Page::Playlist(last.id));
                    }
                    for why in &failed {
                        eprintln!("calando: {why}");
                    }
                    let missing = made.iter().any(|i| i.missing > 0);
                    let action = if missing { SHOW_MISSING } else { "" };
                    say_with(&app, files::imported_text(&made, &failed), action);
                }),
                Event::PlaylistExported { name, tracks } => Box::new(move |app| {
                    say(&app, files::exported_text(&name, tracks));
                }),
                Event::RecentSearches(list) => Box::new(move |app| {
                    let items: Vec<slint::SharedString> =
                        list.iter().map(|s| s.as_str().into()).collect();
                    app.set_recent_searches(ModelRc::from(Rc::new(VecModel::from(items))));
                }),
                Event::Playing => {
                    let window_title = match current.and_then(|n| tracks.get(n)) {
                        Some(track) => window_title(track),
                        None => "Calando".to_string(),
                    };
                    Box::new(move |app| {
                        app.set_playing(true);
                        app.set_window_title(window_title.into());
                    })
                }
                Event::Paused => Box::new(|app| {
                    app.set_playing(false);
                    app.set_window_title("Calando".into());
                }),
                Event::Stopped => {
                    current = None;
                    stopped = true;
                    Box::new(|app| {
                        app.set_playing(false);
                        app.set_window_title("Calando".into());
                        app.set_current(-1);
                        with_grid(|g| g.set_playing(&app, None));
                        with_album(|a| a.set_current(&app, None));
                        with_grid(|g| with_artist(|a| a.set_current(&app, g, None)));
                        with_playlists(|p| p.set_current(&app, None));
                        play_on_home(None);
                        with_list(|l| l.set_playing(None));
                        with_grid(|g| with_search(|s| s.set_playing(&app, g, None)));
                        set_playing_artist(&app, None);
                        app.set_position(0.0);
                        app.set_length(0.0);
                        app.set_can_play(false);
                        app.set_can_previous(false);
                        app.set_can_next(false);
                        show_queue_panel(&app, None, Some(true));
                    })
                }
                Event::Position(position) => {
                    Box::new(move |app| app.set_position(position.as_secs_f32()))
                }
                // Skipped files and other messages show in the status strip for 10 seconds.
                Event::Error(message) => Box::new(move |app| {
                    eprintln!("calando: {message}");
                    say(&app, message);
                }),
            };
            if window.upgrade_in_event_loop(update).is_err() {
                return;
            }
        }
    });
}

/// "Take On Me - a-ha - Calando" (docs/design.md section 14).
fn window_title(track: &Track) -> String {
    if track.artists.is_empty() {
        format!("{} - Calando", track.title)
    } else {
        format!("{} - {} - Calando", track.title, track.artists.join(", "))
    }
}

/// The artist whose page the queue plays from: their cards are marked.
fn set_playing_artist(app: &AppWindow, name: Option<&str>) {
    with_listed(|l| l.set_playing(name));
    with_grid(|g| with_search(|s| s.set_playing_artist(app, g, name)));
}

/// Marks what plays on Home, by its track list number.
fn play_on_home(track: Option<usize>) {
    with_grid(|g| with_playlists(|p| with_home(|h| h.set_current(g, p, track))));
}

/// Previous, Play and Next are disabled with an empty queue; Next also at the end of the queue
/// (docs/design.md section 14).
/// With nothing playing, Play and Next start the tracks waiting in the queue.
fn show_queue(app: &AppWindow, queue: &QueueView, stopped: bool) {
    let has_current = !stopped && queue.playing.is_some();
    let more = !queue.next_in_queue.is_empty() || !queue.next_from.is_empty();
    app.set_can_play(has_current || more);
    app.set_can_previous(has_current);
    app.set_can_next(more || (has_current && queue.next_up.is_some()));
    app.set_repeat(repeat_name(queue.repeat).into());
    app.set_shuffle(queue.shuffle);
}

fn repeat_name(repeat: Repeat) -> &'static str {
    match repeat {
        Repeat::Off => "off",
        Repeat::All => "all",
        Repeat::One => "one",
    }
}

fn failed_text(failed: usize) -> String {
    match failed {
        1 => "1 file failed".to_string(),
        n => format!("{} files failed", thousands(n)),
    }
}

/// "20,000"
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::thousands;

    #[test]
    fn thousands_get_commas() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(4210), "4,210");
        assert_eq!(thousands(20000), "20,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }
}
