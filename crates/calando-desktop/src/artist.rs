//! An artist's page (docs/design.md sections 4 and 14): header, top tracks and album sections,
//! and the commands its buttons, rows and cards send.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{
    self, Album, Artist, ArtistPage, ArtistSort, Command, CoreHandle, Span, Start,
};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::album::{self, time as time_text};
use crate::grid::{Grid, play_album};
use crate::shelf::{Item, Shelf};
use crate::{
    AppWindow, Page, TopRow, add_to_queue, info, open, play_shuffled, show_info, with_artist,
    with_grid,
};

const PHOTO: u32 = 220;
/// The top tracks before "Show 10".
const SHORT_LIST: usize = 5;
/// `section-step` in artist.slint.
const SECTION: i32 = 100_000;

/// Track numbers with their plays, most first.
type Counts = Arc<Vec<(usize, usize)>>;

pub struct ArtistView {
    music_folders: Vec<PathBuf>,
    page: Option<Artist>,
    choices: ArtistPage,
    /// The list the page's track numbers are of.
    tracks: Arc<Vec<Track>>,
    /// Tracks whose file is gone.
    missing: HashSet<usize>,
    /// Over the chosen time span and over all time, for all artists.
    counts: Option<Counts>,
    all_counts: Option<Counts>,
    expanded: bool,
    /// All the top tracks; the short list shows some of them.
    top: Vec<usize>,
    rows: Rc<VecModel<TopRow>>,
    /// The files of `rows`: focus follows its track when the order changes.
    shown_paths: Vec<PathBuf>,
    /// Albums, Singles and EPs, Appears on.
    shelves: [Shelf; 3],
    current: Option<usize>,
    playing_from: String,
}

/// The page of the artist with this name, if there is one.
pub fn find(grid: &Grid, name: &str) -> Option<Artist> {
    control::artist(grid.albums(), grid.tracks(), name, ArtistSort::default())
}

fn span_name(span: Span) -> &'static str {
    match span {
        Span::Month => "This month",
        Span::Year => "This year",
        Span::AllTime => "All time",
    }
}

fn span_named(name: &str) -> Option<Span> {
    [Span::Month, Span::Year, Span::AllTime]
        .into_iter()
        .find(|&s| span_name(s) == name)
}

fn sort_name(sort: ArtistSort) -> &'static str {
    match sort {
        ArtistSort::Newest => "Newest",
        ArtistSort::Oldest => "Oldest",
        ArtistSort::Title => "A-Z",
    }
}

impl ArtistView {
    pub fn new(app: &AppWindow, music_folders: Vec<PathBuf>) -> Self {
        let view = ArtistView {
            music_folders,
            page: None,
            choices: ArtistPage::default(),
            tracks: Arc::default(),
            missing: HashSet::new(),
            counts: None,
            all_counts: None,
            expanded: false,
            top: Vec::new(),
            rows: Rc::default(),
            shown_paths: Vec::new(),
            shelves: [Shelf::new(), Shelf::new(), Shelf::new()],
            current: None,
            playing_from: String::new(),
        };
        app.set_artist_tracks(ModelRc::from(view.rows.clone()));
        app.set_artist_albums_rows(view.shelves[0].rows());
        app.set_artist_singles_rows(view.shelves[1].rows());
        app.set_artist_appears_rows(view.shelves[2].rows());
        view
    }

    /// Shows the artist's page. False when there is none.
    pub fn open(&mut self, app: &AppWindow, grid: &Grid, name: &str) -> bool {
        let found = self.show(app, grid, name);
        if found {
            // Not after each play: top tracks that change places move under the mouse and focus.
            app.invoke_artist_count();
            self.look_at_files(app, grid);
        }
        found
    }

    fn show(&mut self, app: &AppWindow, grid: &Grid, name: &str) -> bool {
        let page = control::artist(grid.albums(), grid.tracks(), name, self.choices.sort);
        let Some(page) = page else {
            return false;
        };
        let same = self.page.as_ref().is_some_and(|p| p.name == page.name);
        if !same {
            self.expanded = false;
            app.set_artist_has_photo(false);
            app.set_artist_photo(Image::default());
        }
        self.tracks = grid.tracks().clone();
        self.missing.clear();
        app.set_artist_name(page.name.as_str().into());
        app.set_artist_initials(initials(&page.name).into());
        app.set_artist_totals(control::artist_totals(&page).into());
        self.page = Some(page);
        self.make_cards(app, grid);
        self.make_rows(app, grid);
        self.show_current(app);
        true
    }

    /// A new track list, with the page on screen or not. False when its artist is gone.
    pub fn refresh(&mut self, app: &AppWindow, grid: &Grid, shown: bool) -> bool {
        // Also with no page: the artist cards play by the counts too.
        self.renumber(grid.tracks());
        self.tracks = grid.tracks().clone();
        let Some(name) = self.name() else {
            return false;
        };
        if !self.show(app, grid, &name) {
            self.page = None;
            self.top.clear();
            self.rows.clear();
            self.shown_paths.clear();
            for shelf in &mut self.shelves {
                shelf.set(grid, Vec::new());
            }
            return false;
        }
        if shown {
            self.look_at_files(app, grid);
        }
        true
    }

    /// The counts are kept by the new list's numbers until the core has counted again, so that
    /// the top tracks stay on the page, and focus on them.
    fn renumber(&mut self, tracks: &[Track]) {
        let numbers: HashMap<_, usize> =
            (tracks.iter().enumerate().map(|(n, t)| (&t.path, n))).collect();
        let old = self.tracks.clone();
        let renumbered = |counts: &Counts| {
            let kept = counts.iter().filter_map(|&(n, plays)| {
                let path = &old.get(n)?.path;
                Some((*numbers.get(path)?, plays))
            });
            Arc::new(kept.collect::<Vec<_>>())
        };
        self.counts = self.counts.as_ref().map(renumbered);
        self.all_counts = self.all_counts.as_ref().map(renumbered);
    }

    /// Looks for missing files and the artist's photo on a thread of its own, as a slow or
    /// sleeping disk would hold up the window.
    fn look_at_files(&self, app: &AppWindow, grid: &Grid) {
        let Some(page) = self.page.clone() else {
            return;
        };
        let tracks = grid.tracks().clone();
        let albums: Vec<Album> = grid.albums().to_vec();
        let folders = self.music_folders.clone();
        let w = app.as_weak();
        std::thread::spawn(move || {
            let gone = |t: &usize| !tracks[*t].path.exists();
            let missing: HashSet<usize> = page.tracks.iter().copied().filter(gone).collect();
            let (list, name) = (tracks.clone(), page.name.clone());
            let _ = w.upgrade_in_event_loop(move |app| {
                with_grid(|g| {
                    with_artist(|a| {
                        if a.shows(&name, &list) && !missing.is_empty() {
                            a.missing = missing;
                            a.make_rows(&app, g);
                        }
                    })
                });
            });
            let photo = control::artist_photo(&page, &albums, &tracks, &folders)
                .and_then(|path| control::read_photo(&path, PHOTO))
                .map(|pixels| round(pixels, PHOTO));
            let _ = w.upgrade_in_event_loop(move |app| {
                if with_artist(|a| a.shows(&page.name, &tracks)) != Some(true) {
                    return;
                }
                app.set_artist_has_photo(photo.is_some());
                app.set_artist_photo(match photo {
                    Some(pixels) => Image::from_rgba8(
                        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&pixels, PHOTO, PHOTO),
                    ),
                    None => Image::default(),
                });
            });
        });
    }

    fn shows(&self, name: &str, tracks: &Arc<Vec<Track>>) -> bool {
        self.page.as_ref().is_some_and(|p| p.name == name) && Arc::ptr_eq(&self.tracks, tracks)
    }

    fn make_cards(&mut self, app: &AppWindow, grid: &Grid) {
        let Some(page) = &self.page else {
            return;
        };
        let sections = [&page.albums, &page.singles, &page.appears_on];
        for (shelf, albums) in self.shelves.iter_mut().zip(sections) {
            let item = |&a: &usize| {
                let album = &grid.albums()[a];
                Item {
                    id: a as i64,
                    name: album.title.clone(),
                    size: album.artist.clone(),
                    year: album.year.map(|y| y.to_string()).unwrap_or_default(),
                    folder: false,
                    initials: None,
                    covers: album.art.iter().map(|art| art.hash.clone()).collect(),
                }
            };
            shelf.set(grid, albums.iter().map(item).collect());
        }
        app.set_artist_albums_count(self.shelves[0].count());
        app.set_artist_singles_count(self.shelves[1].count());
        app.set_artist_appears_count(self.shelves[2].count());
        app.invoke_artist_cards_changed(false);
    }

    pub fn name(&self) -> Option<String> {
        self.page.as_ref().map(|p| p.name.clone())
    }

    /// The top tracks the page shows, as track numbers.
    fn shown_top(&self) -> &[usize] {
        let count = if self.expanded {
            self.top.len()
        } else {
            SHORT_LIST
        };
        &self.top[..count.min(self.top.len())]
    }

    fn make_rows(&mut self, app: &AppWindow, grid: &Grid) {
        let Some(page) = &self.page else {
            return;
        };
        let top = |counts: &Counts| control::top_tracks(page, counts);
        self.top = self.counts.as_ref().map(top).unwrap_or_default();
        let played = self.all_counts.as_ref().is_some_and(|c| !top(c).is_empty());
        app.set_artist_has_plays(played);
        app.set_artist_has_more(self.top.len() > SHORT_LIST);
        app.set_artist_expanded(self.expanded);
        let rows: Vec<TopRow> = (self.shown_top().iter())
            .map(|&t| self.row(grid, t))
            .collect();
        // Rows that stay the same are left alone: one made again would lose focus.
        while self.rows.row_count() > rows.len() {
            self.rows.remove(self.rows.row_count() - 1);
        }
        for (n, row) in rows.into_iter().enumerate() {
            if n < self.rows.row_count() {
                self.rows.set_row_data(n, row);
            } else {
                self.rows.push(row);
            }
        }
        let paths: Vec<PathBuf> = (self.shown_top().iter())
            .map(|&t| grid.tracks()[t].path.clone())
            .collect();
        if paths != self.shown_paths {
            let focused = usize::try_from(app.get_artist_focus()).ok();
            let path = focused.and_then(|row| self.shown_paths.get(row));
            let row = path.and_then(|path| paths.iter().position(|p| p == path));
            app.invoke_artist_tracks_changed(row.map_or(-1, |row| row as i32));
            self.shown_paths = paths;
        }
    }

    fn row(&self, grid: &Grid, t: usize) -> TopRow {
        let track = &grid.tracks()[t];
        let album = grid.album_of(t);
        let art = album.and_then(|a| a.art.as_ref());
        let (art, art_state) = grid.art_for(art.map(|a| a.hash.as_str()));
        TopRow {
            title: track.title.as_str().into(),
            album: album.map(|a| a.title.as_str()).unwrap_or_default().into(),
            album_link: album.is_some(),
            time: time_text(track.length).into(),
            spoken_time: album::spoken_time(track.length).into(),
            art,
            art_state,
            playing: self.current == Some(t),
            missing: self.missing.contains(&t),
        }
    }

    fn refresh_rows(&self, grid: &Grid, wanted: impl Fn(usize) -> bool) {
        for (n, &t) in self.shown_top().iter().enumerate() {
            if wanted(t) && n < self.rows.row_count() {
                self.rows.set_row_data(n, self.row(grid, t));
            }
        }
    }

    /// The art of the top tracks and of the cards on screen.
    fn wanted_art(&self, app: &AppWindow, grid: &Grid) -> Vec<String> {
        if app.get_page() != "artist" {
            return Vec::new();
        }
        let of_track = |&t: &usize| Some(grid.album_of(t)?.art.as_ref()?.hash.clone());
        let mut hashes: Vec<String> = self.shown_top().iter().filter_map(of_track).collect();
        hashes.extend(self.shelves.iter().flat_map(Shelf::wanted));
        hashes
    }

    pub fn art_changed(&self, grid: &Grid, hash: &str) {
        for shelf in &self.shelves {
            shelf.art_changed(grid, hash);
        }
        self.refresh_rows(grid, |t| {
            let art = grid.album_of(t).and_then(|a| a.art.as_ref());
            art.is_some_and(|art| art.hash == hash)
        });
    }

    pub fn counted(&mut self, app: &AppWindow, grid: &Grid, span: Span, counts: Counts) {
        if span == Span::AllTime {
            self.all_counts = Some(counts.clone());
        }
        if span == self.choices.span {
            self.counts = Some(counts);
        }
        self.make_rows(app, grid);
    }

    pub fn set_choices(&mut self, app: &AppWindow, grid: &Grid, choices: ArtistPage) {
        let old = std::mem::replace(&mut self.choices, choices);
        app.set_artist_in_order(choices.in_order);
        app.set_artist_span(span_name(choices.span).into());
        app.set_artist_sort(sort_name(choices.sort).into());
        if choices.sort != old.sort
            && let Some(name) = self.page.as_ref().map(|p| p.name.clone())
        {
            self.page = control::artist(grid.albums(), grid.tracks(), &name, choices.sort);
            self.make_cards(app, grid);
            app.invoke_artist_to_first_cards();
        }
        if choices.span != old.span {
            app.invoke_artist_count();
        }
    }

    /// The track list number playing, if any.
    pub fn set_current(&mut self, app: &AppWindow, grid: &Grid, track: Option<usize>) {
        let old = std::mem::replace(&mut self.current, track);
        // With a new track list the page still has the old numbers, until `refresh`.
        if Arc::ptr_eq(&self.tracks, grid.tracks()) {
            self.refresh_rows(grid, |t| [old, track].contains(&Some(t)));
        }
        let album = track.and_then(|t| grid.album_place(t)).map(|a| a as i64);
        for shelf in &mut self.shelves {
            shelf.set_playing(album);
        }
        self.show_current(app);
    }

    /// The name of the list the queue plays from.
    pub fn set_playing_from(&mut self, app: &AppWindow, name: &str) {
        if self.playing_from != name {
            self.playing_from = name.to_string();
            self.show_current(app);
        }
    }

    fn show_current(&self, app: &AppWindow) {
        let has = match (&self.page, self.current) {
            (Some(page), Some(t)) => self.playing_from == page.name && page.tracks.contains(&t),
            _ => false,
        };
        app.set_artist_has_current(has);
    }

    fn is_missing(&self, row: usize) -> bool {
        (self.shown_top().get(row)).is_some_and(|t| self.missing.contains(t))
    }

    /// The top track in `row`, unless its file is gone.
    pub fn top_track(&self, row: usize) -> Option<usize> {
        let track = *self.shown_top().get(row)?;
        (!self.missing.contains(&track)).then_some(track)
    }

    /// What Play plays, without the files that are gone; from the top track in `row` if given.
    fn play_list(&self, row: Option<usize>) -> Option<(String, Vec<usize>, usize)> {
        let mut page = self.page.clone()?;
        let there = |t: &usize| !self.missing.contains(t);
        page.tracks.retain(there);
        let top: Vec<usize> = self.shown_top().iter().copied().filter(there).collect();
        let from = match row {
            Some(row) => Some(self.top_track(row)?),
            None => None,
        };
        let (list, start) = control::artist_play_list(&page, &top, self.choices.in_order, from);
        (!list.is_empty()).then_some((page.name, list, start))
    }

    /// Every track, in the order Play plays them.
    pub fn all(&self) -> Vec<usize> {
        self.play_list(None)
            .map(|(_, list, _)| list)
            .unwrap_or_default()
    }

    /// The same for any artist, as their page would be when opened.
    pub fn list_of(&self, grid: &Grid, name: &str) -> Option<Vec<usize>> {
        let page = control::artist(grid.albums(), grid.tracks(), name, self.choices.sort)?;
        let top = self.counts.as_ref().map(|c| control::top_tracks(&page, c));
        let mut top = top.unwrap_or_default();
        top.truncate(SHORT_LIST);
        Some(control::artist_play_list(&page, &top, self.choices.in_order, None).0)
    }

    /// Play: Pause while this artist plays, Resume when paused on them, else from the start.
    fn play_pause(&self, app: &AppWindow) -> Option<Command> {
        if app.get_artist_has_current() {
            return Some(match app.get_playing() {
                true => Command::Pause,
                false => Command::Resume,
            });
        }
        self.play()
    }

    fn play(&self) -> Option<Command> {
        let (name, tracks, _) = self.play_list(None)?;
        let start = Start::Whole;
        Some(Command::PlayArtist {
            name,
            tracks,
            start,
        })
    }

    fn play_row(&self, row: usize) -> Option<Command> {
        let (name, tracks, start) = self.play_list(Some(row))?;
        let start = Start::At(start);
        Some(Command::PlayArtist {
            name,
            tracks,
            start,
        })
    }

    /// The place among the grid's albums of the card with this number (`focus-item` in
    /// artist.slint).
    pub fn album_at(&self, card: i32) -> Option<usize> {
        let shelf = self
            .shelves
            .get(usize::try_from(card / SECTION - 1).ok()?)?;
        Some(shelf.id((card % SECTION) as usize)? as usize)
    }
}

/// The first letters of the first two words.
pub fn initials(name: &str) -> String {
    let first = |word: &str| word.chars().find(|c| c.is_alphanumeric());
    let letters = name.split_whitespace().filter_map(first).take(2);
    letters.flat_map(char::to_uppercase).collect()
}

/// Cuts a square picture round: Slint's software renderer clips to rectangles only.
pub fn round(mut pixels: Vec<u8>, size: u32) -> Vec<u8> {
    let middle = size as f32 / 2.0;
    for (n, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (
            (n as u32 % size) as f32 + 0.5,
            (n as u32 / size) as f32 + 0.5,
        );
        let from_edge = middle - (x - middle).hypot(y - middle);
        pixel[3] = (f32::from(pixel[3]) * (from_edge + 0.5).clamp(0.0, 1.0)) as u8;
    }
    pixels
}

/// The page asks for the art it shows, or for none when another page shows.
pub fn want_art(app: &AppWindow) {
    with_grid(|g| {
        let hashes = with_artist(|a| a.wanted_art(app, g)).unwrap_or_default();
        g.set_artist_art(hashes);
    });
}

fn album_of_card(card: i32) -> Option<(Album, Arc<Vec<Track>>)> {
    let place = with_artist(|a| a.album_at(card)).flatten()?;
    with_grid(|g| Some((g.albums().get(place)?.clone(), g.tracks().clone()))).flatten()
}

fn choose(core: &CoreHandle, change: impl FnOnce(&mut ArtistPage)) {
    if let Some(mut choices) = with_artist(|a| a.choices) {
        change(&mut choices);
        core.send(Command::SetArtistPage(choices));
    }
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_count(move || {
        let span = span_named(&w.unwrap().get_artist_span());
        // All time last: only it brings Top tracks to a page that has none yet.
        if let Some(span) = span.filter(|&s| s != Span::AllTime) {
            c.send(Command::CountPlays(span));
        }
        c.send(Command::CountPlays(Span::AllTime));
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_play_pause(move || {
        if let Some(command) = with_artist(|a| a.play_pause(&w.unwrap())).flatten() {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_artist_shuffle(move || {
        if let Some((name, tracks, _)) = with_artist(|a| a.play_list(None)).flatten() {
            let start = Start::Shuffled;
            c.send(Command::PlayArtist {
                name,
                tracks,
                start,
            });
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_add_to_queue(move || {
        let tracks = with_artist(|a| a.all()).unwrap_or_default();
        if !tracks.is_empty() {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(tracks));
        }
    });
    let c = core.clone();
    app.on_artist_toggle_order(move || choose(&c, |p| p.in_order = !p.in_order));
    let c = core.clone();
    app.on_artist_set_span(move |name| {
        if let Some(span) = span_named(&name) {
            choose(&c, |p| p.span = span);
        }
    });
    let c = core.clone();
    app.on_artist_set_sort(move |name| {
        let sorts = [ArtistSort::Newest, ArtistSort::Oldest, ArtistSort::Title];
        if let Some(sort) = sorts.into_iter().find(|&s| name == sort_name(s)) {
            choose(&c, |p| p.sort = sort);
        }
    });
    let w = app.as_weak();
    app.on_artist_toggle_expanded(move || {
        let app = w.unwrap();
        with_grid(|g| {
            with_artist(|a| {
                a.expanded = !a.expanded;
                a.make_rows(&app, g);
            })
        });
        want_art(&app);
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_play_track(move |row| {
        let row = row as usize;
        // As on the album page: Enter on a missing file shows its last known path.
        if with_artist(|a| a.is_missing(row)) == Some(true) {
            w.unwrap().invoke_artist_track_info(row as i32);
        } else if let Some(command) = with_artist(|a| a.play_row(row)).flatten() {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_add_track(move |row| {
        if let Some(track) = with_artist(|a| a.top_track(row as usize)).flatten() {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(vec![track]));
        }
    });
    let w = app.as_weak();
    app.on_artist_track_info(move |row| {
        let track = with_artist(|a| {
            let track = *a.shown_top().get(row as usize)?;
            a.tracks.get(track).cloned()
        });
        if let Some(track) = track.flatten() {
            show_info(&w.unwrap(), move || info::track(&track));
        }
    });
    let w = app.as_weak();
    app.on_artist_open_track_album(move |row| {
        let track = with_artist(|a| a.shown_top().get(row as usize).copied()).flatten();
        let key = track.and_then(|t| with_grid(|g| g.album_of(t).map(album::key_of)).flatten());
        if let Some(key) = key {
            open(&w.unwrap(), Page::Album(key));
        }
    });
    let w = app.as_weak();
    app.on_artist_open_card(move |card| {
        if let Some((album, _)) = album_of_card(card) {
            open(&w.unwrap(), Page::Album(album::key_of(&album)));
        }
    });
    let c = core.clone();
    app.on_artist_play_card(move |card| {
        if let Some(command) = album_of_card(card).and_then(|(album, _)| play_album(&album)) {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_artist_shuffle_card(move |card| {
        play_shuffled(
            &c,
            album_of_card(card).and_then(|(album, _)| play_album(&album)),
        );
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_artist_add_card(move |card| {
        if let Some((album, _)) = album_of_card(card) {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(album.tracks));
        }
    });
    let w = app.as_weak();
    app.on_artist_card_info(move |card| {
        if let Some((album, tracks)) = album_of_card(card) {
            show_info(&w.unwrap(), move || info::album(&album, &tracks));
        }
    });
    let w = app.as_weak();
    app.on_artist_columns_changed(move |columns| {
        let app = w.unwrap();
        with_grid(|g| {
            with_artist(|a| {
                for shelf in &mut a.shelves {
                    shelf.set_columns(g, columns.max(1) as usize);
                }
            })
        });
        app.invoke_artist_cards_changed(true);
    });
    let w = app.as_weak();
    app.on_artist_cards_shown(move |section, first, last| {
        with_artist(|a| {
            let shelf = &mut a.shelves[(section - 1) as usize];
            shelf.visible = first >= 0;
            shelf.shown = (first.max(0) as usize, last.max(0) as usize);
        });
        want_art(&w.unwrap());
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_are_of_the_first_two_words() {
        for (name, want) in [
            ("Miles Davis", "MD"),
            ("Björk", "B"),
            ("the national forest", "TN"),
            ("(hed) p.e.", "HP"),
            ("坂本龍一", "坂"),
            ("!!!", ""),
        ] {
            assert_eq!(initials(name), want, "{name}");
        }
    }

    #[test]
    fn a_round_photo_keeps_its_middle_and_loses_its_corners() {
        let photo = round(vec![255; 220 * 220 * 4], 220);
        let alpha = |x: usize, y: usize| photo[(y * 220 + x) * 4 + 3];
        assert_eq!(alpha(110, 110), 255);
        assert_eq!(alpha(110, 1), 255);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(20, 20), 0);
    }
}
