//! Long lists whose rows are made only when Slint asks for them, which is for the rows on
//! screen: a full row for each of 20,000 tracks cost about 15 MB in the queue panel and 45 MB
//! while typing a search (step 4.11, `docs/measurements.md`).

use std::cell::{Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use calando_core::control::Album;
use slint::{Image, Model, ModelNotify, ModelTracker, SharedString};

use crate::grid::Grid;

/// What a list knows to make its rows.
pub trait Rows {
    type Row;
    fn count(&self) -> usize;
    fn row(&self, row: usize) -> Option<Self::Row>;
}

pub struct OnDemand<S> {
    state: RefCell<S>,
    notify: ModelNotify,
}

impl<S: Rows> OnDemand<S> {
    pub fn new(state: S) -> Rc<Self> {
        Rc::new(OnDemand {
            state: RefCell::new(state),
            notify: ModelNotify::default(),
        })
    }

    pub fn state(&self) -> Ref<'_, S> {
        self.state.borrow()
    }

    /// Changes the whole list. Slint is told only once the borrow has ended: it asks for
    /// changed rows from inside the notification, which would panic on a borrowed state.
    pub fn reset(&self, change: impl FnOnce(&mut S)) {
        change(&mut self.state.borrow_mut());
        self.notify.reset();
    }

    /// Changes some rows: `change` gives which.
    pub fn change(&self, change: impl FnOnce(&mut S) -> Vec<usize>) {
        let rows = change(&mut self.state.borrow_mut());
        for row in rows {
            self.notify.row_changed(row);
        }
    }
}

impl<S: Rows + 'static> Model for OnDemand<S>
where
    S::Row: Clone,
{
    type Data = S::Row;

    fn row_count(&self) -> usize {
        self.state.borrow().count()
    }

    fn row_data(&self, row: usize) -> Option<S::Row> {
        self.state.borrow().row(row)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }
}

/// Each track's album title and art, made once per track list and shared by the lists.
#[derive(Default)]
pub struct AlbumLookup {
    /// The place in the albums of each track's album, `usize::MAX` for none.
    pub of_track: Vec<usize>,
    titles: Vec<SharedString>,
    art: Vec<Option<String>>,
}

impl AlbumLookup {
    pub fn new(albums: &[Album], tracks: usize) -> Self {
        let mut of_track = vec![usize::MAX; tracks];
        for (a, album) in albums.iter().enumerate() {
            for &t in &album.tracks {
                of_track[t] = a;
            }
        }
        AlbumLookup {
            of_track,
            titles: albums.iter().map(|a| a.title.as_str().into()).collect(),
            art: albums
                .iter()
                .map(|a| a.art.as_ref().map(|art| art.hash.clone()))
                .collect(),
        }
    }

    fn album(&self, track: usize) -> Option<usize> {
        self.of_track
            .get(track)
            .copied()
            .filter(|&a| a != usize::MAX)
    }

    pub fn title(&self, track: usize) -> SharedString {
        self.album(track)
            .map(|a| self.titles[a].clone())
            .unwrap_or_default()
    }

    pub fn art(&self, track: usize) -> Option<&str> {
        self.art[self.album(track)?].as_deref()
    }
}

/// The art of a list's rows, as the grid's cache has it, by art hash.
#[derive(Default)]
pub struct ArtImages(HashMap<String, (Image, i32)>);

impl ArtImages {
    /// The images for these tracks' art.
    pub fn of(grid: &Grid, lookup: &AlbumLookup, tracks: impl Iterator<Item = usize>) -> Self {
        let mut images = HashMap::new();
        for track in tracks {
            if let Some(hash) = lookup.art(track)
                && !images.contains_key(hash)
            {
                images.insert(hash.to_string(), grid.art_for(Some(hash)));
            }
        }
        ArtImages(images)
    }

    /// The art of a row; no art for a row without it.
    pub fn get(&self, hash: Option<&str>) -> (Image, i32) {
        hash.and_then(|h| self.0.get(h))
            .cloned()
            .unwrap_or_else(|| (Image::default(), crate::grid::NO_ART))
    }

    /// This art changed in the grid's cache; gives whether a row uses it.
    pub fn update(&mut self, grid: &Grid, hash: &str) -> bool {
        match self.0.get_mut(hash) {
            Some(image) => {
                *image = grid.art_for(Some(hash));
                true
            }
            None => false,
        }
    }
}
