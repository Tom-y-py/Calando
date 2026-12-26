//! The Library's Tracks tab (docs/design.md sections 2 and 14): every track in the order of the
//! column clicked last, and the commands its rows send. The rows are made the first time the tab
//! shows, so a big library costs nothing while only the Albums tab is used.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Album, Command, TrackSort};
use slint::{Model, ModelRc, VecModel};

use crate::album::{spoken_time, time};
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
    /// Track list numbers, in the rows' order.
    order: Vec<usize>,
    /// The row of each track.
    row_of: Vec<usize>,
    sort: TrackSort,
    reversed: bool,
    rows: Rc<VecModel<ListRow>>,
    /// The rows match the track list and order.
    made: bool,
    playing: Option<usize>,
    /// The file of the row selected when the track list last changed, to select it again
    /// once the rows are made.
    keep: Option<PathBuf>,
}

impl TrackList {
    pub fn new(app: &AppWindow) -> Self {
        let rows = Rc::new(VecModel::default());
        app.set_list_rows(ModelRc::from(rows.clone()));
        let sort = TrackSort::Artist;
        app.set_list_sort(sort_name(sort).into());
        TrackList {
            tracks: Arc::new(Vec::new()),
            order: Vec::new(),
            row_of: Vec::new(),
            sort,
            reversed: false,
            rows,
            made: false,
            playing: None,
            keep: None,
        }
    }

    /// A new track list: the rows are made again now if the tab shows, else when it next does.
    /// Gives the row to select when they were made: the track of the `selected` row, which
    /// may have moved, as a scan adds tracks above it.
    pub fn set_tracks(
        &mut self,
        tracks: Arc<Vec<Track>>,
        albums: &[Album],
        selected: usize,
        shown: bool,
    ) -> Option<i32> {
        if self.made {
            self.keep = self.track_of(selected).map(|t| self.tracks[t].path.clone());
        }
        self.tracks = tracks;
        self.playing = None;
        self.made = false;
        shown.then(|| self.make(albums))
    }

    /// The tab is about to show: the row to select if the rows were made again.
    pub fn show(&mut self, albums: &[Album]) -> Option<i32> {
        (!self.made).then(|| self.make(albums))
    }

    /// A click on a column header: a new column sorts A-Z, the same one turns round.
    pub fn set_sort(&mut self, app: &AppWindow, albums: &[Album], sort: TrackSort) {
        if sort == self.sort {
            self.reversed = !self.reversed;
        } else {
            self.sort = sort;
            self.reversed = false;
        }
        app.set_list_sort(sort_name(self.sort).into());
        app.set_list_reversed(self.reversed);
        self.keep = None;
        self.make(albums);
    }

    pub fn set_playing(&mut self, track: Option<usize>) {
        if track == self.playing {
            return;
        }
        let old = std::mem::replace(&mut self.playing, track);
        if !self.made {
            return;
        }
        for (t, playing) in [(old, false), (track, true)] {
            let Some(row) = t.and_then(|t| self.row_of.get(t).copied()) else {
                continue;
            };
            if let Some(mut data) = self.rows.row_data(row) {
                data.playing = playing;
                self.rows.set_row_data(row, data);
            }
        }
    }

    /// Plays from a row on through the list in its order (docs/design.md section 14).
    pub fn play_row(&self, row: usize) -> Option<Command> {
        (row < self.order.len()).then(|| Command::PlayList {
            name: "Tracks".to_string(),
            tracks: self.order.clone(),
            start: row,
        })
    }

    pub fn track_of(&self, row: usize) -> Option<usize> {
        self.order.get(row).copied()
    }

    /// Makes the rows; gives the new row of the kept track, or -1.
    fn make(&mut self, albums: &[Album]) -> i32 {
        self.order = control::sorted_tracks(albums, &self.tracks, self.sort, self.reversed);
        self.row_of = vec![usize::MAX; self.tracks.len()];
        let mut album_of = vec![""; self.tracks.len()];
        for album in albums {
            for &t in &album.tracks {
                album_of[t] = album.title.as_str();
            }
        }
        let rows: Vec<ListRow> = self
            .order
            .iter()
            .enumerate()
            .map(|(row, &t)| {
                self.row_of[t] = row;
                let track = &self.tracks[t];
                ListRow {
                    title: track.title.as_str().into(),
                    artist: control::artist_text(track).into(),
                    album: album_of[t].into(),
                    time: time(track.length).into(),
                    spoken_time: spoken_time(track.length).into(),
                    playing: self.playing == Some(t),
                }
            })
            .collect();
        self.rows.set_vec(rows);
        self.made = true;
        let keep = self.keep.take();
        keep.and_then(|path| self.tracks.iter().position(|t| t.path == path))
            .map_or(-1, |t| self.row_of[t] as i32)
    }
}
