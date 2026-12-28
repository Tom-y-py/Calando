//! The sidebar's playlist tree and the playlist page (docs/design.md sections 8 and 14), made
//! from the core's playlists, and the commands their items send.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use calando_core::Track;
use calando_core::control::{self, Command, Entry, Kind, Node};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::album::{spoken_time, time};
use crate::grid::Grid;
use crate::rows::{AlbumLookup, ArtImages, OnDemand, Rows};
use crate::{AppWindow, PlaylistRow, TreeRow};

/// The side of the page's cover.
const COVER: u32 = 220;

pub struct Playlists {
    nodes: Arc<Vec<Node>>,
    closed: HashSet<i64>,
    tree: Rc<VecModel<TreeRow>>,
    tree_ids: Vec<i64>,
    /// The playlist whose page was shown last.
    page: Option<i64>,
    model: Rc<OnDemand<Lines>>,
    /// Art of the covers shown: four, or one.
    covers: Vec<String>,
    /// The one cover in full size, with its art's hash.
    big: Option<(String, Image)>,
    shown: Option<(usize, usize)>,
    current: Option<usize>,
    /// What the queue plays from.
    playing_from: String,
    /// The playlist it is, kept when that one is renamed.
    playing: Option<i64>,
    /// The playlist played last from here, with its name: names alone can be shared.
    asked: Option<(i64, String)>,
    /// The track removed last, and whether Undo was pressed for it. Undo gives it the same id.
    removed: Option<i64>,
    undoing: bool,
}

/// Where the page's selected track is after a change.
pub struct Line {
    pub line: i32,
    pub take_focus: bool,
}

impl Playlists {
    pub fn new(app: &AppWindow) -> Self {
        let model = OnDemand::new(Lines::default());
        let tree = Rc::new(VecModel::default());
        app.set_playlist_rows(ModelRc::from(model.clone()));
        app.set_tree_rows(ModelRc::from(tree.clone()));
        Playlists {
            nodes: Arc::default(),
            closed: HashSet::new(),
            tree,
            tree_ids: Vec::new(),
            page: None,
            model,
            covers: Vec::new(),
            big: None,
            shown: None,
            current: None,
            playing_from: String::new(),
            playing: None,
            asked: None,
            removed: None,
            undoing: false,
        }
    }

    fn node(&self, id: i64) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn has(&self, id: i64) -> bool {
        self.node(id)
            .is_some_and(|n| matches!(n.kind, Kind::Playlist(_)))
    }

    pub fn name(&self, id: i64) -> String {
        self.node(id).map(|n| n.name.clone()).unwrap_or_default()
    }

    fn entries(&self, id: i64) -> &[Entry] {
        match self.node(id).map(|n| &n.kind) {
            Some(Kind::Playlist(entries)) => entries,
            _ => &[],
        }
    }

    /// New playlists from the core. Gives the tree line the selected one went to.
    pub fn set_nodes(&mut self, nodes: Arc<Vec<Node>>, selected: i32) -> i32 {
        self.nodes = nodes;
        if self.playing.is_none() {
            self.playing = self.named(&self.playing_from);
        }
        self.fill_tree(selected)
    }

    /// Opens or closes a folder of the tree.
    pub fn toggle(&mut self, id: i64, selected: i32) -> i32 {
        if !self.closed.remove(&id) {
            self.closed.insert(id);
        }
        self.fill_tree(selected)
    }

    fn fill_tree(&mut self, selected: i32) -> i32 {
        let was = self.tree_ids.get(selected.max(0) as usize).copied();
        // Each folder's depth and line, and whether what it holds shows.
        let mut folders: HashMap<i64, (i32, i32, bool)> = HashMap::new();
        let mut rows = Vec::new();
        self.tree_ids.clear();
        for node in self.nodes.iter() {
            let (depth, parent, shows) = match node.parent.and_then(|p| folders.get(&p)) {
                Some(&(depth, line, open)) => (depth + 1, line, open),
                None => (0, -1, true),
            };
            let folder = node.kind == Kind::Folder;
            let open = !self.closed.contains(&node.id);
            if folder {
                folders.insert(node.id, (depth, rows.len() as i32, shows && open));
            }
            if shows {
                self.tree_ids.push(node.id);
                rows.push(TreeRow {
                    id: node.id as i32,
                    name: node.name.as_str().into(),
                    folder,
                    open,
                    depth,
                    parent,
                    spoken: self.spoken(node, open).into(),
                });
            }
        }
        // Line by line: lines replaced all at once are not gone yet when the new ones take focus,
        // and would take it with them.
        while self.tree.row_count() > rows.len() {
            self.tree.remove(self.tree.row_count() - 1);
        }
        for (i, row) in rows.into_iter().enumerate() {
            if i < self.tree.row_count() {
                self.tree.set_row_data(i, row);
            } else {
                self.tree.push(row);
            }
        }
        was.and_then(|id| self.tree_ids.iter().position(|&x| x == id))
            .map_or(selected, |line| line as i32)
    }

    fn spoken(&self, node: &Node, open: bool) -> String {
        match &node.kind {
            Kind::Playlist(entries) => {
                format!("{}, playlist, {}", node.name, tracks_text(entries.len()))
            }
            Kind::Folder => {
                let inside = |n: &&Node| n.parent == Some(node.id) && n.kind != Kind::Folder;
                let count = self.nodes.iter().filter(inside).count();
                format!(
                    "{}, folder, {}, {count} {}",
                    node.name,
                    if open { "expanded" } else { "collapsed" },
                    if count == 1 { "playlist" } else { "playlists" }
                )
            }
        }
    }

    /// The folder a new playlist goes into: the tree's selected line, when it is one.
    pub fn folder_at(&self, line: i32) -> Option<i64> {
        let id = *self.tree_ids.get(usize::try_from(line).ok()?)?;
        (self.node(id)?.kind == Kind::Folder).then_some(id)
    }

    /// "New playlist", or "New playlist 2" when there is one.
    pub fn new_name(&self) -> String {
        let taken = |name: &str| self.nodes.iter().any(|n| n.name == name);
        let mut name = "New playlist".to_string();
        let mut n = 1;
        while taken(&name) {
            n += 1;
            name = format!("New playlist {n}");
        }
        name
    }

    /// Shows a playlist's page. False when there is no such playlist.
    pub fn show(&mut self, app: &AppWindow, grid: &mut Grid, id: i64) -> bool {
        if !self.has(id) {
            return false;
        }
        self.page = Some(id);
        self.fill(app, grid);
        true
    }

    /// The page again after a change. The selected track is followed to its new place; one that
    /// is gone leaves the line to the next track. None when the playlist is gone.
    pub fn refresh(&mut self, app: &AppWindow, grid: &mut Grid) -> Option<Line> {
        self.page.filter(|&id| self.has(id))?;
        let ids = |lines: &Lines| lines.entries.iter().map(|e| e.id).collect::<Vec<_>>();
        let old = ids(&self.model.state());
        self.fill(app, grid);
        let new = ids(&self.model.state());
        let selected = app.get_playlist_selected().max(0);
        let back = new.iter().position(|&id| Some(id) == self.removed);
        if let Some(line) = back.filter(|_| self.undoing) {
            self.undoing = false;
            self.removed = None;
            return Some(Line {
                line: line as i32,
                take_focus: true,
            });
        }
        let line = old
            .get(selected as usize)
            .and_then(|id| new.iter().position(|x| x == id))
            .map_or(selected, |line| line as i32);
        Some(Line {
            line,
            take_focus: false,
        })
    }

    fn fill(&mut self, app: &AppWindow, grid: &mut Grid) {
        let Some(id) = self.page else { return };
        let tracks = grid.tracks().clone();
        let entries = checked(self.entries(id), &tracks);
        let lookup = grid.lookup();
        let numbers = || entries.iter().filter_map(|e| e.track);
        self.covers = covers(numbers().filter_map(|t| lookup.art(t)));
        let length: Duration = entries
            .iter()
            .filter(|e| !e.missing)
            .map(|e| e.length)
            .sum();
        app.set_playlist_id(id as i32);
        app.set_playlist_name(self.name(id).into());
        app.set_playlist_totals(match entries.len() {
            0 => tracks_text(0).into(),
            n => format!("{}, {}", tracks_text(n), control::length_text(length)).into(),
        });
        app.set_playlist_can_play(numbers().next().is_some());
        let art = ArtImages::of(grid, &lookup, numbers());
        let current = self.current;
        self.model.reset(|lines| {
            *lines = Lines {
                tracks,
                lookup,
                entries,
                art,
                current,
            }
        });
        self.show_covers(app, grid);
        self.show_current(app);
        self.want(grid);
    }

    fn show_covers(&mut self, app: &AppWindow, grid: &Grid) {
        if let [hash] = &self.covers[..]
            && self.big.as_ref().is_none_or(|(big, _)| big != hash)
        {
            // A thumbnail is too small for the whole tile: it shows until the original is read.
            let art = grid
                .albums()
                .iter()
                .filter_map(|a| a.art.as_ref())
                .find(|art| &art.hash == hash)
                .cloned();
            let w = app.as_weak();
            std::thread::spawn(move || {
                let Some(art) = art else { return };
                let Some((width, height, rgba)) = control::read_big_art(&art, COVER) else {
                    return;
                };
                let _ = w.upgrade_in_event_loop(move |app| {
                    let pixels =
                        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, width, height);
                    let image = Image::from_rgba8(pixels);
                    crate::with_playlists(|p| p.big_read(&app, art.hash, image));
                });
            });
        }
        let images: Vec<Image> = match (&self.covers[..], &self.big) {
            ([hash], Some((big, image))) if big == hash => vec![image.clone()],
            (hashes, _) => hashes
                .iter()
                .map(|hash| grid.art_for(Some(hash)).0)
                .collect(),
        };
        app.set_playlist_covers(ModelRc::from(Rc::new(VecModel::from(images))));
    }

    fn big_read(&mut self, app: &AppWindow, hash: String, image: Image) {
        if self.covers == [hash.clone()] {
            app.set_playlist_covers(ModelRc::from(Rc::new(VecModel::from(vec![image.clone()]))));
            self.big = Some((hash, image));
        }
    }

    /// Rows `first` to `last` are on screen; `None` while the page is not shown.
    pub fn rows_shown(&mut self, grid: &mut Grid, shown: Option<(usize, usize)>) {
        self.shown = shown;
        self.want(grid);
    }

    fn want(&self, grid: &mut Grid) {
        let mut hashes = Vec::new();
        if let Some((first, last)) = self.shown {
            let lines = self.model.state();
            hashes.extend(self.covers.iter().cloned());
            let end = (last + 2).min(lines.count());
            for line in first.saturating_sub(1).min(end)..end {
                hashes.extend(lines.art_of(line).map(str::to_string));
            }
        }
        hashes.sort();
        hashes.dedup();
        grid.set_playlist_art(hashes);
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&mut self, app: &AppWindow, grid: &Grid, hash: &str) {
        self.model.change(|lines| {
            if !lines.art.update(grid, hash) {
                return Vec::new();
            }
            (0..lines.count())
                .filter(|&line| lines.art_of(line) == Some(hash))
                .collect()
        });
        if self.covers.iter().any(|h| h == hash) {
            self.show_covers(app, grid);
        }
    }

    pub fn set_current(&mut self, app: &AppWindow, track: Option<usize>) {
        if track == self.current {
            return;
        }
        self.current = track;
        self.model.change(|lines| {
            let old = std::mem::replace(&mut lines.current, track);
            let marked = |e: &Entry| e.track.is_some() && (e.track == old || e.track == track);
            (0..lines.entries.len())
                .filter(|&line| marked(&lines.entries[line]))
                .collect()
        });
        self.show_current(app);
    }

    pub fn set_playing_from(&mut self, app: &AppWindow, name: &str) {
        if self.playing_from != name {
            self.playing_from = name.to_string();
            self.playing = match &self.asked {
                Some((id, asked)) if asked == name => Some(*id),
                _ => self.named(name),
            };
            self.show_current(app);
        }
    }

    fn named(&self, name: &str) -> Option<i64> {
        let playlist = |n: &&Node| n.name == name && n.kind != Kind::Folder;
        self.nodes.iter().find(playlist).map(|n| n.id)
    }

    /// Play is Pause only while the queue plays from this playlist: its tracks can also play
    /// from their album.
    fn show_current(&self, app: &AppWindow) {
        let plays = self.page.is_some()
            && self.page == self.playing
            && self.current.is_some()
            && (self.model.state().entries.iter()).any(|e| e.track == self.current);
        app.set_playlist_has_current(plays);
    }

    /// Plays a playlist from its first track.
    pub fn play(&mut self, tracks: &[Track], id: i64) -> Option<Command> {
        let entries = checked(self.entries(id), tracks);
        self.play_from(id, &entries, None)
    }

    /// Play on the page: Pause while it plays, Resume when paused on it, else from the start.
    pub fn play_pause(&mut self, app: &AppWindow) -> Option<Command> {
        if app.get_playlist_has_current() {
            return Some(match app.get_playing() {
                true => Command::Pause,
                false => Command::Resume,
            });
        }
        {
            let entries = self.model.state().entries.clone();
            self.play_from(self.page?, &entries, None)
        }
    }

    pub fn play_all(&mut self) -> Option<Command> {
        {
            let entries = self.model.state().entries.clone();
            self.play_from(self.page?, &entries, None)
        }
    }

    pub fn play_row(&mut self, row: usize) -> Option<Command> {
        let entries = self.model.state().entries.clone();
        self.play_from(self.page?, &entries, Some(row))
    }

    /// Missing files are left out.
    fn play_from(&mut self, id: i64, entries: &[Entry], row: Option<usize>) -> Option<Command> {
        let start = match row {
            Some(row) => {
                entries.get(row)?.track?;
                Some(entries[..row].iter().filter(|e| e.track.is_some()).count())
            }
            None => None,
        };
        let tracks: Vec<usize> = entries.iter().filter_map(|e| e.track).collect();
        if tracks.is_empty() {
            return None;
        }
        let name = self.name(id);
        self.asked = Some((id, name.clone()));
        if self.playing_from == name {
            self.playing = Some(id);
        }
        Some(Command::PlayList {
            name,
            tracks,
            start,
        })
    }

    pub fn add_all(&self, tracks: &[Track], id: i64) -> Option<Command> {
        let entries = checked(self.entries(id), tracks);
        let tracks: Vec<usize> = entries.iter().filter_map(|e| e.track).collect();
        (!tracks.is_empty()).then_some(Command::AddToQueue(tracks))
    }

    /// The entry in a row of the page.
    pub fn entry(&self, row: usize) -> Option<Entry> {
        self.model.state().entries.get(row).cloned()
    }

    /// Removes the track in a row, with what the status strip says about it.
    pub fn remove(&mut self, row: usize) -> Option<(Command, String)> {
        let playlist = self.page?;
        let lines = self.model.state();
        let entry = lines.entries.get(row)?;
        let text = format!(
            "Removed {} from {}",
            lines.title(entry),
            self.name(playlist)
        );
        let entries = vec![entry.id];
        drop(lines);
        self.removed = Some(entries[0]);
        self.undoing = false;
        Some((Command::RemoveFromPlaylist { playlist, entries }, text))
    }

    /// The next change puts the tracks removed last back, and focus goes to them.
    pub fn undo(&mut self) -> Command {
        self.undoing = true;
        Command::UndoRemove
    }

    pub fn move_track(&self, from: usize, to: usize) -> Option<Command> {
        Some(Command::MoveInPlaylist {
            playlist: self.page?,
            entry: self.model.state().entries.get(from)?.id,
            to,
        })
    }

    /// "42 tracks. Your music files are not touched."
    pub fn delete_text(&self, id: i64) -> String {
        format!(
            "{}. Your music files are not touched.",
            tracks_text(self.entries(id).len())
        )
    }
}

/// The entries numbered for this track list: a new list arrives before the playlists numbered
/// for it.
fn checked(entries: &[Entry], tracks: &[Track]) -> Vec<Entry> {
    let mut entries = entries.to_vec();
    let mut numbers: Option<HashMap<&Path, usize>> = None;
    for entry in &mut entries {
        let Some(n) = entry.track else { continue };
        if tracks.get(n).is_none_or(|t| t.path != entry.path) {
            let numbers = numbers.get_or_insert_with(|| {
                let numbered = tracks.iter().enumerate();
                numbered.map(|(n, t)| (t.path.as_path(), n)).collect()
            });
            entry.track = numbers.get(entry.path.as_path()).copied();
        }
    }
    entries
}

/// The covers of the first four albums with art, or of the first when there are fewer. `art` is
/// each track's art in playlist order.
fn covers<'a>(art: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut covers: Vec<String> = Vec::new();
    for hash in art {
        if !covers.iter().any(|h| h == hash) {
            covers.push(hash.to_string());
            if covers.len() == 4 {
                return covers;
            }
        }
    }
    covers.truncate(1);
    covers
}

fn tracks_text(n: usize) -> String {
    match n {
        1 => "1 track".to_string(),
        n => format!("{} tracks", crate::thousands(n)),
    }
}

/// The page's rows, made when Slint asks for them.
#[derive(Default)]
struct Lines {
    tracks: Arc<Vec<Track>>,
    lookup: Rc<AlbumLookup>,
    entries: Vec<Entry>,
    art: ArtImages,
    current: Option<usize>,
}

impl Lines {
    fn art_of(&self, line: usize) -> Option<&str> {
        self.lookup.art(self.entries.get(line)?.track?)
    }

    fn title<'a>(&'a self, entry: &'a Entry) -> &'a str {
        match entry.track.and_then(|n| self.tracks.get(n)) {
            Some(track) => &track.title,
            None => &entry.title,
        }
    }
}

impl Rows for Lines {
    type Row = PlaylistRow;

    fn count(&self) -> usize {
        self.entries.len()
    }

    fn row(&self, row: usize) -> Option<PlaylistRow> {
        let entry = self.entries.get(row)?;
        let track = entry.track.and_then(|n| self.tracks.get(n));
        let (art, art_state) = self.art.get(self.art_of(row));
        Some(PlaylistRow {
            number: (row + 1).to_string().into(),
            title: self.title(entry).into(),
            artist: match track {
                Some(track) => control::artist_text(track).into(),
                None => entry.artists.join(", ").into(),
            },
            album: entry
                .track
                .map(|n| self.lookup.title(n))
                .unwrap_or_default(),
            added: date(entry.added_ms).into(),
            time: time(entry.length).into(),
            spoken_time: spoken_time(entry.length).into(),
            art,
            art_state,
            playing: entry.track.is_some() && entry.track == self.current,
            missing: entry.missing,
        })
    }
}

/// "2026-12-28", in the computer's own time zone.
fn date(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let (year, month, day) = civil((seconds + utc_offset(seconds)).div_euclid(86_400));
    format!("{year}-{month:02}-{day:02}")
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn utc_offset(seconds: i64) -> i64 {
    // SAFETY: localtime_r only writes the struct it is given, which all-zero bytes are valid for.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&seconds, &mut local).is_null() {
            return 0;
        }
        local.tm_gmtoff
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn utc_offset(_seconds: i64) -> i64 {
    0
}

/// Year, month and day of a count of days since 1970 (Howard Hinnant's civil_from_days).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_become_dates() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(-1), (1969, 12, 31));
        assert_eq!(civil(11_016), (2000, 2, 29));
        assert_eq!(civil(11_017), (2000, 3, 1));
        assert_eq!(civil(20_815), (2026, 12, 28));
    }

    #[test]
    fn a_cover_needs_four_albums_or_shows_one() {
        let of = |arts: &str| covers(arts.split_whitespace());
        assert_eq!(of("a b a c d e"), ["a", "b", "c", "d"]);
        assert_eq!(of("a b a c"), ["a"]);
        assert_eq!(of(""), Vec::<String>::new());
    }

    #[test]
    fn entries_are_numbered_for_a_new_track_list() {
        let entry = |id, track, path: &str| Entry {
            id,
            track,
            missing: track.is_none(),
            path: path.into(),
            title: String::new(),
            artists: Vec::new(),
            length: Duration::ZERO,
            added_ms: 0,
        };
        let track = |path: &str| Track {
            path: path.into(),
            ..Track::default()
        };
        let old = [
            entry(1, Some(0), "/a"),
            entry(2, Some(1), "/b"),
            entry(3, None, "/c"),
            entry(4, Some(2), "/gone"),
        ];
        let numbers = |tracks: &[Track]| -> Vec<_> {
            checked(&old, tracks).iter().map(|e| e.track).collect()
        };
        let new = [track("/new"), track("/a"), track("/b")];
        assert_eq!(numbers(&new), [Some(1), Some(2), None, None]);
    }
}
