mod art;
mod grid;
mod history;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use calando_core::Track;
use calando_core::config::{self, Env};
use calando_core::control::{self, Command, Event, QueueView, Repeat};
use slint::{ComponentHandle, Timer, TimerMode, Weak};

slint::slint! {
    #[edition = "1.19"]
    export { AppWindow, Input, Card, GridRow } from "src/ui.slint";
}

use grid::Grid;
use history::{History, Visit};

/// The pages of the main area. More come with the album page (step 4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Page {
    Library,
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
    let (core, events) = control::start(config, env.library_database(), env.art_cache());
    let core = Rc::new(core);
    forward_events(events, app.as_weak());

    let c = core.clone();
    app.on_play_album(move |pos| {
        if let Some(command) = with_grid(|g| g.play(pos as usize)).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_add_album(move |pos| {
        if let Some(command) = with_grid(|g| g.add_to_queue(pos as usize)).flatten() {
            c.send(command);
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
    let history = Rc::new(RefCell::new(History::<Page>::default()));
    let leaving = || Visit {
        page: Page::Library,
        focus: 0,
        scroll: 0.0,
    };
    let (h, w) = (history.clone(), app.as_weak());
    app.global::<Input>().on_back(move || {
        // With the Library the only page, there is nowhere to go yet (step 4.6).
        let _ = h.borrow_mut().back(leaving());
        update_history_buttons(&w.unwrap(), &h.borrow());
    });
    let (h, w) = (history.clone(), app.as_weak());
    app.global::<Input>().on_forward(move || {
        // With the Library the only page, there is nowhere to go yet (step 4.6).
        let _ = h.borrow_mut().forward(leaving());
        update_history_buttons(&w.unwrap(), &h.borrow());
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
}

fn with_grid<R>(f: impl FnOnce(&mut Grid) -> R) -> Option<R> {
    GRID.with(|g| g.borrow_mut().as_mut().map(f))
}

/// How long a status strip message stays (docs/design.md section 14).
const MESSAGE_TIME: Duration = Duration::from_secs(10);

thread_local! {
    static MESSAGE_TIMER: Timer = Timer::default();
    static STRIP_HOVERED: Cell<bool> = const { Cell::new(false) };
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
                        with_grid(|g| {
                            g.set_tracks(&app, list);
                            g.set_playing(&app, None);
                        });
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
