use std::collections::HashMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Instant;

use calando_core::Track;
use calando_core::albums::Album;
use calando_core::config::{Config, Warning};
use calando_core::control::{Event, ScanHold};
use calando_core::library::Database;
use calando_core::problems::Problem;
use calando_core::scan::Library;
use calando_core::watch::Watching;
use cucumber::World;
use cucumber::gherkin::Step;

use crate::commands::Core;
use crate::playback::Playback;
use crate::queue::QueueTest;

/// A fresh folder per scenario that plays the test user's home ("~").
#[derive(Debug)]
pub(crate) struct TestHome(pub(crate) PathBuf);

impl TestHome {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("calando-scenario-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test home");
        Self(dir)
    }

    pub(crate) fn path(&self, written: &str) -> PathBuf {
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

pub(crate) fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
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
pub(crate) struct Calando {
    pub(crate) home: TestHome,
    pub(crate) xdg_config_home: Option<OsString>,
    pub(crate) xdg_data_home: Option<OsString>,
    pub(crate) xdg_cache_home: Option<OsString>,
    pub(crate) data_dir: Option<PathBuf>,
    pub(crate) art_dir: Option<PathBuf>,
    /// The art folder's file names, and each album's thumbnail name by title, read when "the
    /// scan has finished".
    pub(crate) art_files_before: Vec<String>,
    pub(crate) thumbnails_before: HashMap<String, String>,
    /// The messy library folder a "copy of" step copied.
    pub(crate) copied_from: Option<PathBuf>,
    pub(crate) tracks_before: Option<std::sync::Arc<Vec<Track>>>,
    pub(crate) problems_before: Option<Arc<Vec<Problem>>>,
    pub(crate) last_error: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) config: Option<Config>,
    pub(crate) warnings: Vec<Warning>,
    pub(crate) music_folder: Option<PathBuf>,
    pub(crate) library: Option<Library>,
    pub(crate) albums: Option<Vec<Album>>,
    pub(crate) playback: Option<Playback>,
    pub(crate) queue: QueueTest,
    pub(crate) core: Option<Core>,
    /// Database ids by path, read when "the scan has finished".
    pub(crate) ids_before: HashMap<PathBuf, i64>,
    pub(crate) first_scan_last_progress: Option<calando_core::Progress>,
    pub(crate) hold: Option<ScanHold>,
    pub(crate) watching: Watching,
    /// Database ids by title, read when "the scan has finished".
    pub(crate) ids_by_title: HashMap<String, i64>,
    /// The folders and database of a core stopped for good, to start it again.
    pub(crate) stopped: Option<(Vec<PathBuf>, Database)>,
    pub(crate) events_during_copy: Option<Vec<Event>>,
    /// Where a file moved out of the music folder went, by its place in the folder.
    pub(crate) moved: Option<(PathBuf, PathBuf)>,
    /// A core being stopped: when the stop began, a signal for when it ended, and its events.
    pub(crate) stopping: Option<(Instant, Receiver<()>, Receiver<Event>)>,
    pub(crate) browse: crate::browse::Browse,
    pub(crate) search: crate::search::SearchTest,
    pub(crate) playlists: crate::playlists::PlaylistTest,
    pub(crate) history: crate::history::HistoryTest,
    pub(crate) artist: crate::artist::ArtistTest,
    pub(crate) home_page: crate::home::HomeTest,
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
            queue: QueueTest::default(),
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
            browse: Default::default(),
            search: Default::default(),
            playlists: Default::default(),
            history: Default::default(),
            artist: Default::default(),
            home_page: Default::default(),
        }
    }

    pub(crate) fn music_folders(&self) -> &[PathBuf] {
        &self.config.as_ref().expect("config was read").music_folders
    }

    /// Warnings as printed, with the test home shown as "~".
    pub(crate) fn warning_lines(&self) -> Vec<String> {
        self.warnings.iter().map(Warning::to_string).collect()
    }
}

pub(crate) fn doc_string(step: &Step) -> String {
    step.docstring
        .clone()
        .unwrap_or_default()
        .trim_start_matches('\n')
        .to_string()
}
