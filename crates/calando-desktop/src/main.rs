mod album;
mod art;
mod grid;
mod history;
mod info;
mod list;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use calando_core::Track;
use calando_core::config::{self, Env};
use calando_core::control::{self, Command, Event, QueueView, Repeat};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel, Weak};

slint::slint! {
    #[edition = "1.19"]
    export { AppWindow, Input, Card, GridRow, TrackRow, ListRow, Field } from "src/ui.slint";
}

use album::{AlbumKey, AlbumPage};
use grid::Grid;
use history::{History, Visit};
use list::TrackList;

/// The pages of the main area.
#[derive(Debug, Clone, PartialEq)]
enum Page {
    Library(Tab),
    Album(AlbumKey),
}

/// The Library's tabs; each keeps its own focus item and scroll position.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Tab {
    Albums,
    Tracks,
}

fn tab_named(name: &str) -> Tab {
    if name == "Tracks" {
        Tab::Tracks
    } else {
        Tab::Albums
    }
}

fn main() -> Result<(), slint::PlatformError> {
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
    let w = app.as_weak();
    let loader = art::Loader::start(env.art_cache(), move |hash, loaded| {
        let _ = w.upgrade_in_event_loop(move |app| {
            with_grid(|g| g.art_loaded(&app, hash, loaded));
        });
    });
    GRID.with(|g| *g.borrow_mut() = Some(Grid::new(&app, loader)));
    ALBUM.with(|a| *a.borrow_mut() = Some(AlbumPage::new(&app)));
    LIST.with(|l| *l.borrow_mut() = Some(TrackList::new(&app)));
    let (core, events) = control::start(config, env.library_database(), env.art_cache());
    let core = Rc::new(core);
    forward_events(events, app.as_weak());

    let c = core.clone();
    app.on_play_album(move |pos| {
        if let Some(command) = with_grid(|g| g.play(pos as usize)).flatten() {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_add_album(move |pos| {
        if let Some(command) = with_grid(|g| g.add_to_queue(pos as usize)).flatten() {
            add_to_queue(&w.unwrap(), &c, command);
        }
    });
    let w = app.as_weak();
    app.on_open_album(move |pos| {
        let app = w.unwrap();
        if let Some(key) = with_grid(|g| {
            g.album_at(pos as usize)
                .map(|a| album::key_of(&g.albums()[a]))
        })
        .flatten()
        {
            open(&app, Page::Album(key));
        }
    });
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
        }
        INFO_ASKED.set(INFO_ASKED.get() + 1);
        NAV.with(|n| n.borrow_mut().page = Page::Library(tab));
    });
    let w = app.as_weak();
    app.on_set_list_sort(move |name| {
        if let Some(sort) = list::sort_from_name(&name) {
            let app = w.unwrap();
            with_grid(|g| with_list(|l| l.set_sort(&app, g.albums(), sort)));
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
    app.on_card_info(move |pos| {
        let found = with_grid(|g| {
            g.album_at(pos as usize)
                .map(|a| (g.albums()[a].clone(), g.tracks().clone()))
        });
        if let Some(Some((album, tracks))) = found {
            show_info(&w.unwrap(), move || info::album(&album, &tracks));
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_album_play_pause(move || {
        if let Some(command) = with_album(|a| a.play_pause(&w.unwrap())).flatten() {
            c.send(command);
        }
    });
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
        with_grid(|g| g.rows_shown(first.max(0) as usize, last.max(0) as usize));
    });
    let w = app.as_weak();
    app.on_columns_changed(move |n| {
        with_grid(|g| g.set_columns(&w.unwrap(), n.max(1) as usize));
    });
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
    let c = core.clone();
    app.on_set_volume(move |volume| c.send(Command::SetVolume(volume.clamp(0, 100) as u8)));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_toggle_mute(move || c.send(Command::SetMute(!w.unwrap().get_muted())));
    let w = app.as_weak();
    app.on_close_message(move || {
        MESSAGE_TIMER.with(Timer::stop);
        w.unwrap().set_message("".into());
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
    result
}

thread_local! {
    static GRID: RefCell<Option<Grid>> = const { RefCell::new(None) };
    static ALBUM: RefCell<Option<AlbumPage>> = const { RefCell::new(None) };
    static LIST: RefCell<Option<TrackList>> = const { RefCell::new(None) };
    static NAV: RefCell<Nav> = RefCell::new(Nav { history: History::default(), page: Page::Library(Tab::Albums) });
}

struct Nav {
    history: History<Page>,
    page: Page,
}

fn with_grid<R>(f: impl FnOnce(&mut Grid) -> R) -> Option<R> {
    GRID.with(|g| g.borrow_mut().as_mut().map(f))
}

fn with_list<R>(f: impl FnOnce(&mut TrackList) -> R) -> Option<R> {
    LIST.with(|l| l.borrow_mut().as_mut().map(f))
}

/// The Tracks tab is about to show: its rows are made if they are not yet, keeping the
/// selected track.
fn show_list(app: &AppWindow) {
    if let Some(select) = with_grid(|g| with_list(|l| l.show(g.albums())))
        .flatten()
        .flatten()
    {
        app.invoke_list_rows_changed(false, select);
    }
}

/// The focus item and scroll position a Library tab keeps.
fn tab_state(app: &AppWindow, tab: Tab) -> (i32, f32) {
    match tab {
        Tab::Albums => (app.get_grid_focus(), app.get_grid_scroll()),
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
    let leaving = leaving(app);
    NAV.with(|n| n.borrow_mut().history.open(leaving));
    let (focus, scroll) = match page {
        // The Library's tabs keep their own focus item and scroll position.
        Page::Library(tab) => tab_state(app, tab),
        Page::Album(_) => (-1, 0.0),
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

/// Shows the page of a visit. An album no longer in the library shows the Library instead.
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
    let name = match to.page {
        Page::Library(Tab::Albums) => "library",
        Page::Library(Tab::Tracks) => {
            show_list(app);
            "tracks"
        }
        Page::Album(_) => "album",
    };
    app.invoke_show_page(name.into(), to.focus, to.scroll, fresh);
    INFO_ASKED.set(INFO_ASKED.get() + 1);
    NAV.with(|n| {
        let mut n = n.borrow_mut();
        n.page = to.page;
        update_history_buttons(app, &n.history);
    });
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

/// Sends Add to queue and confirms it in the status strip (docs/design.md section 14).
fn add_to_queue(app: &AppWindow, core: &control::CoreHandle, command: Command) {
    if let Command::AddToQueue(tracks) = &command {
        let text = match tracks.len() {
            1 => "Added 1 track to queue".to_string(),
            n => format!("Added {} tracks to queue", thousands(n)),
        };
        app.set_message(text.into());
        start_message_timer(app.as_weak());
    }
    core.send(command);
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
            if app.get_dialog_open() || INFO_ASKED.get() != asked || !app.get_main_focused() {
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
                app.set_message("".into());
            }
        })
    });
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

/// Visits to albums no longer in the library go from the history.
fn prune_history(app: &AppWindow) {
    with_grid(|g| {
        NAV.with(|n| {
            let mut n = n.borrow_mut();
            let current = n.page.clone();
            n.history.retain(&current, |p| match p {
                Page::Library(_) => true,
                Page::Album(key) => album::find(g, key).is_some(),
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
fn forward_events(events: Receiver<Event>, window: Weak<AppWindow>) {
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
                    app.set_status(format!("Scanning {done} / {total}{failed}").into());
                    app.set_status_spoken(format!("Scanning, {done} of {total} files").into());
                    app.set_progress(match p.total {
                        0 => 0.0,
                        total => p.done as f32 / total as f32,
                    });
                }),
                // The status strip shows only while a scan runs or when the last one had failed
                // files (docs/design.md section 1).
                Event::ScanFinished { failed, .. } => Box::new(move |app| {
                    let status = match failed {
                        0 => String::new(),
                        n => failed_text(n),
                    };
                    app.set_status(status.into());
                    app.set_status_spoken("".into());
                    app.set_progress(-1.0);
                }),
                Event::TrackListChanged(list) => {
                    tracks = list.clone();
                    current = None;
                    Box::new(move |app| {
                        app.set_current(-1);
                        let shown =
                            app.get_page() == "library" && app.get_library_tab() == "Tracks";
                        let selected = app.get_list_selected().max(0) as usize;
                        let select = with_grid(|g| {
                            g.set_tracks(&app, list.clone());
                            g.set_playing(&app, None);
                            with_list(|l| l.set_tracks(list, g.albums(), selected, shown))
                        })
                        .flatten()
                        .flatten();
                        if let Some(select) = select {
                            app.invoke_list_rows_changed(false, select);
                        }
                        with_album(|a| a.set_current(&app, None));
                        refresh_album_page(&app);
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
                    let window_title = window_title(track);
                    Box::new(move |app| {
                        app.set_current(number as i32);
                        with_grid(|g| g.set_playing(&app, Some(number)));
                        with_list(|l| l.set_playing(Some(number)));
                        with_album(|a| a.set_current(&app, Some(number)));
                        if app.get_playing() {
                            app.set_window_title(window_title.into());
                        }
                        app.set_track_title(title.into());
                        app.set_track_artist(artist.into());
                        app.set_track_album(album.into());
                        app.set_length(length.as_secs_f32());
                        app.set_position(0.0);
                    })
                }
                // The problems view comes in milestone 5; the sidebar shows the count.
                Event::ProblemsChanged(problems) => {
                    let count = problems.iter().filter(|p| !p.ignored).count();
                    Box::new(move |app| app.set_problems(count as i32))
                }
                Event::QueueChanged(queue) => {
                    Box::new(move |app| show_queue(&app, &queue, stopped))
                }
                Event::VolumeChanged { volume, muted } => Box::new(move |app| {
                    app.set_volume(volume.into());
                    app.set_muted(muted);
                }),
                Event::ThumbnailsReady(hashes) => Box::new(move |_| {
                    with_grid(|g| g.thumbnails_ready(&hashes));
                }),
                Event::RecentSearches(_) => continue,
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
                        with_list(|l| l.set_playing(None));
                        app.set_position(0.0);
                        app.set_length(0.0);
                        app.set_can_play(false);
                        app.set_can_previous(false);
                        app.set_can_next(false);
                    })
                }
                Event::Position(position) => {
                    Box::new(move |app| app.set_position(position.as_secs_f32()))
                }
                // Skipped files and other messages show in the status strip for 10 seconds.
                Event::Error(message) => Box::new(move |app| {
                    eprintln!("calando: {message}");
                    app.set_message(message.into());
                    start_message_timer(app.as_weak());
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

/// Previous, Play and Next are disabled with an empty queue; Next also at the end of the queue,
/// where the core does not go on unless repeat is All (docs/design.md section 14). Once stopped
/// they stay disabled until a track is played: the core's Resume acts only when paused.
fn show_queue(app: &AppWindow, queue: &QueueView, stopped: bool) {
    let has_current = !stopped && queue.playing.is_some();
    let more = !stopped && (!queue.next_in_queue.is_empty() || !queue.next_from.is_empty());
    app.set_can_play(has_current || more);
    app.set_can_previous(has_current);
    app.set_can_next(more || (has_current && queue.repeat == Repeat::All));
    app.set_repeat(repeat_name(queue.repeat).into());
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
