//! The search results page (docs/design.md sections 5 and 14) on top of the core's search:
//! track rows and the top result with the matching parts in bold, and the albums found, which
//! the grid shows as cards. The index is built again only when a search runs after the track
//! list changed.

use std::ops::Range;
use std::rc::Rc;

use calando_core::control::{self, Album, Command, SearchIndex, SearchResults, Top};
use slint::{ModelRc, VecModel};

use crate::album::{spoken_time, time};
use crate::grid::{Grid, play_album};
use crate::{AppWindow, Piece, SearchRow, TopResult};

/// The "Next from" name of tracks played from the results.
const NEXT_FROM: &str = "Search results";
/// Track rows on the All tab.
const ALL_ROWS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    All,
    Tracks,
    Albums,
}

pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::All => "All",
        Tab::Tracks => "Tracks",
        Tab::Albums => "Albums",
    }
}

pub fn tab_named(name: &str) -> Tab {
    match name {
        "Tracks" => Tab::Tracks,
        "Albums" => Tab::Albums,
        _ => Tab::All,
    }
}

/// What opening the top result does.
pub enum Opened {
    Album(usize),
    Play(Command),
}

pub struct Search {
    /// None after the track list changed.
    index: Option<SearchIndex>,
    text: String,
    results: SearchResults,
    rows: Rc<VecModel<SearchRow>>,
    /// The art hash of each row's album.
    row_art: Vec<Option<String>>,
    /// Rows on screen.
    shown: (usize, usize),
    top_art: Option<String>,
    playing: Option<usize>,
    /// The text last sent to the recent searches.
    remembered: Option<String>,
}

impl Search {
    pub fn new(app: &AppWindow) -> Self {
        let rows = Rc::new(VecModel::default());
        app.set_search_rows(ModelRc::from(rows.clone()));
        Search {
            index: None,
            text: String::new(),
            results: SearchResults::default(),
            rows,
            row_art: Vec::new(),
            shown: (0, ALL_ROWS - 1),
            top_art: None,
            playing: None,
            remembered: None,
        }
    }

    /// The track list changed: the results point into the old track list, so they go, and the
    /// next search builds the index again.
    pub fn stale(&mut self, app: &AppWindow) {
        self.index = None;
        self.results = SearchResults::default();
        self.rows.set_vec(Vec::new());
        self.row_art.clear();
        self.top_art = None;
        self.playing = None;
        app.set_search_top(TopResult::default());
    }

    /// A recent search was forgotten or all were cleared: the same text may be stored again.
    pub fn forget_remembered(&mut self) {
        self.remembered = None;
    }

    /// Searches and shows the results. Gives whether the text is new, which puts the page back
    /// to its start; the same text again (a rescan, Back) keeps places, clamped.
    pub fn run(&mut self, app: &AppWindow, grid: &mut Grid, text: &str) -> bool {
        let fresh = text != self.text;
        self.text = text.to_string();
        let index = self
            .index
            .get_or_insert_with(|| SearchIndex::new(grid.tracks(), grid.albums()));
        self.results = index.search(text);
        self.make(app, grid);
        fresh
    }

    fn make(&mut self, app: &AppWindow, grid: &mut Grid) {
        let tracks = grid.tracks().clone();
        self.row_art.clear();
        let rows: Vec<SearchRow> = self
            .results
            .tracks
            .iter()
            .map(|hit| {
                let track = &tracks[hit.track];
                let album = grid.album_of(hit.track);
                let art = album.and_then(|a| a.art.as_ref()).map(|a| a.hash.clone());
                let (image, state) = grid.art_for(art.as_deref());
                self.row_art.push(art);
                let artist = control::artist_text(track);
                let (album_pieces, file, album_text) = match &hit.file_name {
                    Some((name, marks)) => (pieces(name, marks), true, name.clone()),
                    None => {
                        let title = album.map(|a| a.title.clone()).unwrap_or_default();
                        (pieces(&title, &[]), false, title)
                    }
                };
                let mut name = format!("{}, {}", track.title, artist);
                if !album_text.is_empty() {
                    name.push_str(&format!(", {album_text}"));
                }
                name.push_str(&format!(", {}", spoken_time(track.length)));
                SearchRow {
                    title: pieces(&track.title, &hit.title_marks),
                    artist: pieces(&artist, &hit.artist_marks),
                    album: album_pieces,
                    file,
                    time: time(track.length).into(),
                    name: name.into(),
                    playing: self.playing == Some(hit.track),
                    art: image,
                    art_state: state,
                }
            })
            .collect();
        self.rows.set_vec(rows);
        grid.set_search(app, self.results.albums.iter().map(|h| h.album).collect());
        self.top_art = match self.results.top {
            Some(Top::Album(a)) => grid.albums()[a].art.as_ref().map(|a| a.hash.clone()),
            Some(Top::Track(t)) => grid
                .album_of(t)
                .and_then(|a| a.art.as_ref())
                .map(|a| a.hash.clone()),
            None => None,
        };
        self.show_top(app, grid);
        self.want(grid);
    }

    fn show_top(&self, app: &AppWindow, grid: &Grid) {
        let (art, art_state) = grid.art_for(self.top_art.as_deref());
        let top = match self.results.top {
            Some(Top::Album(a)) => {
                let album = &grid.albums()[a];
                let hit = self.results.albums.iter().find(|h| h.album == a);
                let none = Vec::new();
                TopResult {
                    kind: "album".into(),
                    title: pieces(&album.title, hit.map_or(&none, |h| &h.title_marks)),
                    artist: pieces(&album.artist, hit.map_or(&none, |h| &h.artist_marks)),
                    name: format!("Top result: {}, album, {}", album.title, album.artist).into(),
                    playing: self.playing.is_some_and(|t| album.tracks.contains(&t)),
                    art,
                    art_state,
                }
            }
            Some(Top::Track(t)) => {
                let track = &grid.tracks()[t];
                let artist = control::artist_text(track);
                let hit = self.results.tracks.iter().find(|h| h.track == t);
                let none = Vec::new();
                TopResult {
                    kind: "track".into(),
                    title: pieces(&track.title, hit.map_or(&none, |h| &h.title_marks)),
                    artist: pieces(&artist, hit.map_or(&none, |h| &h.artist_marks)),
                    name: format!("Top result: {}, track, {}", track.title, artist).into(),
                    playing: self.playing == Some(t),
                    art,
                    art_state,
                }
            }
            None => TopResult::default(),
        };
        app.set_search_top(top);
    }

    /// Track rows `first` to `last` are on screen.
    pub fn rows_shown(&mut self, grid: &mut Grid, first: usize, last: usize) {
        self.shown = (first, last);
        self.want(grid);
    }

    fn want(&self, grid: &mut Grid) {
        let (first, last) = self.shown;
        let rows = self
            .row_art
            .iter()
            .skip(first)
            .take((last + 1).saturating_sub(first))
            .flatten();
        grid.set_search_art(self.top_art.iter().chain(rows).cloned().collect());
    }

    /// The page is left: its art is no longer wanted.
    pub fn hide(&self, grid: &mut Grid) {
        grid.set_search_art(Vec::new());
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, app: &AppWindow, grid: &Grid, hash: &str) {
        for (row, art) in self.row_art.iter().enumerate() {
            if art.as_deref() != Some(hash) {
                continue;
            }
            if let Some(mut data) = slint::Model::row_data(&*self.rows, row) {
                (data.art, data.art_state) = grid.art_for(Some(hash));
                slint::Model::set_row_data(&*self.rows, row, data);
            }
        }
        if self.top_art.as_deref() == Some(hash) {
            self.show_top(app, grid);
        }
    }

    pub fn set_playing(&mut self, app: &AppWindow, grid: &Grid, track: Option<usize>) {
        if track == self.playing {
            return;
        }
        self.playing = track;
        for (row, hit) in self.results.tracks.iter().enumerate() {
            if let Some(mut data) = slint::Model::row_data(&*self.rows, row) {
                let playing = Some(hit.track) == track;
                if data.playing != playing {
                    data.playing = playing;
                    slint::Model::set_row_data(&*self.rows, row, data);
                }
            }
        }
        self.show_top(app, grid);
    }

    /// Plays from a row on through the other track results (docs/design.md section 14).
    pub fn play_row(&self, row: usize) -> Option<Command> {
        (row < self.results.tracks.len()).then(|| Command::PlayList {
            name: NEXT_FROM.to_string(),
            tracks: self.results.tracks.iter().map(|h| h.track).collect(),
            start: row,
        })
    }

    pub fn track_of(&self, row: usize) -> Option<usize> {
        self.results.tracks.get(row).map(|h| h.track)
    }

    /// Enter on the top result: an album opens, a track plays, as a track row does.
    pub fn open_top(&self) -> Option<Opened> {
        match self.results.top? {
            Top::Album(a) => Some(Opened::Album(a)),
            Top::Track(t) => self.play_track(t).map(Opened::Play),
        }
    }

    pub fn play_top(&self, albums: &[Album]) -> Option<Command> {
        match self.results.top? {
            Top::Album(a) => play_album(&albums[a]),
            Top::Track(t) => self.play_track(t),
        }
    }

    fn play_track(&self, track: usize) -> Option<Command> {
        let row = self.results.tracks.iter().position(|h| h.track == track)?;
        self.play_row(row)
    }

    /// The search to put at the top of the recent searches, once per text.
    pub fn remember(&mut self) -> Option<Command> {
        if self.text.trim().is_empty() || self.remembered.as_deref() == Some(self.text.as_str()) {
            return None;
        }
        self.remembered = Some(self.text.clone());
        Some(Command::RememberSearch(self.text.clone()))
    }
}

/// `text` cut at the matched byte ranges, the matches marked bold.
fn pieces(text: &str, marks: &[Range<usize>]) -> ModelRc<Piece> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut push = |range: Range<usize>, bold: bool| {
        if let Some(part) = text.get(range).filter(|p| !p.is_empty()) {
            out.push(Piece {
                text: part.into(),
                bold,
            });
        }
    };
    for mark in marks {
        if mark.start < at {
            continue;
        }
        push(at..mark.start, false);
        push(mark.clone(), true);
        at = mark.end;
    }
    push(at..text.len(), false);
    ModelRc::from(Rc::new(VecModel::from(out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;

    fn parts(text: &str, marks: &[Range<usize>]) -> Vec<(String, bool)> {
        pieces(text, marks)
            .iter()
            .map(|p| (p.text.to_string(), p.bold))
            .collect()
    }

    #[test]
    fn marks_cut_the_text_into_bold_pieces() {
        assert_eq!(
            parts("Blue in Green", &[0..4, 8..13]),
            [
                ("Blue".into(), true),
                (" in ".into(), false),
                ("Green".into(), true)
            ]
        );
        assert_eq!(parts("Björk", &[]), [("Björk".into(), false)]);
        assert_eq!(
            parts("Björk", &[Range { start: 0, end: 4 }]),
            [("Bjö".into(), true), ("rk".into(), false)]
        );
    }
}
