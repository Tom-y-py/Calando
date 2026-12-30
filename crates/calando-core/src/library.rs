use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
    params_from_iter,
};

use crate::artists::{ArtistPage, ArtistSort};
use crate::control::Repeat;
use crate::history::{self, Origin, Play, Played, RecentPlays, Span};
use crate::home::HomePage;
use crate::playlists::{self, Node, Refused};
use crate::problems::{Found, Group, Key};
use crate::queue::{Playing, Queue};
use crate::scan::{self, Failed, FolderArt, Stamp, Track};

/// The steps that build the database, in order. Its schema version is how many have run,
/// kept in SQLite's `user_version`. A new version only ever adds a step at the end.
pub const SCHEMA: &[&str] = &[
    "
    CREATE TABLE tracks (
        id INTEGER PRIMARY KEY,
        path BLOB NOT NULL UNIQUE,
        title TEXT NOT NULL,
        album TEXT,
        number INTEGER,
        length_ns INTEGER NOT NULL
    );
    CREATE TABLE track_artists (
        track_id INTEGER NOT NULL REFERENCES tracks (id),
        position INTEGER NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (track_id, position)
    );
",
    "
    ALTER TABLE tracks ADD COLUMN album_artist TEXT;
    ALTER TABLE tracks ADD COLUMN disc INTEGER;
    ALTER TABLE tracks ADD COLUMN compilation INTEGER NOT NULL DEFAULT 0;
",
    "
    ALTER TABLE tracks ADD COLUMN modified_ns INTEGER;
    ALTER TABLE tracks ADD COLUMN size INTEGER;
    ALTER TABLE tracks ADD COLUMN position INTEGER;
    UPDATE tracks SET position = id;
",
    // Stored tracks have no art yet: clearing their stamps makes the next scan read them again.
    "
    ALTER TABLE tracks ADD COLUMN embedded_art TEXT;
    ALTER TABLE tracks ADD COLUMN folder_art_path BLOB;
    ALTER TABLE tracks ADD COLUMN folder_art_hash TEXT;
    ALTER TABLE tracks ADD COLUMN folder_art_modified_ns INTEGER;
    ALTER TABLE tracks ADD COLUMN folder_art_size INTEGER;
    UPDATE tracks SET modified_ns = NULL, size = NULL WHERE position IS NOT NULL;
",
    // Stored tracks do not say whether their title came from a tag: the next scan reads them again.
    "
    ALTER TABLE tracks ADD COLUMN has_title INTEGER NOT NULL DEFAULT 1;
    UPDATE tracks SET modified_ns = NULL, size = NULL WHERE position IS NOT NULL;
    CREATE TABLE found_problems (
        kind TEXT NOT NULL,
        path BLOB NOT NULL,
        reason TEXT NOT NULL
    );
    CREATE TABLE ignored_problems (
        problem_group TEXT NOT NULL,
        subject BLOB NOT NULL,
        reason TEXT NOT NULL,
        PRIMARY KEY (problem_group, subject, reason)
    );
",
    // Queue tracks are kept by path, so a rescan that renumbers nothing can lose nothing.
    "
    CREATE TABLE queue_tracks (
        part TEXT NOT NULL,
        place INTEGER NOT NULL,
        path BLOB NOT NULL,
        PRIMARY KEY (part, place)
    );
    CREATE TABLE queue_state (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        from_name TEXT NOT NULL,
        at INTEGER,
        playing_added BLOB,
        playing INTEGER NOT NULL,
        position_ns INTEGER NOT NULL,
        repeat TEXT NOT NULL
    );
",
    "
    CREATE TABLE volume (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        percent INTEGER NOT NULL,
        muted INTEGER NOT NULL
    );
",
    // Stored tracks count as first seen now, and are read again for their year, genres and
    // sort tags.
    "
    ALTER TABLE tracks ADD COLUMN year INTEGER;
    ALTER TABLE tracks ADD COLUMN album_artist_sort TEXT;
    ALTER TABLE tracks ADD COLUMN artist_sort TEXT;
    ALTER TABLE tracks ADD COLUMN first_seen_ms INTEGER;
    UPDATE tracks SET first_seen_ms = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER);
    UPDATE tracks SET modified_ns = NULL, size = NULL WHERE position IS NOT NULL;
    CREATE TABLE track_genres (
        track_id INTEGER NOT NULL REFERENCES tracks (id),
        position INTEGER NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (track_id, position)
    );
",
    "
    CREATE TABLE recent_searches (
        place INTEGER PRIMARY KEY,
        text TEXT NOT NULL
    );
",
    // With shuffle on, a "Next from" track also keeps its place in the list's own order.
    "
    ALTER TABLE queue_tracks ADD COLUMN list_place INTEGER;
    ALTER TABLE queue_state ADD COLUMN shuffle INTEGER NOT NULL DEFAULT 0;
",
    // Entries point at the track's row, which stays when its file is moved or gone. An entry
    // without a place was removed and can be put back. An unscanned row was made for an entry
    // before a scan stored the track.
    "
    ALTER TABLE tracks ADD COLUMN unscanned INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE playlist_nodes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        kind TEXT NOT NULL CHECK (kind IN ('folder', 'playlist')),
        name TEXT NOT NULL,
        parent INTEGER REFERENCES playlist_nodes (id),
        place INTEGER NOT NULL
    );
    CREATE TABLE playlist_entries (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        playlist INTEGER NOT NULL REFERENCES playlist_nodes (id),
        place INTEGER,
        track_id INTEGER NOT NULL REFERENCES tracks (id),
        added_ms INTEGER NOT NULL
    );
    CREATE INDEX playlist_entries_in_order ON playlist_entries (playlist, place);
",
    // An album or playlist is in the queue, with the library to follow it.
    "
    ALTER TABLE queue_state ADD COLUMN goes_on INTEGER NOT NULL DEFAULT 0;
",
    // Plays point at the track's row, as playlist entries do. `heard_ns` is how much of the
    // queue's playing track was heard, so listening on after a restart does not count twice.
    "
    CREATE TABLE plays (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        track_id INTEGER NOT NULL REFERENCES tracks (id),
        played_ms INTEGER NOT NULL
    );
    CREATE INDEX plays_by_track ON plays (track_id);
    ALTER TABLE queue_state ADD COLUMN heard_ns INTEGER NOT NULL DEFAULT 0;
",
    // The release type tag, for artist pages. Stored tracks are read again for it, marked by
    // `read_again` and not by losing their stamps: those tell a moved file from a new one.
    "
    ALTER TABLE queue_state ADD COLUMN from_artist INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE tracks ADD COLUMN release_type TEXT;
    ALTER TABLE tracks ADD COLUMN read_again INTEGER NOT NULL DEFAULT 0;
    UPDATE tracks SET read_again = 1 WHERE position IS NOT NULL;
    CREATE TABLE artist_page (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        in_order INTEGER NOT NULL,
        span TEXT NOT NULL,
        sort TEXT NOT NULL
    );
",
    // What a play came from; older plays do not say. `playlist` may name one deleted since.
    // The stored queue's list gets the same: all that is known of an older one is its name.
    "
    ALTER TABLE plays ADD COLUMN origin TEXT;
    ALTER TABLE plays ADD COLUMN playlist INTEGER;
    ALTER TABLE queue_state ADD COLUMN from_origin TEXT NOT NULL DEFAULT 'chosen';
    ALTER TABLE queue_state ADD COLUMN from_playlist INTEGER;
    ALTER TABLE queue_state ADD COLUMN picked INTEGER NOT NULL DEFAULT 0;
    UPDATE queue_state SET from_origin = 'automatic'
        WHERE from_name = 'All tracks' AND NOT from_artist AND NOT goes_on;
    CREATE TABLE home_page (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        albums_span TEXT NOT NULL,
        tracks_span TEXT NOT NULL
    );
",
];

/// What the database holds: the track list, what the scanner found that the list cannot
/// show again, the problems the owner chose to ignore, and the queue with how far its
/// playing track had played.
#[derive(Debug, Default)]
pub(crate) struct Stored {
    pub tracks: Vec<Track>,
    pub found: Found,
    pub ignored: HashSet<Key>,
    pub queue: Queue,
    pub position: Duration,
    /// How much of the queue's playing track was heard.
    pub heard: Duration,
    /// Newest first.
    pub history: Vec<Played>,
    /// Percent and muted, if a volume was ever set.
    pub volume: Option<(u8, bool)>,
    /// Newest first.
    pub recent_searches: Vec<String>,
    pub playlists: Vec<Node>,
    /// The tracks whose files the next scan reads even if they have not changed.
    pub read_again: HashSet<PathBuf>,
    /// The choices of the artist pages, if any were made.
    pub artist_page: Option<ArtistPage>,
    /// The choices of Home, if any were made.
    pub home_page: Option<HomePage>,
    /// Set, with nothing else, when a newer Calando made the database: why it cannot be used.
    pub newer: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Database {
    pub path: PathBuf,
    pub schema: &'static [&'static str],
}

impl Database {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            schema: SCHEMA,
        }
    }

    /// The stored track list, in the order it was saved. A missing file gives an empty list
    /// and no error. A corrupt file is renamed, never deleted: a scan can rebuild the library
    /// but not the playlists. One from a newer Calando is left for that Calando. Any other problem, such as a lock held too long by another
    /// copy or a full disk, is reported and the file left as it is.
    pub(crate) fn load(&self) -> Result<Stored, String> {
        match std::fs::metadata(&self.path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::default()),
            Err(e) => return Err(self.unavailable(e.to_string())),
            Ok(_) => {}
        }
        let result = self
            .open(OpenFlags::SQLITE_OPEN_READ_WRITE)
            .and_then(|db| read_all(&db).map_err(|e| self.problem(e)));
        result.or_else(|problem| match problem {
            Problem::Newer(problem) => Ok(Stored {
                newer: Some(format!(
                    "{problem}; it was left as it is, and this Calando saves nothing"
                )),
                ..Stored::default()
            }),
            Problem::Unusable(problem) => Err(match self.set_aside() {
                Ok(name) => format!(
                    "{problem}; the next scan rebuilds the library, but playlists are only in the old file, renamed to {name}"
                ),
                Err(e) => format!("{problem}; renaming it failed too ({e})"),
            }),
            Problem::Unavailable(problem) => Err(format!("{problem}; it was left as it is")),
        })
    }

    /// Stores the track list, in one transaction. A track keeps its row, and so its id, for
    /// as long as its path is the same. Tracks no longer in the list keep their rows, marked
    /// as gone, so whatever later hangs off the id comes back with the file. Returns when each
    /// track was first seen, in list order: kept from its row, or now for a new row.
    pub(crate) fn save(&self, tracks: &[Track], found: &Found) -> Result<Vec<i64>, String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let mut db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            write_tracks(&mut db, tracks, found).map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the library database {}: {e}",
                self.path.display()
            )
        })
    }

    /// Marks one problem as ignored, or no longer ignored.
    pub(crate) fn set_ignored(&self, key: &Key, ignored: bool) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            let sql = if ignored {
                "INSERT OR IGNORE INTO ignored_problems (problem_group, subject, reason)
                 VALUES (?, ?, ?)"
            } else {
                "DELETE FROM ignored_problems
                 WHERE problem_group = ? AND subject = ? AND reason = ?"
            };
            db.execute(sql, params![key.group.name(), key.subject, key.reason])
                .map(|_| ())
                .map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the ignored problem in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    /// Replaces the stored queue, in one transaction; its track lists only when `lists`.
    pub(crate) fn save_queue(
        &self,
        queue: &Queue,
        position: Duration,
        heard: Duration,
        lists: bool,
    ) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let mut db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            write_queue(&mut db, queue, position, heard, lists).map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the queue in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    pub(crate) fn save_volume(&self, percent: u8, muted: bool) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            db.execute(
                "INSERT OR REPLACE INTO volume (only_row, percent, muted) VALUES (1, ?, ?)",
                params![percent, muted],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the volume in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    pub(crate) fn save_artist_page(&self, page: ArtistPage) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            db.execute(
                "INSERT OR REPLACE INTO artist_page (only_row, in_order, span, sort) VALUES (1, ?, ?, ?)",
                params![page.in_order, page.span.name(), page.sort.name()],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the artist page choices in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    pub(crate) fn save_home_page(&self, page: HomePage) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            db.execute(
                "INSERT OR REPLACE INTO home_page (only_row, albums_span, tracks_span) VALUES (1, ?, ?)",
                params![page.albums.name(), page.tracks.name()],
            )
            .map(|_| ())
            .map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the choices of the Home page in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    /// Replaces the stored recent searches, newest first.
    pub(crate) fn save_recent_searches(&self, searches: &[String]) -> Result<(), String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let mut db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            let write = db.transaction().map_err(|e| e.to_string())?;
            write
                .execute("DELETE FROM recent_searches", [])
                .map_err(|e| e.to_string())?;
            for (place, text) in searches.iter().enumerate() {
                write
                    .execute(
                        "INSERT INTO recent_searches (place, text) VALUES (?, ?)",
                        params![place as i64, text],
                    )
                    .map_err(|e| e.to_string())?;
            }
            write.commit().map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the recent searches in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    /// Makes one edit of the playlists, in one transaction, and gives the tree after it with
    /// what the edit gave.
    pub(crate) fn edit_playlists<T>(
        &self,
        edit: impl FnOnce(&Transaction) -> Result<T, Refused>,
    ) -> Result<(Vec<Node>, T), String> {
        let unsaved = |e: String| {
            format!(
                "Could not save the playlists in the library database {}: {e}",
                self.path.display()
            )
        };
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| unsaved(e.to_string()))?;
        }
        let mut db = self
            .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
            .map_err(|e| unsaved(e.into_message()))?;
        let edited = (|| {
            // Immediate waits for a scan that is saving; a read that turns into a write fails.
            let t = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let given = edit(&t)?;
            let nodes = playlists::read(&t)?;
            t.commit()?;
            Ok((nodes, given))
        })();
        edited.map_err(|refused| match refused {
            Refused::Because(reason) => reason.to_string(),
            Refused::Database(e) => unsaved(e.to_string()),
        })
    }

    /// Stores plays with how much of the playing track was heard, in one transaction: a crash
    /// between the two would count that track again. Gives the history after it.
    pub(crate) fn save_plays(
        &self,
        plays: &[Play],
        heard: Option<Duration>,
    ) -> Result<Vec<Played>, String> {
        let saved = (|| {
            if let Some(folder) = self.path.parent() {
                std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
            }
            let mut db = self
                .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
                .map_err(Problem::into_message)?;
            let mut write = || -> rusqlite::Result<Vec<Played>> {
                // Immediate waits for a scan that is saving; a read that turns into a write fails.
                let t = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
                history::add(&t, plays)?;
                if let Some(heard) = heard {
                    t.execute("UPDATE queue_state SET heard_ns = ?", [nanos(heard)])?;
                }
                let history = history::read(&t)?;
                t.commit()?;
                Ok(history)
            };
            write().map_err(|e| e.to_string())
        })();
        saved.map_err(|e| {
            format!(
                "Could not save the play history in the library database {}: {e}",
                self.path.display()
            )
        })
    }

    pub(crate) fn history(&self) -> Result<Vec<Played>, String> {
        self.read(Vec::new(), history::read)
    }

    pub(crate) fn recent_plays(
        &self,
        numbers: &HashMap<PathBuf, usize>,
    ) -> Result<RecentPlays, String> {
        self.read(RecentPlays::default(), |db| history::recent(db, numbers))
    }

    pub(crate) fn count_plays(
        &self,
        span: Span,
        now_ms: i64,
        numbers: &HashMap<PathBuf, usize>,
    ) -> Result<Vec<(usize, usize)>, String> {
        self.read(Vec::new(), |db| history::count(db, span, now_ms, numbers))
    }

    /// The row of the file at this path, if there is one.
    pub(crate) fn track_row(&self, path: &Path) -> Result<Option<i64>, String> {
        self.read(None, |db| {
            db.query_row(
                "SELECT id FROM tracks WHERE path = ? AND NOT unscanned",
                [path_bytes(path)],
                |row| row.get(0),
            )
            .optional()
        })
    }

    /// The playlists as stored, after a scan that may have moved or lost files.
    pub(crate) fn playlists(&self) -> Result<Vec<Node>, String> {
        self.read(Vec::new(), playlists::read)
    }

    /// Reads from the database; `none` when there is no file yet.
    fn read<T>(
        &self,
        none: T,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T, String> {
        if !self.path.exists() {
            return Ok(none);
        }
        let db = self
            .open(OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(Problem::into_message)?;
        read(&db).map_err(|e| self.unavailable(e.to_string()))
    }

    /// Opens the file and brings its schema up to date, one step per transaction.
    fn open(&self, flags: OpenFlags) -> Result<Connection, Problem> {
        let problem = |e| self.problem(e);
        let mut db = Connection::open_with_flags(&self.path, flags).map_err(problem)?;
        // Two running copies wait for each other instead of failing at once.
        db.busy_timeout(Duration::from_secs(5)).map_err(problem)?;
        db.pragma_update(None, "foreign_keys", true)
            .map_err(problem)?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(problem)?;
        let version = version.max(0) as usize;
        if version > self.schema.len() {
            return Err(Problem::Newer(format!(
                "The library database was made by a newer Calando (schema version {version}; this one knows {})",
                self.schema.len()
            )));
        }
        for (done, step) in self.schema.iter().enumerate().skip(version) {
            // Another connection may have taken this step since the version was read.
            let upgrade = db.transaction_with_behavior(TransactionBehavior::Immediate);
            let upgrade = upgrade.and_then(|t| {
                let now: i64 = t.pragma_query_value(None, "user_version", |row| row.get(0))?;
                if now > done as i64 {
                    return Ok(());
                }
                t.execute_batch(step)?;
                t.pragma_update(None, "user_version", (done + 1) as i64)?;
                t.commit()
            });
            upgrade.map_err(|e| {
                Problem::Unavailable(format!(
                    "Could not upgrade the library database {} to schema version {}: {e}",
                    self.path.display(),
                    done + 1
                ))
            })?;
        }
        Ok(db)
    }

    /// Only a file that is not a database, or is corrupt, is unusable; other errors pass.
    fn problem(&self, e: rusqlite::Error) -> Problem {
        let unusable = matches!(
            e.sqlite_error_code(),
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)
        );
        let message = self.unavailable(e.to_string());
        if unusable {
            Problem::Unusable(message)
        } else {
            Problem::Unavailable(message)
        }
    }

    fn unavailable(&self, reason: String) -> String {
        format!(
            "Could not read the library database {}: {reason}",
            self.path.display()
        )
    }

    /// Renames the file to library.db.set-aside-<seconds since 1970>, with its journal if any.
    fn set_aside(&self) -> std::io::Result<String> {
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let file_name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let mut name = format!("{file_name}.set-aside-{seconds}");
        let mut n = 1;
        while self.path.with_file_name(&name).exists() {
            n += 1;
            name = format!("{file_name}.set-aside-{seconds}-{n}");
        }
        std::fs::rename(&self.path, self.path.with_file_name(&name))?;
        let journal = self.path.with_file_name(format!("{file_name}-journal"));
        if journal.exists() {
            std::fs::rename(
                &journal,
                self.path.with_file_name(format!("{name}-journal")),
            )?;
        }
        Ok(name)
    }
}

enum Problem {
    Newer(String),
    Unusable(String),
    Unavailable(String),
}

impl Problem {
    fn into_message(self) -> String {
        match self {
            Problem::Newer(m) | Problem::Unusable(m) | Problem::Unavailable(m) => m,
        }
    }
}

fn read_all(db: &Connection) -> rusqlite::Result<Stored> {
    let mut found = Found::default();
    let mut rows = db.prepare("SELECT kind, path, reason FROM found_problems ORDER BY rowid")?;
    let rows = rows.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            path_from_bytes(row.get(1)?),
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (kind, path, reason) = row?;
        match kind.as_str() {
            FAILED_FILE => found.failed.push(Failed { path, reason }),
            FAILED_FOLDER => found.failed_folders.push(Failed { path, reason }),
            ENCODING => found.encodings.push(scan::Problem {
                folder: path,
                reason,
            }),
            _ => {}
        }
    }
    let mut ignored = HashSet::new();
    let mut rows = db.prepare("SELECT problem_group, subject, reason FROM ignored_problems")?;
    let rows = rows.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Vec<u8>>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (group, subject, reason) = row?;
        if let Some(group) = Group::from_name(&group) {
            ignored.insert(Key {
                group,
                subject,
                reason,
            });
        }
    }
    let (queue, position, heard) = read_queue(db)?;
    let volume = db
        .query_row("SELECT percent, muted FROM volume", [], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, bool>(1)?))
        })
        .optional()?
        .map(|(percent, muted)| (percent.clamp(0, 100) as u8, muted));
    let recent_searches = db
        .prepare("SELECT text FROM recent_searches ORDER BY place")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(Stored {
        tracks: read_tracks(db)?,
        found,
        ignored,
        queue,
        position,
        heard,
        history: history::read(db)?,
        volume,
        recent_searches,
        playlists: playlists::read(db)?,
        read_again: db
            .prepare("SELECT path FROM tracks WHERE read_again AND position IS NOT NULL")?
            .query_map([], |row| Ok(path_from_bytes(row.get(0)?)))?
            .collect::<Result<_, _>>()?,
        artist_page: read_artist_page(db)?,
        home_page: read_home_page(db)?,
        newer: None,
    })
}

fn read_artist_page(db: &Connection) -> rusqlite::Result<Option<ArtistPage>> {
    let row = db
        .query_row("SELECT in_order, span, sort FROM artist_page", [], |row| {
            Ok((
                row.get::<_, bool>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .optional()?;
    Ok(row.map(|(in_order, span, sort)| ArtistPage {
        in_order,
        span: Span::from_name(&span).unwrap_or_default(),
        sort: ArtistSort::from_name(&sort).unwrap_or_default(),
    }))
}

fn read_home_page(db: &Connection) -> rusqlite::Result<Option<HomePage>> {
    let row = db
        .query_row(
            "SELECT albums_span, tracks_span FROM home_page",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(row.map(|(albums, tracks)| HomePage {
        albums: Span::from_name(&albums).unwrap_or_default(),
        tracks: Span::from_name(&tracks).unwrap_or_default(),
    }))
}

const ADDED: &str = "added";
const FROM: &str = "from";

/// The queue, with how far its playing track had played and how much of it was heard.
fn read_queue(db: &Connection) -> rusqlite::Result<(Queue, Duration, Duration)> {
    let mut queue = Queue::default();
    let mut rows =
        db.prepare("SELECT part, path, list_place FROM queue_tracks ORDER BY part, place")?;
    let rows = rows.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            path_from_bytes(row.get(1)?),
            row.get::<_, Option<i64>>(2)?,
        ))
    })?;
    for row in rows {
        match row? {
            (part, path, _) if part == ADDED => queue.added.push(path),
            (part, path, place) if part == FROM => {
                queue.from.push(path);
                queue
                    .places
                    .extend(place.and_then(|p| usize::try_from(p).ok()));
            }
            _ => {}
        }
    }
    let state = db
        .query_row(
            "SELECT from_name, at, playing_added, playing, position_ns, repeat, shuffle,
                    goes_on, heard_ns, from_artist, from_origin, from_playlist,
                    picked
             FROM queue_state",
            [],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<Vec<u8>>>(2)?,
                    row.get::<_, bool>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, bool>(6)?,
                    row.get::<_, bool>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, bool>(9)?,
                    Origin::from_stored(&row.get::<_, String>(10)?, row.get(11)?),
                    row.get::<_, bool>(12)?,
                ))
            },
        )
        .optional()?;
    let Some((
        from_name,
        at,
        added,
        playing,
        position_ns,
        repeat,
        shuffle,
        goes_on,
        heard_ns,
        from_artist,
        from_origin,
        picked,
    )) = state
    else {
        return Ok((queue, Duration::ZERO, Duration::ZERO));
    };
    queue.from_name = from_name;
    queue.from_artist = from_artist;
    queue.from_origin = from_origin;
    queue.picked = picked;
    queue.at = at
        .and_then(|at| usize::try_from(at).ok())
        .filter(|&at| at < queue.from.len());
    queue.playing = match (playing, added) {
        (false, _) => None,
        (true, Some(path)) => Some(Playing::Added(path_from_bytes(path))),
        (true, None) => queue.at.map(|_| Playing::FromList),
    };
    queue.repeat = Repeat::from_name(&repeat).unwrap_or_default();
    queue.shuffle = shuffle;
    queue.goes_on = goes_on;
    if !shuffle {
        queue.places.clear();
    } else {
        if queue.places.len() != queue.from.len() {
            queue.places = (0..queue.from.len()).collect();
        }
        queue.next_round = fastrand::u64(..);
    }
    let time = |ns: i64| Duration::from_nanos(ns.max(0) as u64);
    Ok((queue, time(position_ns), time(heard_ns)))
}

fn write_queue(
    db: &mut Connection,
    queue: &Queue,
    position: Duration,
    heard: Duration,
    lists: bool,
) -> rusqlite::Result<()> {
    let t = db.transaction()?;
    if lists {
        t.execute("DELETE FROM queue_tracks", [])?;
        let mut add = t.prepare(
            "INSERT INTO queue_tracks (part, place, path, list_place) VALUES (?, ?, ?, ?)",
        )?;
        for (place, path) in queue.added.iter().enumerate() {
            add.execute(params![ADDED, place as i64, path_bytes(path), None::<i64>])?;
        }
        for (place, path) in queue.from.iter().enumerate() {
            let list_place = queue.places.get(place).map(|&p| p as i64);
            add.execute(params![FROM, place as i64, path_bytes(path), list_place])?;
        }
    }
    let added = match &queue.playing {
        Some(Playing::Added(path)) => Some(path_bytes(path)),
        _ => None,
    };
    let (origin, playlist) = queue.from_origin.stored();
    t.execute(
        "INSERT OR REPLACE INTO queue_state
         (only_row, from_name, at, playing_added, playing, position_ns, repeat, shuffle,
          goes_on, heard_ns, from_artist, from_origin, from_playlist, picked)
         VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            queue.from_name,
            queue.at.map(|at| at as i64),
            added,
            queue.playing.is_some(),
            nanos(position),
            queue.repeat.name(),
            queue.shuffle,
            queue.goes_on,
            nanos(heard),
            queue.from_artist,
            origin,
            playlist,
            queue.picked,
        ],
    )?;
    t.commit()
}

fn nanos(time: Duration) -> i64 {
    time.as_nanos().min(i64::MAX as u128) as i64
}

const FAILED_FILE: &str = "failed file";
const FAILED_FOLDER: &str = "failed folder";
const ENCODING: &str = "encoding";

fn read_tracks(db: &Connection) -> rusqlite::Result<Vec<Track>> {
    let mut artists =
        db.prepare("SELECT name FROM track_artists WHERE track_id = ? ORDER BY position")?;
    let mut genres =
        db.prepare("SELECT name FROM track_genres WHERE track_id = ? ORDER BY position")?;
    let mut tracks = db.prepare(
        "SELECT id, path, title, album, number, length_ns, album_artist, disc, compilation,
                modified_ns, size, embedded_art, folder_art_path, folder_art_hash,
                folder_art_modified_ns, folder_art_size, has_title, year, album_artist_sort,
                artist_sort, first_seen_ms, release_type
         FROM tracks WHERE position IS NOT NULL ORDER BY position",
    )?;
    let rows = tracks.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            Track {
                path: path_from_bytes(row.get(1)?),
                title: row.get(2)?,
                has_title: row.get(16)?,
                artists: Vec::new(),
                album: row.get(3)?,
                album_artist: row.get(6)?,
                number: row.get(4)?,
                disc: row.get(7)?,
                compilation: row.get(8)?,
                length: Duration::from_nanos(row.get::<_, i64>(5)? as u64),
                stamp: stamp(row.get(9)?, row.get(10)?),
                embedded_art: row.get(11)?,
                folder_art: match (
                    row.get::<_, Option<Vec<u8>>>(12)?,
                    row.get::<_, Option<String>>(13)?,
                ) {
                    (Some(path), Some(hash)) => Some(FolderArt {
                        path: path_from_bytes(path),
                        stamp: stamp(row.get(14)?, row.get(15)?),
                        hash,
                    }),
                    _ => None,
                },
                year: row.get(17)?,
                genres: Vec::new(),
                album_artist_sort: row.get(18)?,
                artist_sort: row.get(19)?,
                release_type: row.get(21)?,
                first_seen_ms: row.get(20)?,
            },
        ))
    })?;
    let mut list = Vec::new();
    for row in rows {
        let (id, mut track) = row?;
        track.artists = artists
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        track.genres = genres
            .query_map([id], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        list.push(track);
    }
    Ok(list)
}

fn stamp(modified_ns: Option<i64>, size: Option<i64>) -> Option<Stamp> {
    Some(Stamp {
        modified_ns: modified_ns?,
        size: size? as u64,
    })
}

const TRACK_COLUMNS: &str = "title = ?2, album = ?3, number = ?4, length_ns = ?5,
    album_artist = ?6, disc = ?7, compilation = ?8, modified_ns = ?9, size = ?10, position = ?11,
    embedded_art = ?12, folder_art_path = ?13, folder_art_hash = ?14,
    folder_art_modified_ns = ?15, folder_art_size = ?16, has_title = ?17, year = ?18,
    album_artist_sort = ?19, artist_sort = ?20, release_type = ?21, read_again = 0";

/// Stores the list in three passes: tracks still at their path keep their row; a new path
/// takes over a row whose file is gone when they are the only match for each other (a moved
/// file keeps its modification time, size and length); other new paths get new rows. The row a
/// playlist made for a track not stored yet counts as no row until the last pass.
fn write_tracks(
    db: &mut Connection,
    tracks: &[Track],
    found: &Found,
) -> rusqlite::Result<Vec<i64>> {
    let t = db.transaction()?;
    t.execute("DELETE FROM found_problems", [])?;
    {
        let mut add =
            t.prepare("INSERT INTO found_problems (kind, path, reason) VALUES (?, ?, ?)")?;
        let failed = found
            .failed
            .iter()
            .map(|f| (FAILED_FILE, &f.path, &f.reason));
        let folders = (found.failed_folders.iter()).map(|f| (FAILED_FOLDER, &f.path, &f.reason));
        let encodings = (found.encodings.iter()).map(|p| (ENCODING, &p.folder, &p.reason));
        for (kind, path, reason) in failed.chain(folders).chain(encodings) {
            add.execute(params![kind, path_bytes(path), reason])?;
        }
    }
    t.execute("UPDATE tracks SET position = NULL", [])?;
    // Each track's row id and when it was first seen.
    let mut ids: Vec<Option<(i64, i64)>> = vec![None; tracks.len()];
    let now = now_ms();
    let row_id = |row: &rusqlite::Row| -> rusqlite::Result<(i64, i64)> {
        Ok((row.get(0)?, row.get::<_, Option<i64>>(1)?.unwrap_or(now)))
    };
    {
        let mut update = t.prepare(&format!(
            "UPDATE tracks SET {TRACK_COLUMNS} WHERE path = ?1 AND NOT unscanned RETURNING id, first_seen_ms"
        ))?;
        for (i, track) in tracks.iter().enumerate() {
            ids[i] = update
                .query_row(params_from_iter(values(track, i)), row_id)
                .optional()?;
        }

        // Rows whose file is gone, by what a moved file keeps: modification time, size, length.
        let mut gone: HashMap<(i64, i64, i64), Vec<i64>> = HashMap::new();
        {
            let mut rows = t.prepare(
                "SELECT id, modified_ns, size, length_ns FROM tracks
                 WHERE position IS NULL AND modified_ns IS NOT NULL AND size IS NOT NULL",
            )?;
            let found = rows.query_map([], |row| {
                Ok(((row.get(1)?, row.get(2)?, row.get(3)?), row.get(0)?))
            })?;
            for row in found {
                let (key, id) = row?;
                gone.entry(key).or_default().push(id);
            }
        }
        let mut candidates: Vec<&[i64]> = vec![&[]; tracks.len()];
        let mut claims: HashMap<i64, usize> = HashMap::new();
        for (i, track) in tracks.iter().enumerate() {
            let (None, Some(stamp)) = (ids[i], track.stamp) else {
                continue;
            };
            let key = (
                stamp.modified_ns,
                stamp.size as i64,
                track.length.as_nanos() as i64,
            );
            candidates[i] = gone.get(&key).map_or(&[], Vec::as_slice);
            for &id in candidates[i] {
                *claims.entry(id).or_default() += 1;
            }
        }
        let mut take_over = t.prepare(&format!(
            "UPDATE tracks SET path = ?1, {TRACK_COLUMNS} WHERE id = ?22 RETURNING id, first_seen_ms"
        ))?;
        let mut unscanned: HashMap<PathBuf, i64> = t
            .prepare("SELECT path, id FROM tracks WHERE unscanned")?
            .query_map([], |row| Ok((path_from_bytes(row.get(0)?), row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (i, track) in tracks.iter().enumerate() {
            if let &[id] = candidates[i]
                && claims[&id] == 1
            {
                if let Some(stand_in) = unscanned.remove(&track.path) {
                    t.execute(
                        "UPDATE playlist_entries SET track_id = ? WHERE track_id = ?",
                        [id, stand_in],
                    )?;
                    t.execute(
                        "UPDATE plays SET track_id = ? WHERE track_id = ?",
                        [id, stand_in],
                    )?;
                    t.execute("DELETE FROM track_artists WHERE track_id = ?", [stand_in])?;
                    t.execute("DELETE FROM tracks WHERE id = ?", [stand_in])?;
                }
                let mut row = values(track, i);
                row.push(Value::Integer(id));
                ids[i] = Some(take_over.query_row(params_from_iter(row), row_id)?);
            } else if ids[i].is_none()
                && let Some(&id) = unscanned.get(&track.path)
            {
                let mut row = values(track, i);
                row.push(Value::Integer(id));
                ids[i] = Some(take_over.query_row(params_from_iter(row), row_id)?);
                // An imported playlist names files that no scan has seen, so without a date.
                t.execute(
                    "UPDATE tracks SET unscanned = 0, first_seen_ms = coalesce(first_seen_ms, ?)
                     WHERE id = ?",
                    [now, id],
                )?;
            }
        }

        let mut insert = t.prepare(
            "INSERT INTO tracks (path, title, album, number, length_ns, album_artist, disc,
                                 compilation, modified_ns, size, position, embedded_art,
                                 folder_art_path, folder_art_hash, folder_art_modified_ns,
                                 folder_art_size, has_title, year, album_artist_sort,
                                 artist_sort, release_type, first_seen_ms)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             RETURNING id, first_seen_ms",
        )?;
        let mut clear_artists = t.prepare("DELETE FROM track_artists WHERE track_id = ?")?;
        let mut artist_row =
            t.prepare("INSERT INTO track_artists (track_id, position, name) VALUES (?, ?, ?)")?;
        let mut clear_genres = t.prepare("DELETE FROM track_genres WHERE track_id = ?")?;
        let mut genre_row =
            t.prepare("INSERT INTO track_genres (track_id, position, name) VALUES (?, ?, ?)")?;
        for (i, track) in tracks.iter().enumerate() {
            let (id, first_seen) = match ids[i] {
                Some(found) => found,
                None => {
                    let mut row = values(track, i);
                    row.push(Value::Integer(now));
                    insert.query_row(params_from_iter(row), row_id)?
                }
            };
            ids[i] = Some((id, first_seen));
            clear_artists.execute([id])?;
            for (position, name) in track.artists.iter().enumerate() {
                artist_row.execute(params![id, position as i64, name])?;
            }
            clear_genres.execute([id])?;
            for (position, name) in track.genres.iter().enumerate() {
                genre_row.execute(params![id, position as i64, name])?;
            }
        }
    }
    t.commit()?;
    Ok(ids
        .into_iter()
        .map(|found| found.map_or(now, |(_, first_seen)| first_seen))
        .collect())
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// A track's columns in the order of `TRACK_COLUMNS`, path first.
fn values(track: &Track, position: usize) -> Vec<Value> {
    let art = track.folder_art.as_ref();
    vec![
        Value::Blob(path_bytes(&track.path).to_vec()),
        Value::Text(track.title.clone()),
        track.album.clone().into(),
        track.number.into(),
        Value::Integer(track.length.as_nanos() as i64),
        track.album_artist.clone().into(),
        track.disc.into(),
        Value::Integer(track.compilation.into()),
        track.stamp.map(|s| s.modified_ns).into(),
        track.stamp.map(|s| s.size as i64).into(),
        Value::Integer(position as i64),
        track.embedded_art.clone().into(),
        art.map(|a| Value::Blob(path_bytes(&a.path).to_vec()))
            .unwrap_or(Value::Null),
        art.map(|a| a.hash.clone()).into(),
        art.and_then(|a| a.stamp).map(|s| s.modified_ns).into(),
        art.and_then(|a| a.stamp).map(|s| s.size as i64).into(),
        Value::Integer(track.has_title.into()),
        track.year.into(),
        track.album_artist_sort.clone().into(),
        track.artist_sort.clone().into(),
        track.release_type.clone().into(),
    ]
}

// File names on Linux are bytes, not always valid UTF-8, so they are stored as they are.
// Windows (later) replaces these two.
#[cfg(unix)]
pub(crate) fn path_bytes(path: &Path) -> &[u8] {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes()
}

#[cfg(unix)]
pub(crate) fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_database() -> Database {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("calando-library-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Database::new(dir.join("library.db"))
    }

    fn track(path: PathBuf) -> Track {
        Track {
            path,
            title: "Title".to_string(),
            has_title: true,
            artists: vec!["One".to_string(), "Two".to_string()],
            album: None,
            album_artist: Some("Album Artist".to_string()),
            number: Some(3),
            disc: Some(2),
            compilation: true,
            length: Duration::from_nanos(4_000_000_123),
            stamp: Some(Stamp {
                modified_ns: 1_700_000_000_123_456_789,
                size: 12345,
            }),
            embedded_art: Some("ab".repeat(32)),
            folder_art: Some(FolderArt {
                path: PathBuf::from("/music/x/cover.jpg"),
                stamp: Some(Stamp {
                    modified_ns: 1_700_000_000_000_000_001,
                    size: 678,
                }),
                hash: "cd".repeat(32),
            }),
            year: Some(1997),
            genres: vec!["Rock".to_string(), "Pop".to_string()],
            album_artist_sort: Some("Artist, Album".to_string()),
            artist_sort: Some("One, The".to_string()),
            release_type: Some("ep; live".to_string()),
            first_seen_ms: None,
        }
    }

    #[test]
    fn found_problems_are_replaced_on_save_and_ignored_ones_kept_until_stopped() {
        let database = temp_database();
        let failed = |path: &str, reason: &str| Failed {
            path: PathBuf::from(path),
            reason: reason.to_string(),
        };
        let found = Found {
            failed: vec![failed("/music/a.mp3", "File is empty")],
            failed_folders: vec![failed("/music/locked", "No permission to open the folder")],
            encodings: vec![scan::Problem {
                folder: PathBuf::from("/music/old"),
                reason: "Old text encoding, read as UTF-8".to_string(),
            }],
        };
        database.save(&[], &found).unwrap();
        let key = Key {
            group: Group::Art,
            subject: b"album\0x\0y".to_vec(),
            reason: "No art".to_string(),
        };
        database.set_ignored(&key, true).unwrap();
        database.set_ignored(&key, true).unwrap();
        let stored = database.load().unwrap();
        assert_eq!(stored.found, found);
        assert_eq!(stored.ignored, HashSet::from([key.clone()]));

        database.save(&[], &Found::default()).unwrap();
        assert_eq!(database.load().unwrap().found, Found::default());
        assert_eq!(database.load().unwrap().ignored.len(), 1);
        database.set_ignored(&key, false).unwrap();
        assert!(database.load().unwrap().ignored.is_empty());
    }

    #[test]
    fn a_file_name_that_is_not_utf8_comes_back_unchanged() {
        use std::os::unix::ffi::OsStringExt;
        let database = temp_database();
        let name = std::ffi::OsString::from_vec(b"/music/caf\xe9 \xff.flac".to_vec());
        let mut tracks = vec![track(PathBuf::from(name))];
        let first_seen = database.save(&tracks, &Found::default()).unwrap();
        tracks[0].first_seen_ms = Some(first_seen[0]);
        assert_eq!(database.load().unwrap().tracks, tracks);
    }

    #[test]
    fn save_refuses_a_database_with_a_newer_schema_version() {
        let database = temp_database();
        database
            .save(&[track(PathBuf::from("/music/a.flac"))], &Found::default())
            .unwrap();
        let db = Connection::open(&database.path).unwrap();
        db.pragma_update(None, "user_version", 99).unwrap();
        drop(db);
        let error = database.save(&[], &Found::default()).unwrap_err();
        assert!(error.contains("newer Calando"), "{error}");
        let db = Connection::open(&database.path).unwrap();
        let count: i64 = db
            .query_row("SELECT count(*) FROM tracks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 1);
    }

    #[test]
    fn a_locked_database_is_reported_and_left_where_it_is() {
        let database = temp_database();
        database
            .save(&[track(PathBuf::from("/music/a.flac"))], &Found::default())
            .unwrap();
        let other = Connection::open(&database.path).unwrap();
        other.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let error = database.load().unwrap_err();
        assert!(error.ends_with("it was left as it is"), "{error}");
        other.execute_batch("ROLLBACK").unwrap();
        assert_eq!(database.load().unwrap().tracks.len(), 1);
    }

    #[test]
    fn a_new_database_opened_twice_at_once_is_made_once() {
        for _ in 0..20 {
            let database = temp_database();
            let open =
                || database.open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE);
            std::thread::scope(|s| {
                let threads: Vec<_> = (0..4).map(|_| s.spawn(|| open().map(|_| ()))).collect();
                for thread in threads {
                    let opened = thread.join().unwrap().map_err(Problem::into_message);
                    assert_eq!(opened, Ok(()));
                }
            });
        }
    }

    #[test]
    fn a_version_1_database_is_upgraded_with_its_tracks_kept() {
        let database = temp_database();
        let old = Database {
            path: database.path.clone(),
            schema: &SCHEMA[..1],
        };
        let db = old
            .open(OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE)
            .ok()
            .unwrap();
        db.execute_batch(
            "INSERT INTO tracks (id, path, title, album, number, length_ns)
                 VALUES (1, CAST('/music/a.flac' AS BLOB), 'A', 'Album', 1, 5000);
             INSERT INTO track_artists VALUES (1, 0, 'Artist');",
        )
        .unwrap();
        drop(db);
        let tracks = database.load().unwrap().tracks;
        let expected = Track {
            path: PathBuf::from("/music/a.flac"),
            title: "A".to_string(),
            has_title: true,
            artists: vec!["Artist".to_string()],
            album: Some("Album".to_string()),
            album_artist: None,
            number: Some(1),
            disc: None,
            compilation: false,
            length: Duration::from_nanos(5000),
            stamp: None,
            embedded_art: None,
            folder_art: None,
            first_seen_ms: tracks[0].first_seen_ms,
            ..Track::default()
        };
        assert!(
            tracks[0].first_seen_ms.is_some(),
            "an upgrade gives old tracks a first-seen time"
        );
        assert_eq!(tracks, [expected]);
        let db = Connection::open(&database.path).unwrap();
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(version, SCHEMA.len() as i64);
    }

    #[test]
    fn setting_aside_twice_in_one_second_keeps_both_files() {
        let database = temp_database();
        std::fs::write(&database.path, "first").unwrap();
        std::fs::write(
            database.path.with_file_name("library.db-journal"),
            "journal",
        )
        .unwrap();
        let first = database.set_aside().unwrap();
        std::fs::write(&database.path, "second").unwrap();
        let second = database.set_aside().unwrap();
        assert_ne!(first, second);
        let folder = database.path.parent().unwrap();
        assert_eq!(
            std::fs::read_to_string(folder.join(&first)).unwrap(),
            "first"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join(&second)).unwrap(),
            "second"
        );
        assert_eq!(
            std::fs::read_to_string(folder.join(format!("{first}-journal"))).unwrap(),
            "journal"
        );
        assert!(!database.path.exists());
    }
}
