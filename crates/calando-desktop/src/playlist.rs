//! The sidebar's playlist tree, and the pages of playlists and folders (docs/design.md sections 8 and 14), made
//! from the core's playlists, and the commands their items send.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use calando_core::Track;
use calando_core::control::{self, Command, Entry, Kind, Node, Start};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::adding::{NEW_PLAYLIST, TOP_LEVEL};
use crate::album::{spoken_time, time};
use crate::grid::Grid;
use crate::rows::{AlbumLookup, ArtImages, OnDemand, Rows};
use crate::shelf::{Item, Shelf};
use crate::{AppWindow, PickRow, PlaylistRow, TreeRow};

/// The side of the page's cover.
const COVER: u32 = 220;

pub struct Playlists {
    nodes: Arc<Vec<Node>>,
    closed: HashSet<i64>,
    tree: Rc<VecModel<TreeRow>>,
    tree_ids: Vec<i64>,
    /// The playlist or folder whose page was shown last.
    page: Option<i64>,
    /// The cards on the folder's page, and those of the playlists a search found.
    folder: Shelf,
    found: Shelf,
    /// The tracks Play plays: the page's rows, or for a folder those of all its playlists.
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
        let lists = Self::empty();
        app.set_playlist_rows(ModelRc::from(lists.model.clone()));
        app.set_tree_rows(ModelRc::from(lists.tree.clone()));
        app.set_folder_rows(lists.folder.rows());
        app.set_search_playlist_rows(lists.found.rows());
        lists
    }

    fn empty() -> Self {
        let model = OnDemand::new(Lines::default());
        let tree = Rc::new(VecModel::default());
        Playlists {
            nodes: Arc::default(),
            closed: HashSet::new(),
            tree,
            tree_ids: Vec::new(),
            page: None,
            folder: Shelf::new(),
            found: Shelf::new(),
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

    pub fn nodes(&self) -> &Arc<Vec<Node>> {
        &self.nodes
    }

    pub fn has(&self, id: i64) -> bool {
        self.node(id).is_some()
    }

    pub fn is_folder(&self, id: i64) -> bool {
        self.node(id).is_some_and(|n| n.kind == Kind::Folder)
    }

    /// A playlist or folder and all that is in it, in the tree's order.
    fn within(&self, id: i64) -> Vec<&Node> {
        let mut ids = HashSet::from([id]);
        // A folder comes before what it holds.
        let inside = |n: &&Node| {
            let inside = n.id == id || n.parent.is_some_and(|p| ids.contains(&p));
            if inside {
                ids.insert(n.id);
            }
            inside
        };
        self.nodes.iter().filter(inside).collect()
    }

    pub fn name(&self, id: i64) -> String {
        self.node(id).map(|n| n.name.clone()).unwrap_or_default()
    }

    /// A playlist's entries, or those of all playlists in a folder, one after another.
    fn entries(&self, id: i64) -> Vec<Entry> {
        (self.within(id).into_iter())
            .filter_map(|n| match &n.kind {
                Kind::Playlist(entries) => Some(entries),
                Kind::Folder => None,
            })
            .flatten()
            .cloned()
            .collect()
    }

    pub fn paths(&self, id: i64) -> HashSet<PathBuf> {
        self.entries(id).iter().map(|e| e.path.clone()).collect()
    }

    /// The paths a playlist does not hold yet.
    pub fn not_in(&self, id: i64, paths: &[PathBuf]) -> Vec<PathBuf> {
        let entries = self.entries(id);
        let held: HashSet<&Path> = entries.iter().map(|e| e.path.as_path()).collect();
        let fresh = paths.iter().filter(|p| !held.contains(p.as_path()));
        fresh.cloned().collect()
    }

    /// "42 tracks", or for a folder "1 folder, 3 playlists": what is directly in it.
    pub fn size(&self, node: &Node) -> String {
        if let Kind::Playlist(entries) = &node.kind {
            return tracks_text(entries.len());
        }
        let held = self.nodes.iter().filter(|n| n.parent == Some(node.id));
        let (folders, playlists): (Vec<_>, Vec<_>) = held.partition(|n| n.kind == Kind::Folder);
        match (folders.len(), playlists.len()) {
            (0, n) => counted(n, "playlist"),
            (n, 0) => counted(n, "folder"),
            (f, p) => format!("{}, {}", counted(f, "folder"), counted(p, "playlist")),
        }
    }

    /// The covers of a playlist. Tracks of a list the playlists are not numbered for yet are
    /// left out: the playlists come again right after such a list.
    pub fn covers_of(&self, grid: &Grid, node: &Node) -> Vec<String> {
        let Kind::Playlist(entries) = &node.kind else {
            return Vec::new();
        };
        let (lookup, tracks) = (grid.lookup(), grid.tracks());
        let numbered = entries.iter().filter_map(|e| {
            let n = e.track?;
            (tracks.get(n)?.path == e.path).then_some(n)
        });
        covers(numbered.filter_map(|n| lookup.art(n)))
    }

    fn item(&self, grid: &Grid, node: &Node) -> Item {
        let folder = node.kind == Kind::Folder;
        Item {
            id: node.id,
            name: node.name.clone(),
            size: format!(
                "{}, {}",
                if folder { "Folder" } else { "Playlist" },
                self.size(node)
            ),
            year: String::new(),
            folder,
            initials: None,
            covers: self.covers_of(grid, node),
        }
    }

    /// The playlists a search found, for its cards.
    pub fn set_found(&mut self, app: &AppWindow, grid: &mut Grid, ids: &[i64]) {
        let nodes: HashMap<i64, &Node> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let nodes = ids.iter().filter_map(|id| nodes.get(id));
        let items = nodes.map(|n| self.item(grid, n)).collect();
        self.found.visible = true;
        self.found.set(grid, items);
        self.show_found(app, grid, false);
    }

    fn show_found(&self, app: &AppWindow, grid: &mut Grid, new_width: bool) {
        app.set_search_first_playlists(self.found.first_row());
        app.set_search_playlist_count(self.found.count());
        app.invoke_search_playlist_rows_changed(new_width);
        grid.set_found_art(self.found.wanted());
    }

    /// The search page is left: its art is no longer wanted.
    pub fn hide_found(&mut self, grid: &mut Grid) {
        self.found.visible = false;
        grid.set_found_art(Vec::new());
    }

    fn shelf(&mut self, found: bool) -> &mut Shelf {
        if found {
            &mut self.found
        } else {
            &mut self.folder
        }
    }

    pub fn card_node(&mut self, found: bool, pos: usize) -> Option<i64> {
        self.shelf(found).id(pos)
    }

    pub fn set_columns(&mut self, app: &AppWindow, grid: &mut Grid, found: bool, columns: usize) {
        if !self.shelf(found).set_columns(grid, columns) {
            return;
        }
        if found {
            self.show_found(app, grid, true);
        } else {
            app.invoke_folder_rows_changed(true);
            self.want(grid);
        }
    }

    /// Card rows `first` to `last` are on screen; `None` while the page is not shown.
    pub fn cards_shown(&mut self, grid: &mut Grid, found: bool, shown: Option<(usize, usize)>) {
        let shelf = self.shelf(found);
        match shown {
            Some(rows) => shelf.shown = rows,
            None => shelf.visible = false,
        }
        if found {
            grid.set_found_art(self.found.wanted());
        } else {
            self.want(grid);
        }
    }

    /// The lines "Add to playlist" opens. Folders are only there to hold their playlists.
    pub fn playlist_lines(&self) -> Vec<PickRow> {
        let mut lines = vec![pick_row(NEW_PLAYLIST, "New playlist...", 0, 0)];
        let mut place = 0;
        for (node, depth) in self.with_depth() {
            if node.kind == Kind::Folder {
                lines.push(pick_row(node.id as i32, &node.name, depth, -1));
                continue;
            }
            place += 1;
            let mut spoken = self.spoken(node, false);
            if let Some(parent) = node.parent {
                spoken.push_str(&format!(", in {}", self.name(parent)));
            }
            lines.push(PickRow {
                spoken: spoken.into(),
                ..pick_row(node.id as i32, &node.name, depth, place)
            });
        }
        lines
    }

    /// The lines "Move to folder" opens: every folder it can go into.
    pub fn folder_lines(&self, id: i64) -> Vec<PickRow> {
        let parent = self.node(id).and_then(|n| n.parent);
        let own: HashSet<i64> = self.within(id).iter().map(|n| n.id).collect();
        let named = |name: &str, current: bool| match current {
            true => format!("{name}, current"),
            false => name.to_string(),
        };
        let mut lines = vec![pick_row(
            TOP_LEVEL,
            &named("Top level", parent.is_none()),
            0,
            0,
        )];
        for (node, depth) in self.with_depth() {
            if node.kind == Kind::Folder && !own.contains(&node.id) {
                let name = named(&node.name, parent == Some(node.id));
                let place = lines.len() as i32;
                lines.push(pick_row(node.id as i32, &name, depth + 1, place));
            }
        }
        lines
    }

    fn with_depth(&self) -> impl Iterator<Item = (&Node, i32)> {
        let mut depths: HashMap<i64, i32> = HashMap::new();
        self.nodes.iter().map(move |node| {
            let depth = (node.parent.and_then(|p| depths.get(&p))).map_or(0, |d| d + 1);
            depths.insert(node.id, depth);
            (node, depth)
        })
    }

    /// Moves a playlist or folder to the end of a folder, or of the top level, with what the
    /// status strip says. None when it is there already.
    pub fn move_into(&mut self, id: i64, to: Option<i64>) -> Option<(Command, Option<String>)> {
        if self.node(id)?.parent == to {
            return None;
        }
        Some(self.move_to(id, to, usize::MAX))
    }

    fn move_to(&mut self, id: i64, to: Option<i64>, place: usize) -> (Command, Option<String>) {
        let from = self.node(id).and_then(|n| n.parent);
        // The core refuses to move a folder into itself, and says so.
        let into_itself = to.is_some_and(|to| self.within(id).iter().any(|n| n.id == to));
        let text = (from != to && !into_itself).then(|| match to {
            Some(to) => format!("Moved {} into {}", self.name(id), self.name(to)),
            None => format!("Moved {} to the top level", self.name(id)),
        });
        if let Some(to) = to.filter(|_| !into_itself) {
            self.closed.remove(&to);
        }
        let command = Command::MoveNode {
            node: id,
            folder: to,
            place,
        };
        (command, text)
    }

    /// A line of the tree was dropped at another: `part` is 0 before it, 1 into it, 2 after it.
    /// After an open folder is the first place in it; past the last line is the end of the top
    /// level.
    pub fn drop_node(
        &mut self,
        id: i64,
        line: usize,
        part: i32,
    ) -> Option<(Command, Option<String>)> {
        let Some(&at) = self.tree_ids.get(line) else {
            return Some(self.move_to(id, None, usize::MAX));
        };
        if at == id {
            return None;
        }
        if part == 1 {
            return self.move_into(id, Some(at));
        }
        if part == 2 && self.is_folder(at) && !self.closed.contains(&at) {
            return Some(self.move_to(id, Some(at), 0));
        }
        let parent = self.node(at)?.parent;
        let mut level = (self.nodes.iter()).filter(|n| n.parent == parent && n.id != id);
        let place = level.position(|n| n.id == at)? + usize::from(part == 2);
        Some(self.move_to(id, parent, place))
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
            Kind::Folder => format!(
                "{}, folder, {}, {}",
                node.name,
                if open { "expanded" } else { "collapsed" },
                self.size(node)
            ),
        }
    }

    /// "New playlist", or "New playlist 2" when there is one.
    pub fn new_name(&self, plain: &str) -> String {
        let taken = |name: &str| self.nodes.iter().any(|n| n.name == name);
        let mut name = plain.to_string();
        let mut n = 1;
        while taken(&name) {
            n += 1;
            name = format!("{plain} {n}");
        }
        name
    }

    /// Shows the page of a playlist or folder. False when there is no such one.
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
        let folder = self.is_folder(id);
        let tracks = grid.tracks().clone();
        let entries = checked(self.entries(id), &tracks);
        let lookup = grid.lookup();
        let numbers = || entries.iter().filter_map(|e| e.track);
        self.covers = match folder {
            true => Vec::new(),
            false => covers(numbers().filter_map(|t| lookup.art(t))),
        };
        let length: Duration = entries
            .iter()
            .filter(|e| !e.missing)
            .map(|e| e.length)
            .sum();
        app.set_playlist_id(id as i32);
        app.set_playlist_name(self.name(id).into());
        app.set_playlist_totals(match entries.len() {
            _ if folder => self
                .node(id)
                .map(|n| self.size(n))
                .unwrap_or_default()
                .into(),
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
        self.folder.visible = folder;
        if folder {
            // Folders first (docs/design.md section 14).
            let held = self.nodes.iter().filter(|n| n.parent == Some(id));
            let (folders, playlists): (Vec<_>, Vec<_>) = held.partition(|n| n.kind == Kind::Folder);
            let nodes = folders.into_iter().chain(playlists);
            let items = nodes.map(|n| self.item(grid, n)).collect();
            self.folder.set(grid, items);
            app.set_folder_count(self.folder.count());
            app.invoke_folder_rows_changed(false);
        }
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
        let mut hashes = self.folder.wanted();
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
        self.folder.art_changed(grid, hash);
        self.found.art_changed(grid, hash);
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
    fn show_current(&mut self, app: &AppWindow) {
        let playing = self.playing.filter(|_| self.current.is_some());
        self.folder.set_playing(playing);
        self.found.set_playing(playing);
        let plays = self.page.is_some()
            && self.page == self.playing
            && self.current.is_some()
            && (self.model.state().entries.iter()).any(|e| e.track == self.current);
        app.set_playlist_has_current(plays);
    }

    /// The playlist the queue plays from.
    pub fn playing_from(&self) -> Option<i64> {
        self.playing
    }

    /// Name, "42 tracks" and covers, for a tile on Home.
    pub fn tile(&self, grid: &Grid, id: i64) -> (String, String, Vec<String>) {
        let node = self.node(id);
        node.map(|n| (n.name.clone(), self.size(n), self.covers_of(grid, n)))
            .unwrap_or_default()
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
        self.play_all()
    }

    pub fn play_all(&mut self) -> Option<Command> {
        let entries = self.model.state().entries.clone();
        self.play_from(self.page?, &entries, None)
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
                Start::At(entries[..row].iter().filter(|e| e.track.is_some()).count())
            }
            None => Start::Whole,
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
        Some(Command::PlayPlaylist {
            id,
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

    /// Removes entries of a playlist whose page is not shown, so Undo moves no focus.
    pub fn remove_unseen(&mut self, playlist: i64, entries: Vec<i64>) -> Command {
        self.removed = None;
        Command::RemoveFromPlaylist { playlist, entries }
    }

    /// The row of an entry on its playlist's page.
    pub fn row_of(&self, playlist: i64, entry: i64) -> Option<usize> {
        match &self.node(playlist)?.kind {
            Kind::Playlist(entries) => entries.iter().position(|e| e.id == entry),
            Kind::Folder => None,
        }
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
fn checked(mut entries: Vec<Entry>, tracks: &[Track]) -> Vec<Entry> {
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

pub fn tracks_text(n: usize) -> String {
    counted(n, "track")
}

/// "1 track", "42 tracks"
fn counted(n: usize, what: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{} {what}{s}", crate::thousands(n))
}

fn pick_row(id: i32, name: &str, depth: i32, place: i32) -> PickRow {
    PickRow {
        id,
        name: name.into(),
        spoken: name.into(),
        depth,
        place,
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
            artist_link: track.is_some_and(|t| !control::artists_of_track(t).is_empty()),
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

/// "2026-12-28 19:46", in the computer's own time zone.
pub fn date_time(ms: i64) -> String {
    let seconds = ms.div_euclid(1000);
    let minutes = (seconds + utc_offset(seconds))
        .div_euclid(60)
        .rem_euclid(1440);
    format!("{} {:02}:{:02}", date(ms), minutes / 60, minutes % 60)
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

    fn entry(id: i64, track: Option<usize>, path: &str) -> Entry {
        Entry {
            id,
            track,
            missing: track.is_none(),
            path: path.into(),
            title: String::new(),
            artists: Vec::new(),
            length: Duration::ZERO,
            added_ms: 0,
        }
    }

    #[test]
    fn entries_are_numbered_for_a_new_track_list() {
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
            checked(old.to_vec(), tracks)
                .iter()
                .map(|e| e.track)
                .collect()
        };
        let new = [track("/new"), track("/a"), track("/b")];
        assert_eq!(numbers(&new), [Some(1), Some(2), None, None]);
    }

    /// 1, 2 (folder: 3 (folder: 4), 5), 6
    fn sample() -> Playlists {
        let node = |id, parent, folder| Node {
            id,
            parent,
            name: id.to_string(),
            kind: match folder {
                true => Kind::Folder,
                false => Kind::Playlist(Vec::new()),
            },
        };
        let mut lists = Playlists::empty();
        lists.nodes = Arc::new(vec![
            node(1, None, false),
            node(2, None, true),
            node(3, Some(2), true),
            node(4, Some(3), false),
            node(5, Some(2), false),
            node(6, None, false),
        ]);
        lists.tree_ids = vec![1, 2, 3, 4, 5, 6];
        lists
    }

    #[test]
    fn a_drop_in_the_tree_gives_the_folder_and_place() {
        const END: usize = usize::MAX;
        let drop = |id, line, part| {
            sample()
                .drop_node(id, line, part)
                .map(|(command, _)| match command {
                    Command::MoveNode { folder, place, .. } => (folder, place),
                    _ => panic!("not a move"),
                })
        };
        assert_eq!(drop(6, 0, 0), Some((None, 0)), "before the first");
        assert_eq!(
            drop(1, 5, 2),
            Some((None, 2)),
            "after the last, itself not counted"
        );
        assert_eq!(drop(6, 1, 1), Some((Some(2), END)), "into a folder");
        assert_eq!(drop(6, 1, 2), Some((Some(2), 0)), "below an open folder");
        assert_eq!(drop(6, 3, 2), Some((Some(3), 1)), "after one in a folder");
        assert_eq!(drop(4, 6, 0), Some((None, END)), "past the end");
        assert_eq!(drop(1, 0, 0), None, "on itself");
        assert_eq!(drop(5, 1, 1), None, "into the folder it is in");
    }

    #[test]
    fn a_folder_plays_its_playlists_in_the_trees_order() {
        let mut lists = sample();
        let mut nodes = lists.nodes.to_vec();
        for node in &mut nodes {
            if let Kind::Playlist(entries) = &mut node.kind {
                entries.push(entry(node.id, None, &format!("/{}", node.id)));
            }
        }
        lists.nodes = Arc::new(nodes);
        let ids = |id| -> Vec<i64> { lists.entries(id).iter().map(|e| e.id).collect() };
        assert_eq!(ids(2), [4, 5]);
        assert_eq!(ids(3), [4]);
        assert_eq!(ids(1), [1]);
        let paths = ["/1", "/x", "/4"].map(PathBuf::from);
        assert_eq!(lists.not_in(1, &paths), paths[1..]);
        assert_eq!(lists.not_in(6, &paths), paths);
    }

    #[test]
    fn a_folder_is_not_offered_itself_or_what_it_holds() {
        let ids = |id| -> Vec<i32> { sample().folder_lines(id).iter().map(|l| l.id).collect() };
        assert_eq!(ids(2), [TOP_LEVEL]);
        assert_eq!(ids(3), [TOP_LEVEL, 2]);
        assert_eq!(ids(1), [TOP_LEVEL, 2, 3]);
    }
}
