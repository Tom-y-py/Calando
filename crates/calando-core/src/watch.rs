use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use notify::{Config, ErrorKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

/// A change is acted on once the folders have been quiet this long, so a copy in progress is
/// read when it ends.
const QUIET: Duration = Duration::from_millis(500);

/// Whether the core watches its music folders. Tests turn it off, or make it fail as if the
/// system limit were reached; the app always watches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "test-internals"), allow(dead_code))]
pub enum Watching {
    On,
    Off,
    LimitReached,
}

/// Watches the music folders while it is kept.
pub struct Watch {
    _watcher: Option<RecommendedWatcher>,
}

/// `changed` is called after each burst of changes, once the folders are quiet; `problem`
/// gets messages for the user.
pub fn start(
    folders: &[PathBuf],
    watching: Watching,
    changed: impl Fn() + Send + 'static,
    problem: impl Fn(String) + Send + 'static,
) -> Watch {
    match watching {
        Watching::Off => return Watch { _watcher: None },
        Watching::LimitReached => {
            problem(limit_message());
            return Watch { _watcher: None };
        }
        Watching::On => {}
    }
    let (sender, received) = mpsc::channel::<notify::Result<notify::Event>>();
    // Reads are not changes: opening and closing a file unwritten is not watched at all.
    let config = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut watcher = match RecommendedWatcher::new(sender, config) {
        Ok(watcher) => watcher,
        Err(e) => {
            problem(message(&e, None));
            return Watch { _watcher: None };
        }
    };
    let mut limit_told = false;
    for folder in folders {
        match watcher.watch(folder, RecursiveMode::Recursive) {
            Ok(()) => {}
            // A missing folder is already reported by the scan.
            Err(e) if is_not_found(&e) => {}
            Err(e) if matches!(e.kind, ErrorKind::MaxFilesWatch) => {
                if !limit_told {
                    limit_told = true;
                    problem(limit_message());
                }
            }
            Err(e) => problem(message(&e, Some(folder))),
        }
    }
    std::thread::spawn(move || {
        let mut limit_told = limit_told;
        // Errors are reported and are not changes; a burst ends after QUIET with no changes.
        let mut is_change = |event: notify::Result<notify::Event>| match event {
            Ok(_) => true,
            Err(e) if matches!(e.kind, ErrorKind::MaxFilesWatch) => {
                if !limit_told {
                    limit_told = true;
                    problem(limit_message());
                }
                false
            }
            Err(e) => {
                problem(message(&e, None));
                false
            }
        };
        // Ends when the watcher is dropped, which drops the sender.
        while let Ok(first) = received.recv() {
            if !is_change(first) {
                continue;
            }
            loop {
                match received.recv_timeout(QUIET) {
                    Ok(event) => {
                        is_change(event);
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            changed();
        }
    });
    Watch {
        _watcher: Some(watcher),
    }
}

fn is_not_found(e: &notify::Error) -> bool {
    match &e.kind {
        ErrorKind::PathNotFound => true,
        ErrorKind::Io(io) => io.kind() == std::io::ErrorKind::NotFound,
        _ => false,
    }
}

fn limit_message() -> String {
    "Calando cannot watch all music folders for changes: the system limit on watched folders \
     was reached. Until it is raised, changes show up after a rescan. To raise it, run \
     `sudo sysctl fs.inotify.max_user_watches=524288`, and to keep it after a restart, add \
     `fs.inotify.max_user_watches=524288` to /etc/sysctl.conf"
        .to_string()
}

fn message(e: &notify::Error, folder: Option<&PathBuf>) -> String {
    match folder {
        Some(folder) => format!(
            "Calando cannot watch {} for changes ({e}); changes there show up after a rescan",
            folder.display()
        ),
        None => format!(
            "Calando cannot watch the music folders for changes ({e}); changes show up after a rescan"
        ),
    }
}
