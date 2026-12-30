//! Artist cards (docs/design.md sections 2, 5 and 14): the Library's Artists tab and the artists
//! a search found, with their photos, and the ways to an artist's page from rows, cards and the
//! track playing.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use calando_core::Track;
use calando_core::control::Start;
use calando_core::control::{
    self, Album, ArtistHit, ArtistSort, Command, CoreHandle, ListedArtist,
};
use slint::ComponentHandle;

use crate::adding::{album_at, pick_artist, track_at};
use crate::art::{Loaded, Pixels};
use crate::artist::{self, initials, round};
use crate::grid::Grid;
use crate::shelf::{Item, Shelf};
use crate::{
    AppWindow, Artists, NAV, Page, Source, Tab, add_to_queue, open, search, with_album,
    with_artist, with_grid, with_listed,
};

/// The photos' size on a card.
const PHOTO: u32 = 160;
/// Photos are kept with the album thumbnails, whose names are hashes, under their artist's name.
const PHOTO_KEY: &str = "artist/";

pub fn photo_key(name: &str) -> String {
    format!("{PHOTO_KEY}{name}")
}

pub fn is_photo(key: &str) -> bool {
    key.starts_with(PHOTO_KEY)
}

/// The track list the photos are looked for by, for the thread that reads them.
pub type PhotoTracks = Arc<Mutex<Arc<Vec<Track>>>>;

/// Reads the photo of the artist a key names.
pub fn photo_reader(
    current: PhotoTracks,
    folders: Vec<PathBuf>,
) -> impl FnMut(&str) -> Loaded + Send + 'static {
    let mut tracks: Arc<Vec<Track>> = Arc::default();
    let mut albums: Vec<Album> = Vec::new();
    move |key| loop {
        let now = current.lock().expect("photo tracks").clone();
        if !Arc::ptr_eq(&now, &tracks) {
            albums = control::albums(&now);
            tracks = now;
        }
        let name = key.strip_prefix(PHOTO_KEY).unwrap_or(key);
        let photo = control::artist(&albums, &tracks, name, ArtistSort::default())
            .and_then(|page| control::artist_photo(&page, &albums, &tracks, &folders))
            .and_then(|path| control::read_photo(&path, PHOTO));
        // Looked for by an older list, it could be wrongly missing.
        if !Arc::ptr_eq(&current.lock().expect("photo tracks"), &tracks) {
            continue;
        }
        return match photo {
            Some(pixels) => Loaded::Pixels(Pixels::clone_from_slice(
                &round(pixels, PHOTO),
                PHOTO,
                PHOTO,
            )),
            None => Loaded::Broken,
        };
    }
}

pub struct Listed {
    /// The Artists tab's artists and those a search found, with their cards.
    all: Vec<ListedArtist>,
    found: Vec<ListedArtist>,
    tab_cards: Shelf,
    found_cards: Shelf,
    /// `all` is of the newest track list.
    made: bool,
    /// The artist whose page the queue plays from, while a track plays.
    playing: Option<String>,
}

impl Listed {
    pub fn new(app: &AppWindow) -> Self {
        let listed = Listed {
            all: Vec::new(),
            found: Vec::new(),
            tab_cards: Shelf::new(),
            found_cards: Shelf::new(),
            made: false,
            playing: None,
        };
        app.set_listed_rows(listed.tab_cards.rows());
        app.set_search_artist_rows(listed.found_cards.rows());
        listed
    }

    /// A new track list: the cards are made again now if the tab shows, else when it next does.
    pub fn set_tracks(&mut self, app: &AppWindow, grid: &Grid, shown: bool) {
        self.made = false;
        if shown {
            self.show(app, grid);
        }
    }

    /// The tab is about to show.
    pub fn show(&mut self, app: &AppWindow, grid: &Grid) {
        if self.made {
            return;
        }
        self.made = true;
        self.all = control::artists(grid.albums(), grid.tracks());
        self.all.retain(|a| a.albums + a.singles > 0);
        self.tab_cards.set_playing(place(&self.all, &self.playing));
        self.tab_cards.set(grid, items(&self.all));
        app.set_listed_count(self.tab_cards.count());
        app.invoke_listed_rows_changed(false, false);
    }

    pub fn set_found(&mut self, app: &AppWindow, grid: &Grid, hits: &[ArtistHit]) {
        self.found = hits.iter().map(|h| h.artist.clone()).collect();
        self.found_cards
            .set_playing(place(&self.found, &self.playing));
        self.found_cards.set(grid, items(&self.found));
        self.show_found(app, false);
    }

    fn show_found(&self, app: &AppWindow, new_width: bool) {
        app.set_search_first_artists(self.found_cards.first_row());
        app.set_search_artist_count(self.found_cards.count());
        app.invoke_listed_rows_changed(true, new_width);
    }

    fn cards(&mut self, found: bool) -> &mut Shelf {
        match found {
            true => &mut self.found_cards,
            false => &mut self.tab_cards,
        }
    }

    fn set_columns(&mut self, app: &AppWindow, grid: &Grid, found: bool, columns: usize) {
        if !self.cards(found).set_columns(grid, columns) {
            return;
        }
        match found {
            true => self.show_found(app, true),
            false => app.invoke_listed_rows_changed(false, true),
        }
    }

    pub fn name(&self, found: bool, pos: usize) -> Option<String> {
        let artists = if found { &self.found } else { &self.all };
        artists.get(pos).map(|a| a.name.clone())
    }

    /// The artist whose page the queue plays from, or none.
    pub fn set_playing(&mut self, name: Option<&str>) {
        self.playing = name.map(str::to_string);
        self.tab_cards.set_playing(place(&self.all, &self.playing));
        self.found_cards
            .set_playing(place(&self.found, &self.playing));
    }

    pub fn is_playing(&self, name: &str) -> bool {
        self.playing.as_deref() == Some(name)
    }

    pub fn art_changed(&self, grid: &Grid, key: &str) {
        self.tab_cards.art_changed(grid, key);
        self.found_cards.art_changed(grid, key);
    }
}

fn place(artists: &[ListedArtist], name: &Option<String>) -> Option<i64> {
    let name = name.as_ref()?;
    let place = artists.iter().position(|a| a.name == *name)?;
    Some(place as i64)
}

fn items(artists: &[ListedArtist]) -> Vec<Item> {
    let item = |(id, artist): (i64, &ListedArtist)| Item {
        id,
        name: artist.name.clone(),
        size: control::artist_size(artist),
        year: String::new(),
        folder: false,
        initials: Some(initials(&artist.name)),
        covers: vec![photo_key(&artist.name)],
    };
    (0..).zip(artists).map(item).collect()
}

/// The cards on screen ask for their photos, and those of a page or tab that went no longer do.
pub fn want_art() {
    let (tab, found) = NAV.with(|n| match n.borrow().page {
        Page::Library(Tab::Artists) => (true, false),
        Page::Search(_, search::Tab::All | search::Tab::Artists) => (false, true),
        _ => (false, false),
    });
    with_grid(|g| {
        let keys = with_listed(|l| {
            l.tab_cards.visible = tab;
            l.found_cards.visible = found;
            let mut keys = l.tab_cards.wanted();
            keys.extend(l.found_cards.wanted());
            keys
        });
        g.set_listed_art(keys.unwrap_or_default());
    });
}

/// The artists a row, a card or the track playing leads to. On an artist's page those are the
/// other ones.
fn led_to(source: Source, index: i32) -> Vec<String> {
    let album = match source {
        Source::Album => with_album(|a| a.album().cloned()).flatten(),
        _ => album_at(source, index)
            .and_then(|a| with_grid(|g| g.albums().get(a).cloned()).flatten()),
    };
    let names = match album {
        Some(album) => with_grid(|g| control::artists_of_album(&album, g.tracks())),
        None => track_at(source, index).and_then(|t| {
            with_grid(|g| g.tracks().get(t).map(control::artists_of_track)).flatten()
        }),
    };
    let mut names = names.unwrap_or_default();
    if matches!(source, Source::ArtistTrack | Source::ArtistCard)
        && let Some(here) = with_artist(|a| a.name()).flatten()
    {
        names.retain(|name| name.to_lowercase() != here.to_lowercase());
    }
    names
}

/// Opens the artist's page, whatever case the name is written in.
pub fn open_named(app: &AppWindow, name: &str) {
    if let Some(page) = with_grid(|g| artist::find(g, name)).flatten() {
        open(app, Page::Artist(page.name));
    }
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    let artists = app.global::<Artists>();
    artists.on_known(|source, index| !led_to(source, index).is_empty());
    let w = app.as_weak();
    artists.on_open(move |source, index, x, y| {
        let app = w.unwrap();
        let mut names = led_to(source, index);
        match names.len() {
            0 => {}
            1 => open_named(&app, &names.remove(0)),
            _ => pick_artist(&app, names, (x, y)),
        }
    });
    let name = |found, pos| with_listed(|l| l.name(found, pos as usize)).flatten();
    let w = app.as_weak();
    app.on_listed_open(move |found, pos| {
        if let Some(name) = name(found, pos) {
            open(&w.unwrap(), Page::Artist(name));
        }
    });
    let c = core.clone();
    app.on_listed_play(move |found, pos| {
        if let Some(command) = name(found, pos).and_then(|name| play(&name, Start::Whole)) {
            c.send(command);
        }
    });
    let c = core.clone();
    app.on_listed_shuffle(move |found, pos| {
        if let Some(command) = name(found, pos).and_then(|name| play(&name, Start::Shuffled)) {
            c.send(command);
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_listed_add(move |found, pos| {
        let tracks = name(found, pos).map(|name| tracks_of(&name));
        if let Some(tracks) = tracks.filter(|t| !t.is_empty()) {
            add_to_queue(&w.unwrap(), &c, Command::AddToQueue(tracks));
        }
    });
    app.on_listed_shown(|found, first, last| {
        with_listed(|l| l.cards(found).shown = (first.max(0) as usize, last.max(0) as usize));
        want_art();
    });
    let w = app.as_weak();
    app.on_listed_columns_changed(move |found, n| {
        let app = w.unwrap();
        with_grid(|g| with_listed(|l| l.set_columns(&app, g, found, n.max(1) as usize)));
        want_art();
    });
}

/// Plays the artist as Play on their page does.
pub fn play(name: &str, start: Start) -> Option<Command> {
    let tracks = tracks_of(name);
    (!tracks.is_empty()).then(|| Command::PlayArtist {
        name: name.to_string(),
        tracks,
        start,
    })
}

/// The track is one of the artist's, not one queued by hand in between.
pub fn is_on_page(name: &str, track: usize) -> bool {
    let page = with_grid(|g| artist::find(g, name)).flatten();
    page.is_some_and(|page| page.tracks.contains(&track))
}

/// Every track of the artist's page, in the order Play on it plays them.
pub fn tracks_of(name: &str) -> Vec<usize> {
    let tracks = with_grid(|g| with_artist(|a| a.list_of(g, name)));
    tracks.flatten().flatten().unwrap_or_default()
}
