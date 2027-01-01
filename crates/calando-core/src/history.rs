//! The plays: when a track counts as played, and the plays the database keeps
//! (docs/build-plan.md, milestone 5).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::library::path_from_bytes;
use crate::playlists::{known_row, track_row};
use crate::scan::Track;

/// How many tracks the History list shows.
pub(crate) const SHOWN: usize = 50;
const ALWAYS_COUNTS: Duration = Duration::from_secs(4 * 60);

/// Whether a track of this length counts as played once `heard` of it was heard: half of it or
/// 4 minutes, whichever comes first. A length of zero is one that is not known.
pub fn counts(heard: Duration, length: Duration) -> bool {
    let enough = match length / 2 {
        Duration::ZERO => ALWAYS_COUNTS,
        half => half.min(ALWAYS_COUNTS),
    };
    heard >= enough
}

/// The time a play count covers. Months and years begin at midnight, local time.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Span {
    #[default]
    Month,
    Year,
    AllTime,
}

impl Span {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Span::Month => "month",
            Span::Year => "year",
            Span::AllTime => "all",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Span::Month, Span::Year, Span::AllTime]
            .into_iter()
            .find(|s| s.name() == name)
    }
}

/// What a play came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Origin {
    /// Picked by hand: a track of any list, one added to the queue, or an artist.
    #[default]
    Chosen,
    /// An album that was started.
    Album,
    /// A playlist or folder that was started, by id.
    Playlist(i64),
    /// Nobody picked it: the shuffled library after an album came to it, or the list of a track
    /// that was picked, such as the Tracks tab, went on to it.
    Automatic,
}

impl Origin {
    /// Its name in the database, and the playlist.
    pub(crate) fn stored(self) -> (&'static str, Option<i64>) {
        match self {
            Origin::Chosen => ("chosen", None),
            Origin::Album => ("album", None),
            Origin::Playlist(id) => ("playlist", Some(id)),
            Origin::Automatic => ("automatic", None),
        }
    }

    pub(crate) fn from_stored(name: &str, playlist: Option<i64>) -> Self {
        match (name, playlist) {
            ("album", _) => Origin::Album,
            ("playlist", Some(id)) => Origin::Playlist(id),
            ("automatic", _) => Origin::Automatic,
            _ => Origin::Chosen,
        }
    }
}

/// An album or playlist that was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// The album that holds this track.
    AlbumOf(usize),
    /// A playlist or folder, by id. It may be deleted since.
    Playlist(i64),
}

/// The plays Home shows, the last first. Tracks are numbers in the track list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecentPlays {
    /// Each track whose play was not automatic.
    pub chosen: Vec<usize>,
    pub started: Vec<Started>,
}

/// One playing of the queue's track, from its start until another starts.
#[derive(Debug, Default)]
pub(crate) struct Listening {
    pub path: PathBuf,
    /// The track's database row, once known. A file renamed while it plays keeps it.
    pub row: Option<i64>,
    pub origin: Origin,
    /// As the track list last had it.
    pub track: Option<Track>,
    /// Heard before the player last opened the file: before a restart or a lost output.
    pub before: Duration,
    /// When it counted as played, in milliseconds since 1970.
    pub counted_ms: Option<i64>,
}

/// A play to store.
#[derive(Debug, Clone)]
pub(crate) struct Play {
    pub path: PathBuf,
    pub row: Option<i64>,
    pub origin: Origin,
    pub track: Option<Track>,
    pub at_ms: i64,
}

/// A play as listed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Played {
    pub path: PathBuf,
    pub at_ms: i64,
}

pub(crate) fn add(t: &Transaction, plays: &[Play]) -> rusqlite::Result<()> {
    for play in plays {
        // A row made for a file no scan had seen may have given way to the file's own since.
        let kept = match play.row {
            Some(row) => t
                .query_row("SELECT id FROM tracks WHERE id = ?", [row], |r| r.get(0))
                .optional()?,
            None => None,
        };
        let row = match (kept, &play.track) {
            (Some(row), _) => Some(row),
            (None, Some(track)) => Some(track_row(
                t,
                &play.path,
                &track.title,
                &track.artists,
                track.length,
                Some(play.at_ms),
            )?),
            (None, None) => known_row(t, &play.path)?,
        };
        if let Some(row) = row {
            let (origin, playlist) = play.origin.stored();
            t.execute(
                "INSERT INTO plays (track_id, played_ms, origin, playlist) VALUES (?, ?, ?, ?)",
                params![row, play.at_ms, origin, playlist],
            )?;
        }
    }
    Ok(())
}

/// The newest play, then the last play before it of each track, newest first: the newest can be
/// of the track still playing, whose earlier play is then the one shown. Only tracks the
/// library holds, and in the order they were stored, so a clock set back does not mix them up.
///
/// It is read after every play, so it goes back from the newest and stops at the limit: grouping
/// the plays by track took 80 ms with 100,000 of them (step 5.11).
pub(crate) fn read(db: &Connection) -> rusqlite::Result<Vec<Played>> {
    db.prepare(
        "SELECT t.path, p.played_ms FROM plays p JOIN tracks t ON t.id = p.track_id
         WHERE (t.position IS NOT NULL OR t.unscanned)
         AND (p.id = (SELECT MAX(id) FROM plays) OR NOT EXISTS (
             SELECT 1 FROM plays later WHERE later.track_id = p.track_id
             AND later.id > p.id AND later.id < (SELECT MAX(id) FROM plays)))
         ORDER BY p.id DESC LIMIT ?",
    )?
    .query_map([SHOWN as i64 + 1], |row| {
        Ok(Played {
            path: path_from_bytes(row.get(0)?),
            at_ms: row.get(1)?,
        })
    })?
    .collect()
}

/// Plays without an origin are older than origins: they count as chosen.
pub(crate) fn recent(
    db: &Connection,
    numbers: &HashMap<PathBuf, usize>,
) -> rusqlite::Result<RecentPlays> {
    let mut recent = RecentPlays::default();
    let mut rows = db.prepare(
        "SELECT t.path, MAX(p.id) AS last FROM plays p JOIN tracks t ON t.id = p.track_id
         WHERE p.origin IS NULL OR p.origin <> 'automatic'
         GROUP BY p.track_id ORDER BY last DESC",
    )?;
    let rows = rows.query_map([], |row| Ok(path_from_bytes(row.get(0)?)))?;
    for path in rows {
        recent.chosen.extend(numbers.get(&path?));
    }
    let mut rows = db.prepare(
        "SELECT p.playlist, t.path, MAX(p.id) AS last FROM plays p JOIN tracks t ON t.id = p.track_id
         WHERE p.origin IN ('album', 'playlist')
         GROUP BY p.origin, CASE p.origin WHEN 'playlist' THEN p.playlist ELSE p.track_id END
         ORDER BY last DESC",
    )?;
    let rows = rows.query_map([], |row| {
        Ok((row.get::<_, Option<i64>>(0)?, path_from_bytes(row.get(1)?)))
    })?;
    for row in rows {
        let (playlist, path) = row?;
        recent.started.extend(match playlist {
            Some(id) => Some(Started::Playlist(id)),
            None => numbers.get(&path).map(|&track| Started::AlbumOf(track)),
        });
    }
    Ok(recent)
}

/// Each track played in the span with its number of plays, most first; with as many, the one
/// played last comes first.
pub(crate) fn count(
    db: &Connection,
    span: Span,
    now_ms: i64,
    numbers: &HashMap<PathBuf, usize>,
) -> rusqlite::Result<Vec<(usize, usize)>> {
    let start = match span {
        Span::Month => Some("start of month"),
        Span::Year => Some("start of year"),
        Span::AllTime => None,
    };
    let since: i64 = match start {
        Some(start) => db.query_row(
            "SELECT CAST(strftime('%s', ?, 'unixepoch', 'localtime', ?, 'utc') AS INTEGER) * 1000",
            params![now_ms.div_euclid(1000), start],
            |row| row.get(0),
        )?,
        None => i64::MIN,
    };
    let mut rows = db.prepare(
        "SELECT t.path, COUNT(*) FROM plays p JOIN tracks t ON t.id = p.track_id
         WHERE p.played_ms >= ?
         GROUP BY p.track_id ORDER BY COUNT(*) DESC, MAX(p.id) DESC",
    )?;
    let rows = rows.query_map([since], |row| {
        Ok((path_from_bytes(row.get(0)?), row.get::<_, i64>(1)?))
    })?;
    let mut counts = Vec::new();
    for row in rows {
        let (path, plays) = row?;
        if let Some(&number) = numbers.get(&path) {
            counts.push((number, plays as usize));
        }
    }
    Ok(counts)
}
