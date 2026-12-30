//! The Library's Tracks tab (docs/design.md sections 2 and 14): every track in the order of the
//! column clicked last, and the commands its rows send. The rows are made the first time the tab
//! shows, so a big library costs nothing while only the Albums tab is used.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Command, TrackSort};
use slint::ModelRc;

use crate::album::{spoken_time, time};
use crate::grid::Grid;
use crate::rows::{AlbumLookup, OnDemand, Rows};
use crate::{AppWindow, ListRow};

pub fn sort_name(sort: TrackSort) -> &'static str {
    match sort {
        TrackSort::Title => "Title",
        TrackSort::Artist => "Artist",
        TrackSort::Album => "Album",
        TrackSort::Time => "Time",
    }
}

pub fn sort_from_name(name: &str) -> Option<TrackSort> {
    [
        TrackSort::Title,
        TrackSort::Artist,
        TrackSort::Album,
        TrackSort::Time,
    ]
    .into_iter()
    .find(|&s| sort_name(s) == name)
}

pub struct TrackList {
    tracks: Arc<Vec<Track>>,
    /// The row of each track.
    row_of: Vec<usize>,
    sort: TrackSort,
    reversed: bool,
    rows: Rc<OnDemand<ListRows>>,
    /// The rows match the track list and order.
    made: bool,
    /// The file of the row selected when the track list last changed, to select it again
    /// once the rows are made.
    keep: Option<PathBuf>,
}

#[derive(Default)]
struct ListRows {
    tracks: Arc<Vec<Track>>,
    lookup: Rc<AlbumLookup>,
    /// Track list numbers, in the rows' order.
    order: Vec<usize>,
    playing: Option<usize>,
}

impl Rows for ListRows {
    type Row = ListRow;

    fn count(&self) -> usize {
        self.order.len()
    }

    fn row(&self, row: usize) -> Option<ListRow> {
        let t = *self.order.get(row)?;
        let track = &self.tracks[t];
        Some(ListRow {
            title: track.title.as_str().into(),
            artist: control::artist_text(track).into(),
            artist_link: !control::artists_of_track(track).is_empty(),
            album: self.lookup.title(t),
            time: time(track.length).into(),
            spoken_time: spoken_time(track.length).into(),
            playing: self.playing == Some(t),
        })
    }
}

impl TrackList {
    pub fn new(app: &AppWindow) -> Self {
        let rows = OnDemand::new(ListRows::default());
        app.set_list_rows(ModelRc::from(rows.clone()));
        let sort = TrackSort::Artist;
        app.set_list_sort(sort_name(sort).into());
        TrackList {
            tracks: Arc::new(Vec::new()),
            row_of: Vec::new(),
            sort,
            reversed: false,
            rows,
            made: false,
            keep: None,
        }
    }

    /// A new track list: the rows are made again now if the tab shows, else when it next does.
    /// Gives the row to select when they were made: the track of the `selected` row, which
    /// may have moved, as a scan adds tracks above it.
    pub fn set_tracks(
        &mut self,
        tracks: Arc<Vec<Track>>,
        grid: &Grid,
        selected: usize,
        shown: bool,
    ) -> Option<i32> {
        if self.made {
            self.keep = self.track_of(selected).map(|t| self.tracks[t].path.clone());
        }
        self.tracks = tracks;
        self.rows.reset(|rows| rows.playing = None);
        self.made = false;
        shown.then(|| self.make(grid))
    }

    /// The tab is about to show: the row to select if the rows were made again.
    pub fn show(&mut self, grid: &Grid) -> Option<i32> {
        (!self.made).then(|| self.make(grid))
    }

    /// A click on a column header: a new column sorts A-Z, the same one turns round.
    pub fn set_sort(&mut self, app: &AppWindow, grid: &Grid, sort: TrackSort) {
        if sort == self.sort {
            self.reversed = !self.reversed;
        } else {
            self.sort = sort;
            self.reversed = false;
        }
        app.set_list_sort(sort_name(self.sort).into());
        app.set_list_reversed(self.reversed);
        self.keep = None;
        self.make(grid);
    }

    pub fn set_playing(&mut self, track: Option<usize>) {
        let made = self.made;
        let row_of = &self.row_of;
        self.rows.change(|rows| {
            if track == rows.playing {
                return Vec::new();
            }
            let old = std::mem::replace(&mut rows.playing, track);
            if !made {
                return Vec::new();
            }
            [old, track]
                .into_iter()
                .flatten()
                .filter_map(|t| row_of.get(t).copied())
                .filter(|&row| row != usize::MAX)
                .collect()
        });
    }

    /// Plays from a row on through the list in its order (docs/design.md section 14).
    pub fn play_row(&self, row: usize) -> Option<Command> {
        let rows = self.rows.state();
        (row < rows.order.len()).then(|| Command::PlayList {
            name: "Tracks".to_string(),
            tracks: rows.order.clone(),
            start: Some(row),
        })
    }

    pub fn track_of(&self, row: usize) -> Option<usize> {
        self.rows.state().order.get(row).copied()
    }

    /// Makes the rows; gives the new row of the kept track, or -1.
    fn make(&mut self, grid: &Grid) -> i32 {
        let order = control::sorted_tracks(grid.albums(), &self.tracks, self.sort, self.reversed);
        self.row_of = vec![usize::MAX; self.tracks.len()];
        for (row, &t) in order.iter().enumerate() {
            self.row_of[t] = row;
        }
        let tracks = self.tracks.clone();
        self.rows.reset(|rows| {
            rows.tracks = tracks;
            rows.lookup = grid.lookup();
            rows.order = order;
        });
        self.made = true;
        let keep = self.keep.take();
        keep.and_then(|path| self.tracks.iter().position(|t| t.path == path))
            .map_or(-1, |t| self.row_of[t] as i32)
    }
}
