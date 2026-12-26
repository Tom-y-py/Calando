mod history;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use calando_core::Track;
use calando_core::config::{self, Env};
use calando_core::control::{self, Command, Event};
use slint::{ComponentHandle, Model, ModelRc, ModelTracker, Weak};

slint::slint! {
    #[edition = "1.19"]
    export { AppWindow, Input, Row } from "src/ui.slint";
}

use history::{History, Visit};

/// The pages of the main area. More come with the album page (step 4.6).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Page {
    Library,
}

/// The window's track list, read straight from the core's list instead of copying it.
struct Tracks(Arc<Vec<Track>>);

impl Model for Tracks {
    type Data = Row;

    fn row_count(&self) -> usize {
        self.0.len()
    }

    fn row_data(&self, row: usize) -> Option<Row> {
        self.0.get(row).map(|track| Row {
            title: track.title.as_str().into(),
            artist: track.artists.join(", ").into(),
            album: track.album.as_deref().unwrap_or("").into(),
        })
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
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
    let (core, events) = control::start(config, env.library_database(), env.art_cache());
    let core = Rc::new(core);
    forward_events(events, app.as_weak());

    let c = core.clone();
    app.on_play_track(move |number| c.send(Command::Play(number as usize)));
    let (c, w) = (core.clone(), app.as_weak());
    app.on_play_pause(move || {
        let app = w.unwrap();
        if app.get_playing() {
            c.send(Command::Pause);
        } else if app.get_current() >= 0 {
            c.send(Command::Resume);
        } else if app.get_tracks().row_count() > 0 {
            c.send(Command::Play(0));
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
    let c = core.clone();
    app.on_seek(move |seconds| c.send(Command::Seek(Duration::from_secs_f32(seconds.max(0.0)))));

    if no_folders {
        app.set_status("No music folders in config.toml".into());
    } else {
        core.send(Command::Scan);
    }
    app.run()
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
        let mut length = Duration::ZERO;
        let mut current: Option<usize> = None;
        for event in events {
            let update: Box<dyn FnOnce(AppWindow) + Send> = match event {
                Event::ScanProgress(p) => Box::new(move |app| {
                    let failed = if p.failed > 0 {
                        format!(", {} failed", p.failed)
                    } else {
                        String::new()
                    };
                    app.set_status(format!("Scanning: {} of {}{failed}", p.done, p.total).into());
                }),
                // The status strip shows only while a scan runs or when the last one had failed
                // files (docs/design.md section 1).
                Event::ScanFinished { failed, .. } => Box::new(move |app| {
                    let status = match failed {
                        0 => String::new(),
                        1 => "1 file failed".to_string(),
                        n => format!("{n} files failed"),
                    };
                    app.set_status(status.into());
                }),
                Event::TrackListChanged(list) => {
                    tracks = list.clone();
                    current = None;
                    Box::new(move |app| {
                        app.set_current(-1);
                        app.set_tracks(ModelRc::new(Tracks(list)));
                    })
                }
                Event::TrackChanged(number) => {
                    let Some(track) = tracks.get(number) else {
                        continue;
                    };
                    length = track.length;
                    current = Some(number);
                    let title = track.title.clone();
                    let window_title = window_title(track);
                    Box::new(move |app| {
                        app.set_current(number as i32);
                        if app.get_playing() {
                            app.set_window_title(window_title.into());
                        }
                        app.set_playing_title(title.into());
                        app.set_length(length.as_secs_f32());
                        app.set_position(0.0);
                        app.set_time_text(time_text(Duration::ZERO, length).into());
                    })
                }
                // The problems view comes in milestone 5; the sidebar shows the count.
                Event::ProblemsChanged(problems) => {
                    let count = problems.iter().filter(|p| !p.ignored).count();
                    Box::new(move |app| app.set_problems(count as i32))
                }
                Event::ThumbnailsReady(_)
                | Event::RecentSearches(_)
                | Event::QueueChanged(_)
                | Event::VolumeChanged { .. } => {
                    continue;
                }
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
                    Box::new(|app| {
                        app.set_playing(false);
                        app.set_window_title("Calando".into());
                        app.set_current(-1);
                        app.set_playing_title("Nothing playing".into());
                        app.set_position(0.0);
                        app.set_time_text("".into());
                    })
                }
                Event::Position(position) => Box::new(move |app| {
                    if !app.get_seeking() {
                        app.set_position(position.as_secs_f32());
                    }
                    app.set_time_text(time_text(position, length).into());
                }),
                Event::Error(message) => {
                    eprintln!("calando: {message}");
                    Box::new(move |app| app.set_status(message.into()))
                }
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

fn time_text(position: Duration, length: Duration) -> String {
    let mmss = |d: Duration| format!("{}:{:02}", d.as_secs() / 60, d.as_secs() % 60);
    format!("{} / {}", mmss(position), mmss(length))
}
