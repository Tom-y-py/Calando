use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::library::{now_ms, path_bytes, path_from_bytes};
use crate::m3u::{ByName, Listed};
use crate::scan::Track;

/// A playlist or a folder of the sidebar's tree, as in `docs/design.md` section 8.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: i64,
    /// The folder it is in; none at the top level.
    pub parent: Option<i64>,
    pub name: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Folder,
    Playlist(Vec<Entry>),
}

/// One row of a playlist.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: i64,
    /// Its number in the latest track list, if that holds it.
    pub track: Option<usize>,
    /// The file is gone. A list sent during a scan can lack a track that is not.
    pub missing: bool,
    /// What was last known of the file, for the row of a missing one.
    pub path: PathBuf,
    pub title: String,
    pub artists: Vec<String>,
    pub length: Duration,
    /// Milliseconds since 1970.
    pub added_ms: i64,
}

/// The playlist that entries were last removed from, and their ids and places, for Undo. The
/// rows stay in the database without a place until the next removal, so that a scan in between
/// can still point them at a moved file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Removed {
    playlist: i64,
    entries: Vec<(usize, i64)>,
}

/// The tracks to add, by path: a number could mean another track by the time it arrives.
pub(crate) struct Chosen<'a> {
    pub paths: &'a [PathBuf],
    pub list: &'a [Track],
    pub numbers: &'a HashMap<PathBuf, usize>,
}

/// Why an edit was not made: the owner asked for something that cannot be, or the database
/// could not be written.
pub(crate) enum Refused {
    Because(&'static str),
    Database(rusqlite::Error),
}

impl From<rusqlite::Error> for Refused {
    fn from(e: rusqlite::Error) -> Self {
        Refused::Database(e)
    }
}

type Edit<T> = Result<T, Refused>;

const GONE: Refused = Refused::Because("That playlist or folder no longer exists");
const FOLDER: &str = "folder";
const PLAYLIST: &str = "playlist";

/// The whole tree, each folder followed by what it holds.
pub(crate) fn read(db: &Connection) -> rusqlite::Result<Vec<Node>> {
    let mut entries = read_entries(db)?;
    let mut inside: HashMap<Option<i64>, Vec<Node>> = HashMap::new();
    let mut rows =
        db.prepare("SELECT id, parent, name, kind FROM playlist_nodes ORDER BY place")?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let kind = match row.get::<_, String>(3)?.as_str() {
            FOLDER => Kind::Folder,
            _ => Kind::Playlist(entries.remove(&id).unwrap_or_default()),
        };
        let node = Node {
            id,
            parent: row.get(1)?,
            name: row.get(2)?,
            kind,
        };
        inside.entry(node.parent).or_default().push(node);
    }
    let mut tree = Vec::new();
    let mut waiting = inside.remove(&None).unwrap_or_default();
    waiting.reverse();
    while let Some(node) = waiting.pop() {
        let held = inside.remove(&Some(node.id)).unwrap_or_default();
        waiting.extend(held.into_iter().rev());
        tree.push(node);
    }
    Ok(tree)
}

fn read_entries(db: &Connection) -> rusqlite::Result<HashMap<i64, Vec<Entry>>> {
    let mut artists =
        db.prepare("SELECT name FROM track_artists WHERE track_id = ? ORDER BY position")?;
    let mut rows = db.prepare(
        "SELECT e.playlist, e.id, e.added_ms, t.id, t.path, t.title, t.length_ns,
                t.position IS NULL
         FROM playlist_entries e JOIN tracks t ON t.id = e.track_id
         WHERE e.place IS NOT NULL
         ORDER BY e.playlist, e.place",
    )?;
    let mut rows = rows.query([])?;
    let mut entries: HashMap<i64, Vec<Entry>> = HashMap::new();
    while let Some(row) = rows.next()? {
        entries.entry(row.get(0)?).or_default().push(Entry {
            id: row.get(1)?,
            track: None,
            missing: row.get(7)?,
            path: path_from_bytes(row.get(4)?),
            title: row.get(5)?,
            artists: artists
                .query_map([row.get::<_, i64>(3)?], |row| row.get(0))?
                .collect::<Result<_, _>>()?,
            length: Duration::from_nanos(row.get::<_, i64>(6)?.max(0) as u64),
            added_ms: row.get(2)?,
        });
    }
    Ok(entries)
}

/// Fills in which entries the track list holds, and where. Only a `complete` list, one not sent
/// during a scan, says that a file it lacks is gone.
pub(crate) fn number(nodes: &mut [Node], numbers: &HashMap<PathBuf, usize>, complete: bool) {
    for node in nodes {
        if let Kind::Playlist(entries) = &mut node.kind {
            for entry in entries {
                entry.track = numbers.get(&entry.path).copied();
                entry.missing = entry.track.is_none() && (complete || entry.missing);
            }
        }
    }
}

pub(crate) fn create(
    t: &Transaction,
    folder: bool,
    name: &str,
    parent: Option<i64>,
    tracks: &Chosen,
) -> Edit<i64> {
    let name = named(name)?;
    check_holder(t, parent)?;
    let kind = if folder { FOLDER } else { PLAYLIST };
    let id = t.query_row(
        "INSERT INTO playlist_nodes (kind, name, parent, place)
         VALUES (?1, ?2, ?3, (SELECT COUNT(*) FROM playlist_nodes WHERE parent IS ?3))
         RETURNING id",
        params![kind, name, parent],
        |row| row.get(0),
    )?;
    if !tracks.paths.is_empty() {
        add(t, id, tracks)?;
    }
    Ok(id)
}

pub(crate) fn rename(t: &Transaction, node: i64, name: &str) -> Edit<()> {
    let name = named(name)?;
    match t.execute(
        "UPDATE playlist_nodes SET name = ? WHERE id = ?",
        params![name, node],
    )? {
        0 => Err(GONE),
        _ => Ok(()),
    }
}

/// Deletes a playlist with its entries, or a folder: what that holds moves up into its place.
pub(crate) fn delete(t: &Transaction, node: i64) -> Edit<()> {
    let (_, parent) = kind_and_parent(t, node)?;
    let held = ids_in(t, Some(node))?;
    let mut level = ids_in(t, parent)?;
    if let Some(place) = level.iter().position(|&id| id == node) {
        level.splice(place..=place, held);
    }
    set_level(t, parent, &level)?;
    t.execute("DELETE FROM playlist_entries WHERE playlist = ?", [node])?;
    t.execute("DELETE FROM playlist_nodes WHERE id = ?", [node])?;
    Ok(())
}

/// Moves a playlist or folder to place `place` in a folder, or at the top level with none; a
/// place past the end is the end.
pub(crate) fn move_node(t: &Transaction, node: i64, to: Option<i64>, place: usize) -> Edit<()> {
    let (_, from) = kind_and_parent(t, node)?;
    check_holder(t, to)?;
    let mut above = to;
    while let Some(id) = above {
        if id == node {
            return Err(Refused::Because("A folder cannot be moved into itself"));
        }
        above = kind_and_parent(t, id)?.1;
    }
    let mut old = ids_in(t, from)?;
    old.retain(|&id| id != node);
    set_level(t, from, &old)?;
    let mut new = ids_in(t, to)?;
    new.retain(|&id| id != node);
    new.insert(place.min(new.len()), node);
    set_level(t, to, &new)
}

/// Adds tracks to the end of a playlist.
pub(crate) fn add(t: &Transaction, playlist: i64, tracks: &Chosen) -> Edit<()> {
    check_playlist(t, playlist)?;
    let rows: Vec<i64> = (tracks.paths.iter())
        .map(|path| track_id(t, path, tracks))
        .collect::<Edit<_>>()?;
    Ok(add_rows(t, playlist, &rows)?)
}

/// Puts rows of `tracks` at the end of a playlist.
fn add_rows(t: &Transaction, playlist: i64, rows: &[i64]) -> rusqlite::Result<()> {
    let end = entry_ids(t, playlist)?.len();
    let now = now_ms();
    let mut add = t.prepare(
        "INSERT INTO playlist_entries (playlist, place, track_id, added_ms) VALUES (?, ?, ?, ?)",
    )?;
    for (place, id) in (end..).zip(rows) {
        add.execute(params![playlist, place as i64, id, now])?;
    }
    Ok(())
}

/// Makes a playlist of what a file lists. An entry stands for the library track at its path;
/// or for the missing file that was there; or for the only track with its file name; or else it
/// stays as a missing file. Gives the playlist's id, its name ("Mix (2)" when there is a "Mix"
/// already) and how many entries are library tracks.
pub(crate) fn import(
    t: &Transaction,
    name: &str,
    folder: Option<i64>,
    entries: &[Listed],
    list: &[Track],
    numbers: &HashMap<PathBuf, usize>,
) -> Edit<(i64, String, usize)> {
    let name = named(name)?;
    let taken: HashSet<String> = t
        .prepare("SELECT name FROM playlist_nodes")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let numbered = (2..).map(|n| format!("{name} ({n})"));
    let free = std::iter::once(name.to_string())
        .chain(numbered)
        .find(|name| !taken.contains(name))
        .unwrap_or_default();
    let none = Chosen {
        paths: &[],
        list: &[],
        numbers: &HashMap::new(),
    };
    let id = create(t, false, &free, folder, &none)?;
    let by_name = ByName::new(list);
    let mut found = 0;
    let mut rows = Vec::with_capacity(entries.len());
    for entry in entries {
        let mut track = entry.at_path(|path| numbers.get(path).copied());
        if track.is_none() {
            let mut gone = None;
            for path in entry.paths() {
                gone = gone.or(scanned_row(t, path)?);
            }
            if let Some(row) = gone {
                rows.push(row);
                continue;
            }
            track = by_name.track(entry);
        }
        rows.push(match track.and_then(|n| list.get(n)) {
            Some(track) => {
                found += 1;
                let seen = Some(now_ms());
                track_row(
                    t,
                    &track.path,
                    &track.title,
                    &track.artists,
                    track.length,
                    seen,
                )?
            }
            None => track_row(
                t,
                entry.best_path(),
                &entry.title,
                entry.artist.as_slice(),
                entry.length,
                None,
            )?,
        });
    }
    add_rows(t, id, &rows)?;
    Ok((id, free, found))
}

/// Removes entries by id. None if the playlist holds none of them.
pub(crate) fn remove(t: &Transaction, playlist: i64, entries: &[i64]) -> Edit<Option<Removed>> {
    check_playlist(t, playlist)?;
    let ids = entry_ids(t, playlist)?.into_iter().enumerate();
    let (removed, kept): (Vec<_>, Vec<_>) = ids.partition(|(_, id)| entries.contains(id));
    if removed.is_empty() {
        return Ok(None);
    }
    t.execute("DELETE FROM playlist_entries WHERE place IS NULL", [])?;
    for (_, id) in &removed {
        t.execute(
            "UPDATE playlist_entries SET place = NULL WHERE id = ?",
            [id],
        )?;
    }
    let kept: Vec<i64> = kept.into_iter().map(|(_, id)| id).collect();
    set_entries(t, &kept)?;
    Ok(Some(Removed {
        playlist,
        entries: removed,
    }))
}

pub(crate) fn undo(t: &Transaction, removed: &Removed) -> Edit<()> {
    check_playlist(t, removed.playlist)?;
    let mut ids = entry_ids(t, removed.playlist)?;
    for &(place, id) in &removed.entries {
        ids.insert(place.min(ids.len()), id);
    }
    set_entries(t, &ids)?;
    Ok(())
}

/// Moves an entry to place `to` of its playlist; a place past the end is the end.
pub(crate) fn move_entry(t: &Transaction, playlist: i64, entry: i64, to: usize) -> Edit<()> {
    check_playlist(t, playlist)?;
    let mut ids = entry_ids(t, playlist)?;
    if let Some(from) = ids.iter().position(|&id| id == entry) {
        ids.remove(from);
        ids.insert(to.min(ids.len()), entry);
        set_entries(t, &ids)?;
    }
    Ok(())
}

fn named(name: &str) -> Edit<&str> {
    match name.trim() {
        "" => Err(Refused::Because("A playlist or folder needs a name")),
        name => Ok(name),
    }
}

fn kind_and_parent(t: &Transaction, node: i64) -> Edit<(String, Option<i64>)> {
    t.query_row(
        "SELECT kind, parent FROM playlist_nodes WHERE id = ?",
        [node],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or(GONE)
}

fn check_holder(t: &Transaction, parent: Option<i64>) -> Edit<()> {
    match parent {
        Some(id) if kind_and_parent(t, id)?.0 != FOLDER => {
            Err(Refused::Because("Only a folder can hold playlists"))
        }
        _ => Ok(()),
    }
}

fn check_playlist(t: &Transaction, id: i64) -> Edit<()> {
    match kind_and_parent(t, id)?.0 == PLAYLIST {
        true => Ok(()),
        false => Err(Refused::Because("A folder holds playlists, not tracks")),
    }
}

fn ids_in(t: &Transaction, parent: Option<i64>) -> rusqlite::Result<Vec<i64>> {
    t.prepare("SELECT id FROM playlist_nodes WHERE parent IS ? ORDER BY place")?
        .query_map([parent], |row| row.get(0))?
        .collect()
}

fn set_level(t: &Transaction, parent: Option<i64>, ids: &[i64]) -> Edit<()> {
    let mut set = t.prepare("UPDATE playlist_nodes SET parent = ?, place = ? WHERE id = ?")?;
    for (place, id) in ids.iter().enumerate() {
        set.execute(params![parent, place as i64, id])?;
    }
    Ok(())
}

fn entry_ids(t: &Transaction, playlist: i64) -> rusqlite::Result<Vec<i64>> {
    t.prepare(
        "SELECT id FROM playlist_entries
         WHERE playlist = ? AND place IS NOT NULL ORDER BY place",
    )?
    .query_map([playlist], |row| row.get(0))?
    .collect()
}

fn set_entries(t: &Transaction, ids: &[i64]) -> rusqlite::Result<()> {
    let mut set = t.prepare("UPDATE playlist_entries SET place = ? WHERE id = ?")?;
    for (place, id) in ids.iter().enumerate() {
        set.execute(params![place as i64, id])?;
    }
    Ok(())
}

/// The row of a file that a scan has seen, also when it is gone now.
fn scanned_row(t: &Transaction, path: &Path) -> rusqlite::Result<Option<i64>> {
    t.prepare_cached("SELECT id FROM tracks WHERE path = ? AND NOT unscanned")?
        .query_row([path_bytes(path)], |row| row.get(0))
        .optional()
}

pub(crate) fn known_row(t: &Transaction, path: &Path) -> rusqlite::Result<Option<i64>> {
    t.prepare_cached("SELECT id FROM tracks WHERE path = ?")?
        .query_row([path_bytes(path)], |row| row.get(0))
        .optional()
}

fn track_id(t: &Transaction, path: &Path, chosen: &Chosen) -> Edit<i64> {
    if let Some(id) = known_row(t, path)? {
        return Ok(id);
    }
    let Some(track) = chosen.numbers.get(path).and_then(|&n| chosen.list.get(n)) else {
        return Err(Refused::Because("That track is no longer in the library"));
    };
    Ok(track_row(
        t,
        path,
        &track.title,
        &track.artists,
        track.length,
        Some(now_ms()),
    )?)
}

/// The track's row. A scan that could not open every music folder stores nothing, and an
/// imported playlist can name any file, so there may be none yet: then it gets one marked
/// `unscanned`, which the next stored scan that finds the file fills in or, for a moved file,
/// replaces with the row the file had. `first_seen` is none for a file that was never seen.
pub(crate) fn track_row(
    t: &Transaction,
    path: &Path,
    title: &str,
    artists: &[String],
    length: Duration,
    first_seen: Option<i64>,
) -> rusqlite::Result<i64> {
    if let Some(id) = known_row(t, path)? {
        return Ok(id);
    }
    let mut add = t.prepare_cached(
        "INSERT INTO tracks (path, title, length_ns, first_seen_ms, unscanned)
         VALUES (?, ?, ?, ?, 1) RETURNING id",
    )?;
    let id = add.query_row(
        params![
            path_bytes(path),
            title,
            length.as_nanos() as i64,
            first_seen
        ],
        |row| row.get(0),
    )?;
    for (position, name) in artists.iter().enumerate() {
        t.prepare_cached("INSERT INTO track_artists (track_id, position, name) VALUES (?, ?, ?)")?
            .execute(params![id, position as i64, name])?;
    }
    Ok(id)
}
