//! Home and its "Show all" pages (docs/design.md sections 3 and 14): quick tiles, rows of albums
//! and the most played tracks. The plays are asked for when a page opens; while one is on screen
//! nothing on it moves.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use calando_core::control::{
    self, Album, Command, CoreHandle, HomePage, QuickTile, RecentPlays, Sort, Span,
};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel};

use crate::album::{self, AlbumKey};
use crate::artist::{span_name, span_named, top_row};
use crate::grid::{Grid, play_album};
use crate::playlist::Playlists;
use crate::shelf::{COVERS, Shelf, album_item, fit};
use crate::{
    AppWindow, Card, HomeTile, NAV, Page, TopRow, add_to_queue, info, open, play_shuffled,
    show_info, with_grid, with_home, with_playlists,
};

/// `section-step` in home.slint, where the sections are 0 the tiles, 1 to 3 the rows of albums in
/// the order of `Listing`, and 4 the tracks.
const SECTION: i32 = 100_000;
const TRACKS: i32 = 4;
/// Most played tracks on Home, and on their own page.
const SHORT_LIST: usize = 5;
const LONG_LIST: usize = 50;
/// What the queue names the list of tracks.
const TRACK_LIST: &str = "Most played tracks";

/// The lists that have a "Show all" page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    Played,
    Added,
    MostAlbums,
    MostTracks,
}

impl Listing {
    fn at(section: i32) -> Option<Self> {
        use Listing::*;
        let place = usize::try_from(section - 1).ok()?;
        [Played, Added, MostAlbums, MostTracks].get(place).copied()
    }

    fn heading(self) -> &'static str {
        match self {
            Listing::Played => "Recently played",
            Listing::Added => "Recently added",
            Listing::MostAlbums => "Most played albums",
            Listing::MostTracks => TRACK_LIST,
        }
    }
}

/// An item of these pages, named so that it can be found again when the lists have changed.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    Album(AlbumKey),
    Playlist(i64),
    Track(PathBuf),
}

/// What Home shows, named so that it can be found again in a new track list.
pub struct Kept {
    tiles: Vec<Held>,
    albums: [Vec<AlbumKey>; 3],
    top: Vec<PathBuf>,
    /// The library was empty.
    empty: bool,
}

/// The time spans whose counts are asked for, each for its own part: with both on one span, a
/// change of the albums' must not move the tracks.
#[derive(Default)]
struct Waits {
    albums: Option<Span>,
    tracks: Option<Span>,
    /// All time, which says whether there are plays at all.
    any: Option<Span>,
}

pub struct HomeView {
    choices: HomePage,
    tiles: Vec<QuickTile>,
    /// Recently played, Recently added and Most played, as places among the grid's albums.
    albums: [Vec<usize>; 3],
    /// The most played tracks, as track numbers.
    top: Vec<usize>,
    /// Files that are gone.
    missing: HashSet<PathBuf>,
    /// The answers a page that opened still waits for. Others are not for Home: with them things
    /// would move while it is on screen.
    waits_for_recent: bool,
    waits_for: Waits,
    columns: usize,
    tile_model: Rc<VecModel<HomeTile>>,
    cards: [Rc<VecModel<Card>>; 3],
    short: Rc<VecModel<TopRow>>,
    long: Rc<VecModel<TopRow>>,
    /// The cards of the "Show all" page shown last.
    all: Shelf,
    listing: Listing,
    current: Option<usize>,
    /// The playlist the queue plays from.
    playlist: Option<i64>,
    no_folders: bool,
    config_file: PathBuf,
    scanned: bool,
}

impl HomeView {
    pub fn new(app: &AppWindow, no_folders: bool, config_file: PathBuf) -> Self {
        let view = HomeView {
            choices: HomePage::default(),
            tiles: Vec::new(),
            albums: Default::default(),
            top: Vec::new(),
            missing: HashSet::new(),
            waits_for_recent: false,
            waits_for: Waits::default(),
            columns: 1,
            tile_model: Rc::default(),
            cards: Default::default(),
            short: Rc::default(),
            long: Rc::default(),
            all: Shelf::new(),
            listing: Listing::Played,
            current: None,
            playlist: None,
            no_folders,
            config_file,
            scanned: false,
        };
        app.set_home_tiles(ModelRc::from(view.tile_model.clone()));
        app.set_home_played(ModelRc::from(view.cards[0].clone()));
        app.set_home_added(ModelRc::from(view.cards[1].clone()));
        app.set_home_most(ModelRc::from(view.cards[2].clone()));
        app.set_home_tracks(ModelRc::from(view.short.clone()));
        app.set_all_tracks(ModelRc::from(view.long.clone()));
        app.set_all_rows(view.all.rows());
        view.show_empty_text(app);
        view
    }

    /// Home or a "Show all" page opens: Recently added is made now, the rest when the core
    /// answers.
    fn renew(&mut self, app: &AppWindow, grid: &Grid) {
        self.set_albums(app, grid, 1, newest(grid));
        self.waits_for_recent = true;
        self.waits_for = Waits {
            albums: Some(self.choices.albums),
            tracks: Some(self.choices.tracks),
            any: Some(Span::AllTime),
        };
        app.invoke_home_ask();
    }

    /// Shows a list on the "Show all" page.
    fn show_all(&mut self, app: &AppWindow, grid: &Grid, listing: Listing) {
        self.listing = listing;
        app.set_all_heading(listing.heading().into());
        app.set_all_listing(listing as i32);
        self.show_spans(app);
        self.make_all(app, grid, -1);
        self.make_tracks(grid);
    }

    fn show_spans(&self, app: &AppWindow) {
        app.set_home_albums_span(span_name(self.choices.albums).into());
        app.set_home_tracks_span(span_name(self.choices.tracks).into());
        app.set_all_span(match self.listing {
            Listing::MostAlbums => span_name(self.choices.albums).into(),
            Listing::MostTracks => span_name(self.choices.tracks).into(),
            _ => "".into(),
        });
    }

    pub fn recent_found(
        &mut self,
        app: &AppWindow,
        grid: &Grid,
        lists: &Playlists,
        recent: &RecentPlays,
    ) {
        if !std::mem::take(&mut self.waits_for_recent) {
            return;
        }
        let mut tiles = control::quick_tiles(grid.albums(), lists.nodes(), recent);
        if grid.tracks().is_empty() {
            tiles.clear();
        }
        self.set_tiles(app, grid, lists, tiles);
        self.set_albums(app, grid, 0, control::recent_albums(grid.albums(), recent));
    }

    pub fn counted(&mut self, app: &AppWindow, grid: &Grid, span: Span, counts: &[(usize, usize)]) {
        let answers = |waits: &mut Option<Span>| waits.take_if(|asked| *asked == span).is_some();
        let for_albums = answers(&mut self.waits_for.albums);
        let for_tracks = answers(&mut self.waits_for.tracks);
        let for_any = answers(&mut self.waits_for.any);
        if !(for_albums || for_tracks || for_any) {
            return;
        }
        let albums = control::most_played_albums(grid.albums(), counts);
        if for_any {
            app.invoke_home_before_change();
            app.set_home_has_album_plays(!albums.is_empty());
            app.set_home_has_plays(!counts.is_empty());
            app.invoke_home_changed(-1, -1);
        }
        if for_albums {
            self.set_albums(app, grid, 2, albums);
        }
        if for_tracks {
            self.set_top(
                app,
                grid,
                counts.iter().take(LONG_LIST).map(|c| c.0).collect(),
            );
            self.look_at_files(app, grid);
        }
    }

    pub fn set_choices(&mut self, app: &AppWindow, choices: HomePage) {
        let old = std::mem::replace(&mut self.choices, choices);
        self.show_spans(app);
        if old.albums != choices.albums {
            self.waits_for.albums = Some(choices.albums);
            app.invoke_home_count(span_name(choices.albums).into());
        }
        if old.tracks != choices.tracks {
            self.waits_for.tracks = Some(choices.tracks);
            app.invoke_home_count(span_name(choices.tracks).into());
        }
    }

    fn set_tiles(
        &mut self,
        app: &AppWindow,
        grid: &Grid,
        lists: &Playlists,
        tiles: Vec<QuickTile>,
    ) {
        app.invoke_home_before_change();
        let place = follow(&self.tiles, &tiles, focus_in(app, 0));
        self.tiles = tiles;
        self.make_tiles(grid, lists);
        app.invoke_home_changed(0, place);
    }

    fn make_tiles(&self, grid: &Grid, lists: &Playlists) {
        let tiles: Vec<HomeTile> = (self.tiles.iter())
            .map(|&tile| self.tile(grid, lists, tile))
            .collect();
        fit(&self.tile_model, &tiles);
    }

    fn tile(&self, grid: &Grid, lists: &Playlists, tile: QuickTile) -> HomeTile {
        let (title, detail, spoken, covers, playing, playlist) = match tile {
            QuickTile::Album(a) => {
                let album = &grid.albums()[a];
                let art = album.art.iter().map(|art| art.hash.clone()).collect();
                (
                    album.title.clone(),
                    album.artist.clone(),
                    format!("{}, album, {}", album.title, album.artist),
                    art,
                    self.playing_album(grid) == Some(a),
                    -1,
                )
            }
            QuickTile::Playlist(id) => {
                let (name, size, covers) = lists.tile(grid, id);
                let spoken = format!("{name}, playlist, {size}");
                let playing = self.current.is_some() && self.playlist == Some(id);
                (name, size, spoken, covers, playing, id as i32)
            }
        };
        let (mut art, mut art_state, mut pieces) = (Image::default(), COVERS, Vec::new());
        if covers.len() > 1 {
            pieces.extend(covers.iter().map(|h| grid.art_for(Some(h)).0));
        } else {
            (art, art_state) = grid.art_for(covers.first().map(String::as_str));
        }
        HomeTile {
            title: title.into(),
            detail: detail.into(),
            spoken: spoken.into(),
            art,
            art_state,
            covers: ModelRc::from(Rc::new(VecModel::from(pieces))),
            playing,
            playlist,
        }
    }

    fn set_albums(&mut self, app: &AppWindow, grid: &Grid, list: usize, albums: Vec<usize>) {
        app.invoke_home_before_change();
        let section = list as i32 + 1;
        let place = follow(&self.albums[list], &albums, focus_in(app, section));
        // A card further on than fits the row has no place on Home.
        let place = if place < self.columns as i32 {
            place
        } else {
            -1
        };
        let selected = usize::try_from(app.get_all_selected()).ok();
        let in_all = follow(&self.albums[list], &albums, selected);
        self.albums[list] = albums;
        self.make_cards(grid, list);
        app.invoke_home_changed(section, place);
        if self.listing as usize == list {
            self.make_all(app, grid, in_all);
        }
    }

    fn make_cards(&self, grid: &Grid, list: usize) {
        let cards: Vec<Card> = (self.albums[list].iter().take(self.columns).enumerate())
            .map(|(pos, &a)| Card {
                playing: self.playing_album(grid) == Some(a),
                ..grid.album_card(a, pos)
            })
            .collect();
        fit(&self.cards[list], &cards);
    }

    /// The cards of the "Show all" page; `place` is where its selected album went, or -1.
    fn make_all(&mut self, app: &AppWindow, grid: &Grid, place: i32) {
        let playing = self.playing_album(grid).map(|a| a as i64);
        let albums = self.albums.get(self.listing as usize);
        let items = albums.into_iter().flatten();
        let items = items.map(|&a| album_item(grid, a)).collect();
        self.all.set_playing(playing);
        self.all.set(grid, items);
        app.set_all_count(self.all.count());
        app.invoke_all_changed(false, place);
    }

    fn set_top(&mut self, app: &AppWindow, grid: &Grid, top: Vec<usize>) {
        app.invoke_home_before_change();
        let place = follow(&self.top, &top, focus_in(app, TRACKS));
        let place = if place < SHORT_LIST as i32 { place } else { -1 };
        let selected = usize::try_from(app.get_all_selected_track()).ok();
        let in_all = follow(&self.top, &top, selected);
        self.top = top;
        self.make_tracks(grid);
        app.invoke_home_changed(TRACKS, place);
        app.invoke_all_tracks_changed(in_all);
    }

    fn make_tracks(&self, grid: &Grid) {
        let rows: Vec<TopRow> = self.top.iter().map(|&t| self.row(grid, t)).collect();
        fit(&self.short, &rows[..rows.len().min(SHORT_LIST)]);
        match self.listing {
            Listing::MostTracks => fit(&self.long, &rows),
            _ => self.long.clear(),
        }
    }

    fn row(&self, grid: &Grid, t: usize) -> TopRow {
        TopRow {
            playing: self.current == Some(t),
            missing: self.missing.contains(&grid.tracks()[t].path),
            ..top_row(grid, t)
        }
    }

    fn top_paths(&self, grid: &Grid) -> Vec<PathBuf> {
        (self.top.iter())
            .map(|&t| grid.tracks()[t].path.clone())
            .collect()
    }

    /// Looks for the files of the tracks on a thread of its own, as a slow or sleeping disk would
    /// hold up the window.
    fn look_at_files(&self, app: &AppWindow, grid: &Grid) {
        let paths = self.top_paths(grid);
        let w = app.as_weak();
        std::thread::spawn(move || {
            let missing: HashSet<PathBuf> =
                (paths.iter()).filter(|p| !p.exists()).cloned().collect();
            let _ = w.upgrade_in_event_loop(move |_| {
                with_grid(|g| {
                    with_home(|h| {
                        if h.missing != missing && h.top_paths(g) == paths {
                            h.missing = missing;
                            h.make_tracks(g);
                        }
                    })
                });
            });
        });
    }

    /// Before the grid has a new track list.
    pub fn keep(&self, grid: &Grid) -> Kept {
        let key = |&a: &usize| album::key_of(&grid.albums()[a]);
        Kept {
            tiles: (self.tiles.iter())
                .map(|&tile| held_tile(grid, tile))
                .collect(),
            albums: (self.albums.each_ref()).map(|list| list.iter().map(key).collect()),
            top: self.top_paths(grid),
            empty: grid.tracks().is_empty(),
        }
    }

    /// What is at this `focus-item` of Home, or of the "Show all" page of `listing`.
    fn held(&self, grid: &Grid, focus: i32, listing: Option<Listing>) -> Option<Held> {
        let item = usize::try_from(focus).ok()?;
        let (section, place) = match listing {
            Some(listing) => (listing as usize + 1, item),
            None => (item / SECTION as usize, item % SECTION as usize),
        };
        if section == 0 {
            return Some(held_tile(grid, *self.tiles.get(place)?));
        }
        if section == TRACKS as usize {
            let track = grid.tracks().get(*self.top.get(place)?)?;
            return Some(Held::Track(track.path.clone()));
        }
        let album = *self.albums.get(section - 1)?.get(place)?;
        Some(Held::Album(album::key_of(&grid.albums()[album])))
    }

    /// Where that is now, in the section it was in, as a `focus-item`.
    fn place_of(
        &self,
        grid: &Grid,
        held: &Held,
        was: i32,
        listing: Option<Listing>,
    ) -> Option<i32> {
        let (first, count) = match listing {
            Some(_) => (0, SECTION),
            None => {
                let section = was / SECTION;
                let count = match section {
                    0 => SECTION,
                    TRACKS => SHORT_LIST as i32,
                    _ => self.columns as i32,
                };
                (section * SECTION, count)
            }
        };
        (first..first + count)
            .map_while(|item| Some((item, self.held(grid, item, listing)?)))
            .find(|(_, there)| there == held)
            .map(|(item, _)| item)
    }

    /// The new track list is there: what Home shows keeps its place, what is gone goes, and new
    /// albums come at the end of Recently added until the page is next opened.
    pub fn renumber(&mut self, app: &AppWindow, grid: &Grid, lists: &Playlists, kept: Kept) {
        self.current = None;
        let places: HashMap<AlbumKey, usize> = (grid.albums().iter().enumerate())
            .map(|(place, album)| (album::key_of(album), place))
            .collect();
        let numbers: HashMap<&Path, usize> = match kept.top.is_empty() {
            true => HashMap::new(),
            false => (grid.tracks().iter().enumerate())
                .map(|(n, track)| (track.path.as_path(), n))
                .collect(),
        };
        // The old places mean nothing in the new list: focus stays at the same place, or follows
        // to where its album is after the ones that went.
        let selected = usize::try_from(app.get_all_selected()).ok();
        app.invoke_home_before_change();
        let focus = focus_in(app, 0).map(|at| {
            let there = |tile: &&Held| match tile {
                Held::Album(key) => places.contains_key(key),
                Held::Playlist(_) | Held::Track(_) => true,
            };
            kept.tiles.iter().take(at).filter(there).count() as i32
        });
        self.tiles = (kept.tiles.iter())
            .filter_map(|tile| match tile {
                Held::Album(key) => places.get(key).copied().map(QuickTile::Album),
                Held::Playlist(id) => Some(QuickTile::Playlist(*id)),
                Held::Track(_) => None,
            })
            // Without music the page is only its message.
            .filter(|_| !grid.tracks().is_empty())
            .collect();
        self.make_tiles(grid, lists);
        app.invoke_home_changed(0, focus.unwrap_or(-1));
        for (list, keys) in kept.albums.iter().enumerate() {
            let moved = |at: usize| {
                let before = keys.iter().take(at);
                before.filter(|key| places.contains_key(key)).count() as i32
            };
            let mut albums: Vec<usize> = (keys.iter())
                .filter_map(|key| places.get(key).copied())
                .collect();
            if list == 1 {
                let shown: HashSet<usize> = albums.iter().copied().collect();
                albums.extend(newest(grid).into_iter().filter(|a| !shown.contains(a)));
            }
            app.invoke_home_before_change();
            let focus = focus_in(app, list as i32 + 1).map(moved);
            self.albums[list] = albums;
            self.make_cards(grid, list);
            app.invoke_home_changed(list as i32 + 1, focus.unwrap_or(-1));
            if self.listing as usize == list {
                self.make_all(app, grid, selected.map_or(-1, moved));
            }
        }
        let known = |path: &PathBuf| numbers.get(path.as_path()).copied();
        app.invoke_home_before_change();
        let moved = |at: usize| {
            let before = kept.top.iter().take(at);
            before.filter(|path| known(path).is_some()).count() as i32
        };
        let focus = focus_in(app, TRACKS).map(moved);
        let selected = usize::try_from(app.get_all_selected_track()).ok();
        self.top = kept.top.iter().filter_map(known).collect();
        self.make_tracks(grid);
        app.invoke_home_changed(TRACKS, focus.unwrap_or(-1));
        app.invoke_all_tracks_changed(selected.map_or(-1, moved));
        self.show_empty_text(app);
        app.set_home_empty(grid.tracks().is_empty());
        if grid.tracks().is_empty() {
            app.invoke_home_before_change();
            app.set_home_has_album_plays(false);
            app.set_home_has_plays(false);
            app.invoke_home_changed(-1, -1);
        }
        if kept.empty {
            self.renew(app, grid);
        }
    }

    /// New playlists: the tiles of those that are gone go, and names and sizes follow.
    pub fn playlists_changed(&mut self, app: &AppWindow, grid: &Grid, lists: &Playlists) {
        let there = |tile: &QuickTile| match tile {
            QuickTile::Album(_) => true,
            QuickTile::Playlist(id) => lists.has(*id),
        };
        let tiles = self.tiles.iter().copied().filter(there).collect();
        // At the start the queue comes before the playlists it plays from.
        self.playlist = lists.playing_from();
        self.set_tiles(app, grid, lists, tiles);
    }

    pub fn scanned(&mut self, app: &AppWindow) {
        self.scanned = true;
        self.show_empty_text(app);
    }

    fn show_empty_text(&self, app: &AppWindow) {
        let file = self.config_file.display();
        let example = "music_folders = [\"/home/me/Music\"]";
        app.set_home_empty_heading(match (self.no_folders, self.scanned) {
            (true, _) => "Add a music folder to get started".into(),
            (false, true) => "No music found in your music folders".into(),
            (false, false) => "".into(),
        });
        app.set_home_empty_text(match (self.no_folders, self.scanned) {
            (true, _) => {
                format!("Write it in {file}, for example:\n{example}\nThen start Calando again.")
                    .into()
            }
            (false, true) => format!("They are listed in {file}.").into(),
            (false, false) => "".into(),
        });
    }

    fn playing_album(&self, grid: &Grid) -> Option<usize> {
        grid.album_place(self.current?)
    }

    /// The track list number playing, if any.
    pub fn set_current(&mut self, grid: &Grid, lists: &Playlists, track: Option<usize>) {
        if track == self.current {
            return;
        }
        self.current = track;
        self.mark_playing(grid, lists);
    }

    pub fn set_playlist(&mut self, grid: &Grid, lists: &Playlists) {
        let playlist = lists.playing_from();
        if playlist != self.playlist {
            self.playlist = playlist;
            self.mark_playing(grid, lists);
        }
    }

    fn mark_playing(&mut self, grid: &Grid, lists: &Playlists) {
        let album = self.playing_album(grid);
        self.make_tiles(grid, lists);
        for (cards, albums) in self.cards.iter().zip(&self.albums) {
            for (n, &a) in albums.iter().enumerate().take(cards.row_count()) {
                if let Some(mut card) = cards.row_data(n)
                    && card.playing != (album == Some(a))
                {
                    card.playing = album == Some(a);
                    cards.set_row_data(n, card);
                }
            }
        }
        self.all.set_playing(album.map(|a| a as i64));
        for rows in [&self.short, &self.long] {
            for (n, &t) in self.top.iter().enumerate().take(rows.row_count()) {
                if let Some(mut row) = rows.row_data(n)
                    && row.playing != (self.current == Some(t))
                {
                    row.playing = self.current == Some(t);
                    rows.set_row_data(n, row);
                }
            }
        }
    }

    /// The art on Home or on its "Show all" page, or none while neither shows.
    fn wanted_art(&mut self, grid: &Grid, lists: &Playlists, page: &Page) -> Vec<String> {
        self.all.visible = matches!(page, Page::All(..));
        let of_album = |&a: &usize| Some(grid.albums()[a].art.as_ref()?.hash.clone());
        let of_track = |&t: &usize| Some(grid.album_of(t)?.art.as_ref()?.hash.clone());
        let mut hashes = Vec::new();
        match page {
            Page::Home(_) => {
                for tile in &self.tiles {
                    match tile {
                        QuickTile::Album(a) => hashes.extend(of_album(a)),
                        QuickTile::Playlist(id) => hashes.extend(lists.tile(grid, *id).2),
                    }
                }
                for albums in &self.albums {
                    hashes.extend(albums.iter().take(self.columns).filter_map(of_album));
                }
                hashes.extend(self.top.iter().take(SHORT_LIST).filter_map(of_track));
            }
            Page::All(Listing::MostTracks, _) => {
                hashes.extend(self.top.iter().filter_map(of_track))
            }
            Page::All(..) => hashes = self.all.wanted(),
            _ => {}
        }
        hashes
    }

    pub fn art_changed(&self, grid: &Grid, lists: &Playlists, hash: &str) {
        let shows = |album: Option<&Album>| {
            (album.and_then(|a| a.art.as_ref())).is_some_and(|art| art.hash == hash)
        };
        for (n, &tile) in self.tiles.iter().enumerate() {
            let changed = match tile {
                QuickTile::Album(a) => shows(grid.albums().get(a)),
                QuickTile::Playlist(id) => lists.tile(grid, id).2.iter().any(|h| h == hash),
            };
            if changed {
                self.tile_model
                    .set_row_data(n, self.tile(grid, lists, tile));
            }
        }
        for (list, albums) in self.albums.iter().enumerate() {
            if (albums.iter().take(self.columns)).any(|&a| shows(grid.albums().get(a))) {
                self.make_cards(grid, list);
            }
        }
        self.all.art_changed(grid, hash);
        for rows in [&self.short, &self.long] {
            for (n, &t) in self.top.iter().enumerate().take(rows.row_count()) {
                if shows(grid.album_of(t)) {
                    rows.set_row_data(n, self.row(grid, t));
                }
            }
        }
    }

    /// The place among the grid's albums of a tile or card of Home, named as `focus-item` in
    /// home.slint does.
    pub fn album_at(&self, item: i32) -> Option<usize> {
        let place = usize::try_from(item % SECTION).ok()?;
        match item / SECTION {
            0 => match self.tiles.get(place)? {
                QuickTile::Album(a) => Some(*a),
                QuickTile::Playlist(_) => None,
            },
            section => (self.albums.get(section as usize - 1)?).get(place).copied(),
        }
    }

    /// The same for a card of the "Show all" page.
    pub fn shown_album(&self, pos: usize) -> Option<usize> {
        self.all.id(pos).map(|id| id as usize)
    }

    /// The most played track in `row`, unless its file is gone.
    pub fn track_at(&self, grid: &Grid, row: usize) -> Option<usize> {
        let track = *self.top.get(row)?;
        let path = &grid.tracks().get(track)?.path;
        (!self.missing.contains(path)).then_some(track)
    }

    /// Plays the track in `row` and goes on down the list.
    fn play_row(&self, grid: &Grid, row: usize) -> Option<Command> {
        self.track_at(grid, row)?;
        let there = |row: &usize| self.track_at(grid, *row).is_some();
        let start = (0..row).filter(there).count();
        Some(Command::PlayList {
            name: TRACK_LIST.to_string(),
            tracks: (0..self.top.len())
                .filter_map(|row| self.track_at(grid, row))
                .collect(),
            start: Some(start),
        })
    }
}

fn held_tile(grid: &Grid, tile: QuickTile) -> Held {
    match tile {
        QuickTile::Album(a) => Held::Album(album::key_of(&grid.albums()[a])),
        QuickTile::Playlist(id) => Held::Playlist(id),
    }
}

fn newest(grid: &Grid) -> Vec<usize> {
    control::sorted(grid.albums(), grid.tracks(), Sort::RecentlyAdded)
}

/// The place of what has Home's focus in this section, if it is there.
fn focus_in(app: &AppWindow, section: i32) -> Option<usize> {
    let item = app.get_home_focus();
    (item >= 0 && item / SECTION == section).then_some((item % SECTION) as usize)
}

/// Where the item at `place` went, or -1.
fn follow<T: PartialEq>(old: &[T], new: &[T], place: Option<usize>) -> i32 {
    let item = place.and_then(|place| old.get(place));
    let place = item.and_then(|item| new.iter().position(|i| i == item));
    place.map_or(-1, |place| place as i32)
}

/// Home or a "Show all" page is about to show. Gives the place of what had focus on this visit.
pub fn opening(
    app: &AppWindow,
    listing: Option<Listing>,
    held: Option<&Held>,
    was: i32,
) -> Option<i32> {
    with_grid(|g| {
        with_home(|h| {
            if let Some(listing) = listing {
                h.show_all(app, g, listing);
            }
            h.renew(app, g);
            h.place_of(g, held?, was, listing)
        })
    })??
}

/// What has focus on Home or a "Show all" page, for its visit in the history.
pub fn held(focus: i32, listing: Option<Listing>) -> Option<Held> {
    with_grid(|g| with_home(|h| h.held(g, focus, listing)))??
}

pub fn want_art() {
    let page = NAV.with(|n| n.borrow().page.clone());
    with_grid(|g| {
        let hashes = with_playlists(|p| with_home(|h| h.wanted_art(g, p, &page)));
        g.set_home_art(hashes.flatten().unwrap_or_default());
    });
}

fn album_of(item: i32, all: bool) -> Option<Album> {
    let place = with_home(|h| match all {
        true => h.shown_album(item.max(0) as usize),
        false => h.album_at(item),
    });
    with_grid(|g| g.albums().get(place.flatten()?).cloned()).flatten()
}

fn choose(core: &CoreHandle, change: impl FnOnce(&mut HomePage)) {
    if let Some(mut choices) = with_home(|h| h.choices) {
        change(&mut choices);
        core.send(Command::SetHomePage(choices));
    }
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    let w = app.as_weak();
    app.on_open_home(move || open(&w.unwrap(), Page::Home(None)));
    let w = app.as_weak();
    app.on_home_show_all(move |section| {
        if let Some(listing) = Listing::at(section) {
            open(&w.unwrap(), Page::All(listing, None));
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_home_ask(move || {
        let app = w.unwrap();
        c.send(Command::FindRecentPlays);
        let mut spans = [app.get_home_albums_span(), app.get_home_tracks_span()]
            .iter()
            .filter_map(|name| span_named(name))
            .collect::<Vec<_>>();
        spans.push(Span::AllTime);
        spans.dedup();
        for span in spans {
            c.send(Command::CountPlays(span));
        }
    });
    let c = core.clone();
    app.on_home_count(move |span| {
        if let Some(span) = span_named(&span) {
            c.send(Command::CountPlays(span));
        }
    });
    let c = core.clone();
    app.on_home_set_span(move |section, name| {
        if let Some(span) = span_named(&name) {
            choose(&c, |p| match section {
                TRACKS => p.tracks = span,
                _ => p.albums = span,
            });
        }
    });
    let w = app.as_weak();
    app.on_home_columns_changed(move |columns| {
        let app = w.unwrap();
        with_grid(|g| {
            with_home(|h| {
                h.columns = columns.max(1) as usize;
                app.invoke_home_before_change();
                for list in 0..h.albums.len() {
                    h.make_cards(g, list);
                }
                app.invoke_home_changed(-1, -1);
            })
        });
        want_art();
    });
    let w = app.as_weak();
    app.on_all_columns_changed(move |columns| {
        let app = w.unwrap();
        let new = with_grid(|g| with_home(|h| h.all.set_columns(g, columns.max(1) as usize)));
        if new.flatten() == Some(true) {
            app.invoke_all_changed(true, -1);
        }
        want_art();
    });
    app.on_all_rows_shown(|first, last| {
        with_home(|h| h.all.shown = (first.max(0) as usize, last.max(0) as usize));
        want_art();
    });
    let w = app.as_weak();
    app.on_home_open_card(move |all, item| {
        if let Some(album) = album_of(item, all) {
            open(&w.unwrap(), Page::Album(album::key_of(&album)));
        }
    });
    let c = core.clone();
    app.on_home_play_card(move |all, item| {
        if let Some(command) = album_of(item, all).and_then(|album| play_album(&album)) {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_home_shuffle_card(move |all, item| {
        play_shuffled(&c, album_of(item, all).and_then(|album| play_album(&album)));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_home_add_card(move |all, item| {
        if let Some(album) = album_of(item, all) {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(album.tracks));
        }
    });
    let w = app.as_weak();
    app.on_home_card_info(move |all, item| {
        let tracks = with_grid(|g| g.tracks().clone());
        if let (Some(album), Some(tracks)) = (album_of(item, all), tracks) {
            show_info(&w.unwrap(), move || info::album(&album, &tracks));
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_home_play_track(move |row| {
        // As on the album page: Enter on a missing file shows its last known path.
        match with_grid(|g| with_home(|h| h.play_row(g, row as usize))) {
            Some(Some(Some(command))) => c.send(command),
            _ => w.unwrap().invoke_home_track_info(row),
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_home_add_track(move |row| {
        let track = with_grid(|g| with_home(|h| h.track_at(g, row as usize)));
        if let Some(track) = track.flatten().flatten() {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(vec![track]));
        }
    });
    let w = app.as_weak();
    app.on_home_track_info(move |row| {
        let number = with_home(|h| h.top.get(row as usize).copied()).flatten();
        let track = number.and_then(|t| with_grid(|g| g.tracks().get(t).cloned()).flatten());
        if let Some(track) = track {
            show_info(&w.unwrap(), move || info::track(&track));
        }
    });
    let w = app.as_weak();
    app.on_home_open_track_album(move |row| {
        let track = with_home(|h| h.top.get(row as usize).copied()).flatten();
        let key = track.and_then(|t| with_grid(|g| g.album_of(t).map(album::key_of)).flatten());
        if let Some(key) = key {
            open(&w.unwrap(), Page::Album(key));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_follows_its_album_to_a_new_place() {
        assert_eq!(follow(&[7, 8, 9], &[9, 7, 8], Some(1)), 2);
        assert_eq!(follow(&[7, 8, 9], &[9, 7], Some(1)), -1, "gone");
        assert_eq!(follow(&[7], &[7], None), -1, "no focus there");
        assert_eq!(follow(&[7], &[7], Some(3)), -1, "past the end");
    }
}
