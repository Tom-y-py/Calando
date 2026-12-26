//! The Albums tab's grid (docs/design.md sections 2, 14 and 16): albums in rows of cards, with
//! their art loaded while the rows are on screen.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Album, Command, Sort};
use slint::{Image, Model, ModelRc, VecModel};

use crate::art::{Cache, Loaded, Loader};
use crate::{AppWindow, Card, GridRow};

const NO_ART: i32 = 0;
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

pub struct Grid {
    tracks: Arc<Vec<Track>>,
    albums: Vec<Album>,
    album_of_track: Vec<usize>,
    /// Album positions in `albums`, in the sort order.
    order: Vec<usize>,
    sort: Sort,
    columns: usize,
    rows: Rc<VecModel<GridRow>>,
    row_models: Vec<Rc<VecModel<Card>>>,
    /// Card places of each art hash.
    places: HashMap<String, Vec<usize>>,
    playing: Option<usize>,
    shown: (usize, usize),
    cache: Cache,
    loader: Loader,
    /// Art whose thumbnail file was not there yet; asked again after Thumbnails ready.
    missing: HashSet<String>,
    /// Art whose thumbnail file cannot be read: shown as no art until a scan makes it again.
    broken: HashSet<String>,
    on_screen: HashSet<String>,
    /// The playing album's art, for the bottom bar.
    bar: Option<String>,
}

impl Grid {
    pub fn new(app: &AppWindow, loader: Loader) -> Self {
        let rows = Rc::new(VecModel::default());
        app.set_grid_rows(ModelRc::from(rows.clone()));
        Grid {
            tracks: Arc::new(Vec::new()),
            albums: Vec::new(),
            album_of_track: Vec::new(),
            order: Vec::new(),
            sort: Sort::Artist,
            columns: 1,
            rows,
            row_models: Vec::new(),
            places: HashMap::new(),
            playing: None,
            shown: (0, 0),
            cache: Cache::default(),
            loader,
            missing: HashSet::new(),
            broken: HashSet::new(),
            on_screen: HashSet::new(),
            bar: None,
        }
    }

    pub fn set_tracks(&mut self, app: &AppWindow, tracks: Arc<Vec<Track>>) {
        self.albums = control::albums(&tracks);
        self.album_of_track = vec![usize::MAX; tracks.len()];
        for (a, album) in self.albums.iter().enumerate() {
            for &t in &album.tracks {
                self.album_of_track[t] = a;
            }
        }
        self.tracks = tracks;
        self.playing = None;
        self.order = control::sorted(&self.albums, &self.tracks, self.sort);
        self.rebuild(app, false);
    }

    pub fn set_sort(&mut self, app: &AppWindow, sort: Sort) {
        if sort == self.sort {
            return;
        }
        self.sort = sort;
        app.set_sort(sort_name(sort).into());
        self.order = control::sorted(&self.albums, &self.tracks, self.sort);
        self.rebuild(app, false);
        app.invoke_grid_to_start();
    }

    pub fn set_columns(&mut self, app: &AppWindow, columns: usize) {
        let columns = columns.max(1);
        if columns != self.columns {
            self.columns = columns;
            self.rebuild(app, true);
        }
    }

    fn rebuild(&mut self, app: &AppWindow, new_width: bool) {
        self.places.clear();
        for (pos, &a) in self.order.iter().enumerate() {
            if let Some(art) = &self.albums[a].art {
                self.places.entry(art.hash.clone()).or_default().push(pos);
            }
        }
        self.row_models = (0..self.order.len())
            .step_by(self.columns)
            .map(|start| {
                let end = (start + self.columns).min(self.order.len());
                Rc::new(VecModel::from(
                    (start..end).map(|pos| self.card(pos)).collect::<Vec<_>>(),
                ))
            })
            .collect();
        self.rows.set_vec(
            self.row_models
                .iter()
                .map(|cards| GridRow {
                    cards: ModelRc::from(cards.clone()),
                })
                .collect::<Vec<_>>(),
        );
        app.set_album_count(self.order.len() as i32);
        app.invoke_grid_rows_changed(new_width);
        let (first, last) = self.shown;
        self.rows_shown(first, last);
    }

    fn card(&self, pos: usize) -> Card {
        let a = self.order[pos];
        let album = &self.albums[a];
        let (art, art_state) = match &album.art {
            Some(art) if !self.broken.contains(&art.hash) => match self.cache.get(&art.hash) {
                Some(image) => (image, SHOWN),
                None => (Image::default(), LOADING),
            },
            _ => (Image::default(), NO_ART),
        };
        Card {
            pos: pos as i32,
            title: album.title.as_str().into(),
            artist: album.artist.as_str().into(),
            year: album.year.map(|y| y.to_string()).unwrap_or_default().into(),
            art,
            art_state,
            playing: self.playing == Some(a),
        }
    }

    fn refresh(&self, pos: usize) {
        let (row, col) = (pos / self.columns, pos % self.columns);
        if let Some(cards) = self.row_models.get(row)
            && col < cards.row_count()
        {
            cards.set_row_data(col, self.card(pos));
        }
    }

    /// Rows `first` to `last` are on screen: their art is wanted, then a row either side.
    pub fn rows_shown(&mut self, first: usize, last: usize) {
        self.shown = (first, last);
        let mut on_screen = Vec::new();
        let mut near = Vec::new();
        let rows = first.saturating_sub(1)..=last + 1;
        for row in rows {
            for pos in row * self.columns..((row + 1) * self.columns).min(self.order.len()) {
                if let Some(art) = &self.albums[self.order[pos]].art {
                    if (first..=last).contains(&row) {
                        on_screen.push(art.hash.clone());
                    } else {
                        near.push(art.hash.clone());
                    }
                }
            }
        }
        self.cache.touch(on_screen.iter().map(String::as_str));
        let bar = self.bar.clone().filter(|h| !self.cache.contains(h));
        let wanted: Vec<String> = bar
            .into_iter()
            .chain(on_screen.iter().cloned())
            .chain(near)
            .filter(|h| {
                !self.cache.contains(h) && !self.missing.contains(h) && !self.broken.contains(h)
            })
            .collect();
        self.on_screen = on_screen.into_iter().collect();
        self.loader.want(wanted);
    }

    pub fn art_loaded(&mut self, app: &AppWindow, hash: String, loaded: Loaded) {
        let pixels = match loaded {
            Loaded::Pixels(pixels) => pixels,
            Loaded::Missing => {
                self.missing.insert(hash);
                return;
            }
            Loaded::Broken => {
                self.broken.insert(hash.clone());
                for &pos in self.places.get(&hash).into_iter().flatten() {
                    self.refresh(pos);
                }
                return;
            }
        };
        if self.cache.contains(&hash) {
            return;
        }
        let on_screen = self.on_screen.contains(&hash);
        let (image, dropped) = self.cache.insert(hash.clone(), pixels, on_screen);
        for gone in &dropped {
            for &pos in self.places.get(gone).into_iter().flatten() {
                self.refresh(pos);
            }
        }
        for &pos in self.places.get(&hash).into_iter().flatten() {
            self.refresh(pos);
        }
        if self.bar.as_deref() == Some(hash.as_str()) {
            app.set_track_art(image);
            app.set_has_track_art(true);
        }
    }

    pub fn thumbnails_ready(&mut self, hashes: &[String]) {
        for hash in hashes {
            self.missing.remove(hash);
            self.broken.remove(hash);
        }
        let (first, last) = self.shown;
        self.rows_shown(first, last);
        if let Some(hash) = self.bar.clone()
            && hashes.contains(&hash)
        {
            self.loader.want_first(hash);
        }
    }

    /// The track list number playing, if any: marks its album and shows its art in the bar.
    pub fn set_playing(&mut self, app: &AppWindow, track: Option<usize>) {
        let album = track
            .and_then(|t| self.album_of_track.get(t).copied())
            .filter(|&a| a != usize::MAX);
        if album != self.playing {
            let old = self.playing;
            self.playing = album;
            for a in [old, album].into_iter().flatten() {
                if let Some(pos) = self.order.iter().position(|&x| x == a) {
                    self.refresh(pos);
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

    pub fn play(&self, pos: usize) -> Option<Command> {
        let album = &self.albums[*self.order.get(pos)?];
        Some(Command::PlayList {
            name: album.title.clone(),
            tracks: album.tracks.clone(),
            start: 0,
        })
    }

    pub fn add_to_queue(&self, pos: usize) -> Option<Command> {
        Some(Command::AddToQueue(
            self.albums[*self.order.get(pos)?].tracks.clone(),
        ))
    }

    pub fn albums(&self) -> &[Album] {
        &self.albums
    }

    pub fn tracks(&self) -> &Arc<Vec<Track>> {
        &self.tracks
    }

    /// The place in `albums` of the card at `pos`.
    pub fn album_at(&self, pos: usize) -> Option<usize> {
        self.order.get(pos).copied()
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
