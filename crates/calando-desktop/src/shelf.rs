//! Cards of artists, playlists, folders and an artist's albums (docs/design.md sections 2, 4, 5
//! and 8), in rows as wide as the main area allows: the Artists tab, what a folder's page holds,
//! the artists and playlists a search found, and the sections of an artist's page.

use std::rc::Rc;

use slint::{Image, Model, ModelRc, VecModel};

use crate::grid::{Grid, NO_ART};
use crate::{Card, GridRow};

/// Card looks beside those of the album cards (`art-state` in grid.slint).
pub const COVERS: i32 = 3;
const FOLDER: i32 = 4;

pub struct Item {
    pub id: i64,
    pub name: String,
    /// "Playlist, 42 tracks", or an album's artist
    pub size: String,
    /// An album's; empty for others.
    pub year: String,
    pub folder: bool,
    /// Of an artist, for one without a photo.
    pub initials: Option<String>,
    /// Art of four albums, or of one.
    pub covers: Vec<String>,
}

/// The card of the album at this place among the grid's albums, which is its id.
pub fn album_item(grid: &Grid, a: usize) -> Item {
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
}

pub struct Shelf {
    items: Vec<Item>,
    columns: usize,
    rows: Rc<VecModel<GridRow>>,
    row_models: Vec<Rc<VecModel<Card>>>,
    playing: Option<i64>,
    /// The rows on screen, while the page shows.
    pub shown: (usize, usize),
    pub visible: bool,
}

impl Shelf {
    pub fn new() -> Self {
        Shelf {
            items: Vec::new(),
            columns: 1,
            rows: Rc::default(),
            row_models: Vec::new(),
            playing: None,
            shown: (0, 0),
            visible: false,
        }
    }

    pub fn rows(&self) -> ModelRc<GridRow> {
        ModelRc::from(self.rows.clone())
    }

    pub fn first_row(&self) -> ModelRc<Card> {
        ModelRc::from(self.row_models.first().cloned().unwrap_or_default())
    }

    pub fn count(&self) -> i32 {
        self.items.len() as i32
    }

    pub fn id(&self, pos: usize) -> Option<i64> {
        self.items.get(pos).map(|item| item.id)
    }

    /// The cards change in place: a new card in the place of the old would be made while the old
    /// still holds focus, and lose it.
    pub fn set(&mut self, grid: &Grid, items: Vec<Item>) {
        self.items = items;
        let cards: Vec<Card> = (0..self.items.len()).map(|n| self.card(grid, n)).collect();
        let rows = cards.len().div_ceil(self.columns);
        while self.row_models.len() > rows {
            self.row_models.pop();
            self.rows.remove(self.row_models.len());
        }
        for (row, cards) in cards.chunks(self.columns).enumerate() {
            match self.row_models.get(row) {
                Some(model) => fit(model, cards),
                None => {
                    let model = Rc::new(VecModel::from(cards.to_vec()));
                    self.row_models.push(model.clone());
                    self.rows.push(GridRow {
                        cards: ModelRc::from(model),
                    });
                }
            }
        }
    }

    /// Gives whether that is a new width.
    pub fn set_columns(&mut self, grid: &Grid, columns: usize) -> bool {
        let new = columns != self.columns;
        if new {
            self.columns = columns.max(1);
            self.rebuild(grid);
        }
        new
    }

    fn rebuild(&mut self, grid: &Grid) {
        let cards: Vec<Card> = (0..self.items.len()).map(|n| self.card(grid, n)).collect();
        self.row_models = (cards.chunks(self.columns))
            .map(|chunk| Rc::new(VecModel::from(chunk.to_vec())))
            .collect();
        let rows = self.row_models.iter().map(|cards| GridRow {
            cards: ModelRc::from(cards.clone()),
        });
        self.rows.set_vec(rows.collect::<Vec<_>>());
    }

    fn card(&self, grid: &Grid, pos: usize) -> Card {
        let item = &self.items[pos];
        let mut covers = Vec::new();
        let (art, art_state) = match &item.covers[..] {
            _ if item.folder => (Image::default(), FOLDER),
            [] => (Image::default(), NO_ART),
            [hash] => grid.art_for(Some(hash)),
            hashes => {
                covers.extend(hashes.iter().map(|h| grid.art_for(Some(h)).0));
                (Image::default(), COVERS)
            }
        };
        Card {
            pos: pos as i32,
            title: item.name.as_str().into(),
            artist: item.size.as_str().into(),
            year: item.year.as_str().into(),
            art,
            art_state,
            covers: ModelRc::from(Rc::new(VecModel::from(covers))),
            playing: self.playing == Some(item.id),
            round: item.initials.is_some(),
            initials: item.initials.as_deref().unwrap_or_default().into(),
        }
    }

    fn refresh(&self, grid: &Grid, pos: usize) {
        self.row_models[pos / self.columns].set_row_data(pos % self.columns, self.card(grid, pos));
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, grid: &Grid, hash: &str) {
        for (pos, item) in self.items.iter().enumerate() {
            if item.covers.iter().any(|h| h == hash) {
                self.refresh(grid, pos);
            }
        }
    }

    pub fn set_playing(&mut self, playing: Option<i64>) {
        let old = std::mem::replace(&mut self.playing, playing);
        if old == playing {
            return;
        }
        for (pos, item) in self.items.iter().enumerate() {
            if [old, playing].contains(&Some(item.id)) {
                let row = &self.row_models[pos / self.columns];
                if let Some(mut card) = row.row_data(pos % self.columns) {
                    card.playing = playing == Some(item.id);
                    row.set_row_data(pos % self.columns, card);
                }
            }
        }
    }

    /// The art of the first row, which the search's All tab shows, and of the rows on screen
    /// with one either side.
    pub fn wanted(&self) -> Vec<String> {
        if !self.visible {
            return Vec::new();
        }
        let (first, last) = (self.shown.0.saturating_sub(1), self.shown.1 + 1);
        let rows = self.items.chunks(self.columns).enumerate();
        rows.filter(|(row, _)| *row == 0 || (first..=last).contains(row))
            .flat_map(|(_, items)| items.iter().flat_map(|item| item.covers.iter().cloned()))
            .collect()
    }
}

/// Makes the model hold these cards or rows, keeping the lines it has.
pub fn fit<T: Clone + 'static>(model: &VecModel<T>, cards: &[T]) {
    while model.row_count() > cards.len() {
        model.remove(model.row_count() - 1);
    }
    for (n, card) in cards.iter().enumerate() {
        if n < model.row_count() {
            model.set_row_data(n, card.clone());
        } else {
            model.push(card.clone());
        }
    }
}
