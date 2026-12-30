//! Album cards (docs/design.md sections 2, 5, 14 and 16): the Albums tab's grid and the search
//! results' albums, in rows of cards, with their art loaded while the rows are on screen.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Album, Command, Sort, Start};
use slint::{Image, Model, ModelRc, VecModel};

use crate::art::{Cache, Loaded, Loader};
use crate::listed::is_photo;
use crate::rows::AlbumLookup;
use crate::{AppWindow, Card, GridRow};

pub const NO_ART: i32 = 0;
const LOADING: i32 = 1;
const SHOWN: i32 = 2;

pub fn sort_name(sort: Sort) -> &'static str {
    match sort {
        Sort::Artist => "Artist",
        Sort::Album => "Album",
        Sort::Year => "Year",
        Sort::RecentlyAdded => "Recently added",
    }
}

pub fn sort_from_name(name: &str) -> Option<Sort> {
    [Sort::Artist, Sort::Album, Sort::Year, Sort::RecentlyAdded]
        .into_iter()
        .find(|&s| sort_name(s) == name)
}

/// The two sets of cards: the Library's Albums tab and the search results' albums.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cards {
    Library,
    Search,
}

/// One set of cards in rows, each row as wide as the main area allows.
struct View {
    /// Album positions in `albums`, in the cards' order.
    order: Vec<usize>,
    columns: usize,
    rows: Rc<VecModel<GridRow>>,
    row_models: Vec<Rc<VecModel<Card>>>,
    /// Card places of each art hash.
    places: HashMap<String, Vec<usize>>,
    shown: (usize, usize),
    /// Art of the rows on screen, and of a row either side.
    on_screen: Vec<String>,
    near: Vec<String>,
}

impl View {
    fn new() -> Self {
        View {
            order: Vec::new(),
            columns: 1,
            rows: Rc::new(VecModel::default()),
            row_models: Vec::new(),
            places: HashMap::new(),
            shown: (0, 0),
            on_screen: Vec::new(),
            near: Vec::new(),
        }
    }
}

pub struct Grid {
    tracks: Arc<Vec<Track>>,
    albums: Vec<Album>,
    lookup: Rc<AlbumLookup>,
    sort: Sort,
    library: View,
    search: View,
    playing: Option<usize>,
    cache: Cache,
    loader: Loader,
    /// Artists' photos, on a thread of their own: they are in the music folders, which can be on
    /// a slow or sleeping disk.
    photos: Loader,
    /// Art whose thumbnail file was not there yet; asked again after Thumbnails ready.
    missing: HashSet<String>,
    /// Art whose thumbnail file cannot be read: shown as no art until a scan makes it again.
    broken: HashSet<String>,
    on_screen: HashSet<String>,
    /// The playing album's art, for the bottom bar.
    bar: Option<String>,
    /// Art the search page shows outside its cards: its top result and track rows on screen.
    search_art: Vec<String>,
    /// The art of the queue panel's rows on screen.
    queue_art: Vec<String>,
    now_art: Vec<String>,
    /// The art of the playlist page: its cover and its rows on screen.
    playlist_art: Vec<String>,
    /// The covers of the playlists the search found.
    found_art: Vec<String>,
    /// The art of the artist page: its top tracks and its cards on screen.
    artist_art: Vec<String>,
    /// The photos of the artist cards on screen.
    listed_art: Vec<String>,
    /// The art of Home and of its "Show all" pages.
    home_art: Vec<String>,
}

impl Grid {
    pub fn new(app: &AppWindow, loader: Loader, photos: Loader) -> Self {
        let (library, search) = (View::new(), View::new());
        app.set_grid_rows(ModelRc::from(library.rows.clone()));
        app.set_search_grid_rows(ModelRc::from(search.rows.clone()));
        Grid {
            tracks: Arc::new(Vec::new()),
            albums: Vec::new(),
            lookup: Rc::default(),
            sort: Sort::Artist,
            library,
            search,
            playing: None,
            cache: Cache::default(),
            loader,
            photos,
            missing: HashSet::new(),
            broken: HashSet::new(),
            on_screen: HashSet::new(),
            bar: None,
            search_art: Vec::new(),
            queue_art: Vec::new(),
            now_art: Vec::new(),
            playlist_art: Vec::new(),
            found_art: Vec::new(),
            artist_art: Vec::new(),
            listed_art: Vec::new(),
            home_art: Vec::new(),
        }
    }

    fn view(&self, cards: Cards) -> &View {
        match cards {
            Cards::Library => &self.library,
            Cards::Search => &self.search,
        }
    }

    fn view_mut(&mut self, cards: Cards) -> &mut View {
        self.view_and_albums(cards).0
    }

    fn view_and_albums(&mut self, cards: Cards) -> (&mut View, &[Album]) {
        match cards {
            Cards::Library => (&mut self.library, &self.albums),
            Cards::Search => (&mut self.search, &self.albums),
        }
    }

    /// A new track list. The search's cards point into the old albums until the search runs
    /// again or they are cleared, which the caller does next: emptying them here would lose the
    /// selected card.
    pub fn set_tracks(&mut self, app: &AppWindow, tracks: Arc<Vec<Track>>) {
        self.albums = control::albums(&tracks);
        self.lookup = Rc::new(AlbumLookup::new(&self.albums, tracks.len()));
        self.tracks = tracks;
        self.playing = None;
        // An artist without a photo may have one now.
        self.broken.retain(|key| !is_photo(key));
        self.library.order = control::sorted(&self.albums, &self.tracks, self.sort);
        self.rebuild(app, Cards::Library, false);
    }

    pub fn set_sort(&mut self, app: &AppWindow, sort: Sort) {
        if sort == self.sort {
            return;
        }
        self.sort = sort;
        app.set_sort(sort_name(sort).into());
        self.library.order = control::sorted(&self.albums, &self.tracks, self.sort);
        self.rebuild(app, Cards::Library, false);
        app.invoke_grid_to_start();
    }

    /// The search results' albums, as places in [`Grid::albums`].
    pub fn set_search(&mut self, app: &AppWindow, albums: Vec<usize>) {
        self.search.order = albums;
        self.rebuild(app, Cards::Search, false);
    }

    pub fn set_columns(&mut self, app: &AppWindow, cards: Cards, columns: usize) {
        let columns = columns.max(1);
        if columns != self.view(cards).columns {
            self.view_mut(cards).columns = columns;
            self.rebuild(app, cards, true);
        }
    }

    fn rebuild(&mut self, app: &AppWindow, cards: Cards, new_width: bool) {
        let made: Vec<Card> = (0..self.view(cards).order.len())
            .map(|pos| self.card(cards, pos))
            .collect();
        let (view, albums) = self.view_and_albums(cards);
        view.places.clear();
        for (pos, &a) in view.order.iter().enumerate() {
            if let Some(art) = &albums[a].art {
                view.places.entry(art.hash.clone()).or_default().push(pos);
            }
        }
        view.row_models = made
            .chunks(view.columns)
            .map(|chunk| Rc::new(VecModel::from(chunk.to_vec())))
            .collect();
        view.rows.set_vec(
            view.row_models
                .iter()
                .map(|cards| GridRow {
                    cards: ModelRc::from(cards.clone()),
                })
                .collect::<Vec<_>>(),
        );
        let count = view.order.len() as i32;
        let (first, last) = view.shown;
        match cards {
            Cards::Library => {
                app.set_album_count(count);
                app.invoke_grid_rows_changed(new_width);
            }
            Cards::Search => {
                let first = view.row_models.first().cloned().unwrap_or_default();
                app.set_search_first_cards(ModelRc::from(first));
                app.set_search_album_count(count);
                app.invoke_search_grid_rows_changed(new_width);
            }
        }
        self.rows_shown(cards, first, last);
    }

    /// The image of this art if in memory, and its state as a card shows it.
    pub fn art_for(&self, hash: Option<&str>) -> (Image, i32) {
        match hash {
            Some(hash) if !self.broken.contains(hash) => match self.cache.get(hash) {
                Some(image) => (image, SHOWN),
                None => (Image::default(), LOADING),
            },
            _ => (Image::default(), NO_ART),
        }
    }

    fn card(&self, cards: Cards, pos: usize) -> Card {
        self.album_card(self.view(cards).order[pos], pos)
    }

    /// The card of the album at place `a` in `albums`, as the one at `pos` of its set.
    pub fn album_card(&self, a: usize, pos: usize) -> Card {
        let album = &self.albums[a];
        let (art, art_state) = self.art_for(album.art.as_ref().map(|a| a.hash.as_str()));
        Card {
            pos: pos as i32,
            title: album.title.as_str().into(),
            artist: album.artist.as_str().into(),
            year: album.year.map(|y| y.to_string()).unwrap_or_default().into(),
            art,
            art_state,
            playing: self.playing == Some(a),
            ..Card::default()
        }
    }

    fn refresh(&self, cards: Cards, pos: usize) {
        let view = self.view(cards);
        let (row, col) = (pos / view.columns, pos % view.columns);
        if let Some(models) = view.row_models.get(row)
            && col < models.row_count()
        {
            models.set_row_data(col, self.card(cards, pos));
        }
    }

    /// Refreshes every card, in both sets, that shows this art.
    fn refresh_art(&self, hash: &str) {
        for cards in [Cards::Library, Cards::Search] {
            for &pos in self.view(cards).places.get(hash).into_iter().flatten() {
                self.refresh(cards, pos);
            }
        }
    }

    /// Rows `first` to `last` of a set are on screen: their art is wanted, then a row either
    /// side. The cards of a set not shown keep no claim on art.
    pub fn rows_shown(&mut self, cards: Cards, first: usize, last: usize) {
        let (view, albums) = self.view_and_albums(cards);
        view.shown = (first, last);
        let (mut on_screen, mut near) = (Vec::new(), Vec::new());
        for row in first.saturating_sub(1)..=last + 1 {
            for pos in row * view.columns..((row + 1) * view.columns).min(view.order.len()) {
                if let Some(art) = &albums[view.order[pos]].art {
                    if (first..=last).contains(&row) {
                        on_screen.push(art.hash.clone());
                    } else {
                        near.push(art.hash.clone());
                    }
                }
            }
        }
        view.on_screen = on_screen;
        view.near = near;
        self.want();
    }

    /// The set of cards not on screen stops asking for art.
    pub fn hide(&mut self, cards: Cards) {
        let view = self.view_mut(cards);
        view.on_screen.clear();
        view.near.clear();
        self.want();
    }

    fn want(&mut self) {
        let on_screen: Vec<String> = self
            .search_art
            .iter()
            .chain(&self.queue_art)
            .chain(&self.now_art)
            .chain(&self.playlist_art)
            .chain(&self.found_art)
            .chain(&self.artist_art)
            .chain(&self.listed_art)
            .chain(&self.home_art)
            .chain(&self.library.on_screen)
            .chain(&self.search.on_screen)
            .cloned()
            .collect();
        self.cache.touch(on_screen.iter().map(String::as_str));
        let bar = self.bar.clone().filter(|h| !self.cache.contains(h));
        let wanted: Vec<String> = bar
            .into_iter()
            .chain(on_screen.iter().cloned())
            .chain(self.library.near.iter().cloned())
            .chain(self.search.near.iter().cloned())
            .filter(|h| {
                !self.cache.contains(h) && !self.missing.contains(h) && !self.broken.contains(h)
            })
            .collect();
        self.on_screen = on_screen.into_iter().collect();
        let (photos, wanted) = wanted.into_iter().partition(|key| is_photo(key));
        self.photos.want(photos);
        self.loader.want(wanted);
    }

    /// The search page shows this art outside its cards: it is wanted as if on screen.
    pub fn set_search_art(&mut self, hashes: Vec<String>) {
        self.search_art = hashes;
        self.want();
    }

    /// The queue panel shows this art on its rows: it is wanted as if on screen.
    pub fn set_queue_art(&mut self, hashes: Vec<String>) {
        self.queue_art = hashes;
        self.want();
    }

    /// The playlist page shows this art: it is wanted as if on screen.
    pub fn set_playlist_art(&mut self, hashes: Vec<String>) {
        self.playlist_art = hashes;
        self.want();
    }

    /// The search page shows these covers of playlists: they are wanted as if on screen.
    pub fn set_found_art(&mut self, hashes: Vec<String>) {
        self.found_art = hashes;
        self.want();
    }

    /// The artist page shows this art: it is wanted as if on screen.
    pub fn set_artist_art(&mut self, hashes: Vec<String>) {
        self.artist_art = hashes;
        self.want();
    }

    /// These artist cards are on screen, by their photos' keys.
    pub fn set_listed_art(&mut self, keys: Vec<String>) {
        self.listed_art = keys;
        self.want();
    }

    /// Home shows this art: it is wanted as if on screen.
    pub fn set_home_art(&mut self, hashes: Vec<String>) {
        self.home_art = hashes;
        self.want();
    }

    /// The side panel's Now playing tab shows this art: it is wanted as if on screen.
    pub fn set_now_art(&mut self, hashes: Vec<String>) {
        self.now_art = hashes;
        self.want();
    }

    /// Gives the art whose look changed, loaded or dropped, for the search page's rows.
    pub fn art_loaded(&mut self, app: &AppWindow, hash: String, loaded: Loaded) -> Vec<String> {
        let pixels = match loaded {
            Loaded::Pixels(pixels) => pixels,
            Loaded::Missing => {
                self.missing.insert(hash);
                return Vec::new();
            }
            Loaded::Broken => {
                self.broken.insert(hash.clone());
                self.refresh_art(&hash);
                return vec![hash];
            }
        };
        if self.cache.contains(&hash) {
            return Vec::new();
        }
        let on_screen = self.on_screen.contains(&hash);
        let (image, dropped) = self.cache.insert(hash.clone(), pixels, on_screen);
        for gone in &dropped {
            self.refresh_art(gone);
        }
        self.refresh_art(&hash);
        if self.bar.as_deref() == Some(hash.as_str()) {
            app.set_track_art(image);
            app.set_has_track_art(true);
        }
        let mut changed = dropped;
        changed.push(hash);
        changed
    }

    pub fn thumbnails_ready(&mut self, hashes: &[String]) {
        for hash in hashes {
            self.missing.remove(hash);
            self.broken.remove(hash);
        }
        self.want();
        if let Some(hash) = self.bar.clone()
            && hashes.contains(&hash)
        {
            self.loader.want_first(hash);
        }
    }

    /// The track list number playing, if any: marks its album and shows its art in the bar.
    pub fn set_playing(&mut self, app: &AppWindow, track: Option<usize>) {
        let album = track
            .and_then(|t| self.lookup.of_track.get(t).copied())
            .filter(|&a| a != usize::MAX);
        if album != self.playing {
            let old = self.playing;
            self.playing = album;
            for a in [old, album].into_iter().flatten() {
                for cards in [Cards::Library, Cards::Search] {
                    if let Some(pos) = self.view(cards).order.iter().position(|&x| x == a) {
                        self.refresh(cards, pos);
                    }
                }
            }
        }
        self.bar = album
            .and_then(|a| self.albums[a].art.as_ref())
            .map(|art| art.hash.clone());
        match &self.bar {
            Some(hash) => match self.cache.get(hash) {
                Some(image) => {
                    app.set_track_art(image);
                    app.set_has_track_art(true);
                }
                None => {
                    app.set_has_track_art(false);
                    self.loader.want_first(hash.clone());
                }
            },
            None => {
                app.set_has_track_art(false);
                app.set_track_art(Image::default());
            }
        }
    }

    pub fn play(&self, cards: Cards, pos: usize) -> Option<Command> {
        play_album(&self.albums[self.album_at(cards, pos)?])
    }

    pub fn add_to_queue(&self, cards: Cards, pos: usize) -> Option<Command> {
        Some(Command::AddToQueue(
            self.albums[self.album_at(cards, pos)?].tracks.clone(),
        ))
    }

    pub fn albums(&self) -> &[Album] {
        &self.albums
    }

    pub fn tracks(&self) -> &Arc<Vec<Track>> {
        &self.tracks
    }

    pub fn album_of(&self, track: usize) -> Option<&Album> {
        self.albums.get(self.album_place(track)?)
    }

    /// The place in `albums` of the album this track is on.
    pub fn album_place(&self, track: usize) -> Option<usize> {
        let place = *self.lookup.of_track.get(track)?;
        (place != usize::MAX).then_some(place)
    }

    pub fn lookup(&self) -> Rc<AlbumLookup> {
        self.lookup.clone()
    }

    /// The place in `albums` of the card at `pos`.
    pub fn album_at(&self, cards: Cards, pos: usize) -> Option<usize> {
        self.view(cards).order.get(pos).copied()
    }

    /// The thumbnail, if it is in memory.
    pub fn thumbnail(&self, hash: &str) -> Option<Image> {
        self.cache.get(hash)
    }

    pub fn art_report(&self) -> String {
        let s = self.cache.stats;
        format!(
            "art: {} thumbnails loaded, {} dropped, peak {} bytes, now {} bytes, budget {} bytes",
            s.loaded,
            s.dropped,
            s.peak_bytes,
            self.cache.bytes(),
            crate::art::BUDGET
        )
    }
}

pub fn play_album(album: &Album) -> Option<Command> {
    Some(Command::PlayAlbum {
        name: album.title.clone(),
        tracks: album.tracks.clone(),
        start: Start::Whole,
    })
}
