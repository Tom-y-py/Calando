//! The search results page (docs/design.md sections 5 and 14) on top of the core's search:
//! track rows and the top result with the matching parts in bold, and the albums found, which
//! the grid shows as cards; the artists and playlists found go to their own cards. The index is built again only when a search runs after the track
//! list changed.

use std::ops::Range;
use std::rc::Rc;

use std::sync::Arc;

use calando_core::Track;
use calando_core::control::{self, Album, Command, SearchIndex, SearchResults, Top, TrackHit};
use slint::{ModelRc, VecModel};

use crate::album::{spoken_time, time};
use crate::artist::initials;
use crate::grid::{Grid, play_album};
use crate::listed::{Listed, photo_key};
use crate::playlist::Playlists;
use crate::rows::{AlbumLookup, ArtImages, OnDemand, Rows};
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
    Artists,
    Playlists,
}

pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::All => "All",
        Tab::Tracks => "Tracks",
        Tab::Albums => "Albums",
        Tab::Artists => "Artists",
        Tab::Playlists => "Playlists",
    }
}

pub fn tab_named(name: &str) -> Tab {
    match name {
        "Tracks" => Tab::Tracks,
        "Albums" => Tab::Albums,
        "Artists" => Tab::Artists,
        "Playlists" => Tab::Playlists,
        _ => Tab::All,
    }
}

/// What opening the top result does.
pub enum Opened {
    Artist(String),
    Album(usize),
    Playlist(i64),
    Play(Command),
}

pub struct Search {
    /// None after the track list changed, and while another page shows.
    index: Option<SearchIndex>,
    text: String,
    /// The results but their tracks, which are in `rows`.
    results: SearchResults,
    rows: Rc<OnDemand<SearchRows>>,
    /// Rows on screen.
    shown: (usize, usize),
    top_art: Option<String>,
    /// The name and size of a playlist that is the top result.
    top_playlist: (String, String),
    playing: Option<usize>,
    /// The top result is the artist the queue plays from.
    playing_artist: bool,
    /// The text last sent to the recent searches.
    remembered: Option<String>,
}

impl Search {
    pub fn new(app: &AppWindow) -> Self {
        let rows = OnDemand::new(SearchRows::default());
        app.set_search_rows(ModelRc::from(rows.clone()));
        Search {
            index: None,
            text: String::new(),
            results: SearchResults::default(),
            rows,
            shown: (0, ALL_ROWS - 1),
            top_art: None,
            top_playlist: Default::default(),
            playing: None,
            playing_artist: false,
            remembered: None,
        }
    }

    /// The track list changed: the results point into the old track list, so they go, and the
    /// next search builds the index again.
    pub fn stale(&mut self, app: &AppWindow) {
        self.index = None;
        self.results = SearchResults::default();
        self.rows.reset(|rows| *rows = SearchRows::default());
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
    pub fn run(
        &mut self,
        app: &AppWindow,
        grid: &mut Grid,
        playlists: &mut Playlists,
        listed: &mut Listed,
        text: &str,
    ) -> bool {
        let fresh = text != self.text;
        self.text = text.to_string();
        let index = self
            .index
            .get_or_insert_with(|| SearchIndex::new(grid.tracks(), grid.albums()));
        self.results = index.search(text, playlists.nodes());
        self.make(app, grid, playlists, listed);
        fresh
    }

    /// The tracks found for the "Add songs" window, by number. The index is the one of this page,
    /// which does not show meanwhile.
    pub fn songs(&mut self, grid: &Grid, text: &str) -> Vec<usize> {
        let index = self
            .index
            .get_or_insert_with(|| SearchIndex::new(grid.tracks(), grid.albums()));
        let found = index.search(text, &[]);
        found.tracks.iter().map(|hit| hit.track).collect()
    }

    fn make(
        &mut self,
        app: &AppWindow,
        grid: &mut Grid,
        playlists: &mut Playlists,
        listed: &mut Listed,
    ) {
        let hits = std::mem::take(&mut self.results.tracks);
        let lookup = grid.lookup();
        let art = ArtImages::of(grid, &lookup, hits.iter().map(|h| h.track));
        let tracks = grid.tracks().clone();
        let playing = self.playing;
        self.rows.reset(|rows| {
            *rows = SearchRows {
                tracks,
                lookup,
                hits,
                playing,
                art,
            }
        });
        grid.set_search(app, self.results.albums.iter().map(|h| h.album).collect());
        listed.set_found(app, grid, &self.results.artists);
        self.playing_artist = match self.results.top {
            Some(Top::Artist(a)) => listed.is_playing(&self.results.artists[a].artist.name),
            _ => false,
        };
        let found: Vec<i64> = self.results.playlists.iter().map(|h| h.id).collect();
        playlists.set_found(app, grid, &found);
        let top_playlist = match self.results.top {
            Some(Top::Playlist(id)) => playlists.nodes().iter().find(|n| n.id == id),
            _ => None,
        };
        self.top_playlist = top_playlist
            .map(|n| (n.name.clone(), playlists.size(n)))
            .unwrap_or_default();
        self.top_art = match self.results.top {
            Some(Top::Artist(a)) => Some(photo_key(&self.results.artists[a].artist.name)),
            Some(Top::Playlist(_)) => {
                top_playlist.and_then(|n| playlists.covers_of(grid, n).into_iter().next())
            }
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
            Some(Top::Artist(a)) => {
                let hit = &self.results.artists[a];
                let name = &hit.artist.name;
                TopResult {
                    kind: "artist".into(),
                    title: pieces(name, &hit.name_marks),
                    artist: pieces(&control::artist_size(&hit.artist), &[]),
                    name: format!("Top result: {name}, artist").into(),
                    playing: self.playing_artist,
                    art,
                    art_state,
                    initials: initials(name).into(),
                }
            }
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
                    ..Default::default()
                }
            }
            Some(Top::Playlist(id)) => {
                let (name, size) = &self.top_playlist;
                let hit = self.results.playlists.iter().find(|h| h.id == id);
                TopResult {
                    kind: "playlist".into(),
                    title: pieces(name, hit.map_or(&[], |h| &h.name_marks)),
                    artist: pieces(size, &[]),
                    name: format!("Top result: {name}, playlist, {size}").into(),
                    playing: false,
                    art,
                    art_state,
                    ..Default::default()
                }
            }
            Some(Top::Track(t)) => {
                let track = &grid.tracks()[t];
                let artist = control::artist_text(track);
                let rows = self.rows.state();
                let hit = rows.hits.iter().find(|h| h.track == t);
                let none = Vec::new();
                TopResult {
                    kind: "track".into(),
                    title: pieces(&track.title, hit.map_or(&none, |h| &h.title_marks)),
                    artist: pieces(&artist, hit.map_or(&none, |h| &h.artist_marks)),
                    name: format!("Top result: {}, track, {}", track.title, artist).into(),
                    playing: self.playing == Some(t),
                    art,
                    art_state,
                    ..Default::default()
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
        let rows = self.rows.state();
        let shown = (rows.hits.iter())
            .skip(first)
            .take((last + 1).saturating_sub(first))
            .filter_map(|h| rows.lookup.art(h.track))
            .map(str::to_string);
        grid.set_search_art(self.top_art.iter().cloned().chain(shown).collect());
    }

    /// The page is left: its art is no longer wanted. The index takes 4.4 MB for 20,000 tracks
    /// (step 4.11), and coming back searches again anyway.
    pub fn hide(&mut self, grid: &mut Grid) {
        self.index = None;
        grid.set_search_art(Vec::new());
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, app: &AppWindow, grid: &Grid, hash: &str) {
        self.rows.change(|rows| {
            if !rows.art.update(grid, hash) {
                return Vec::new();
            }
            (rows.hits.iter().enumerate())
                .filter(|(_, h)| rows.lookup.art(h.track) == Some(hash))
                .map(|(row, _)| row)
                .collect()
        });
        if self.top_art.as_deref() == Some(hash) {
            self.show_top(app, grid);
        }
    }

    pub fn set_playing(&mut self, app: &AppWindow, grid: &Grid, track: Option<usize>) {
        if track == self.playing {
            return;
        }
        let old = std::mem::replace(&mut self.playing, track);
        self.rows.change(|rows| {
            rows.playing = track;
            (rows.hits.iter().enumerate())
                .filter(|(_, h)| [old, track].contains(&Some(h.track)))
                .map(|(row, _)| row)
                .collect()
        });
        self.show_top(app, grid);
    }

    /// The artist whose page the queue plays from, or none.
    pub fn set_playing_artist(&mut self, app: &AppWindow, grid: &Grid, name: Option<&str>) {
        if let Some(Top::Artist(a)) = self.results.top {
            self.playing_artist = name == Some(self.results.artists[a].artist.name.as_str());
            self.show_top(app, grid);
        }
    }

    /// Plays from a row on through the other track results (docs/design.md section 14).
    pub fn play_row(&self, row: usize) -> Option<Command> {
        let rows = self.rows.state();
        (row < rows.hits.len()).then(|| Command::PlayList {
            name: NEXT_FROM.to_string(),
            tracks: rows.hits.iter().map(|h| h.track).collect(),
            start: Some(row),
        })
    }

    pub fn track_of(&self, row: usize) -> Option<usize> {
        self.rows.state().hits.get(row).map(|h| h.track)
    }

    /// Enter on the top result: an album opens, a track plays, as a track row does.
    pub fn open_top(&self) -> Option<Opened> {
        match self.results.top? {
            Top::Artist(a) => Some(Opened::Artist(self.results.artists[a].artist.name.clone())),
            Top::Album(a) => Some(Opened::Album(a)),
            Top::Playlist(id) => Some(Opened::Playlist(id)),
            Top::Track(t) => self.play_track(t).map(Opened::Play),
        }
    }

    /// Shift+Enter on it. An artist is played by the caller, by [`Search::open_top`]'s name.
    pub fn play_top(
        &self,
        albums: &[Album],
        tracks: &[Track],
        playlists: &mut Playlists,
    ) -> Option<Command> {
        match self.results.top? {
            Top::Artist(_) => None,
            Top::Album(a) => play_album(&albums[a]),
            Top::Playlist(id) => playlists.play(tracks, id),
            Top::Track(t) => self.play_track(t),
        }
    }

    fn play_track(&self, track: usize) -> Option<Command> {
        let row = (self.rows.state().hits.iter()).position(|h| h.track == track)?;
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

#[derive(Default)]
struct SearchRows {
    tracks: Arc<Vec<Track>>,
    lookup: Rc<AlbumLookup>,
    hits: Vec<TrackHit>,
    playing: Option<usize>,
    art: ArtImages,
}

impl Rows for SearchRows {
    type Row = SearchRow;

    fn count(&self) -> usize {
        self.hits.len()
    }

    fn row(&self, row: usize) -> Option<SearchRow> {
        let hit = self.hits.get(row)?;
        let track = &self.tracks[hit.track];
        let artist = control::artist_text(track);
        let (album, file, album_text) = match &hit.file_name {
            Some((name, marks)) => (pieces(name, marks), true, name.clone()),
            None => {
                let title = self.lookup.title(hit.track);
                (pieces(&title, &[]), false, title.to_string())
            }
        };
        let mut name = format!("{}, {}", track.title, artist);
        if !album_text.is_empty() {
            name.push_str(&format!(", {album_text}"));
        }
        name.push_str(&format!(", {}", spoken_time(track.length)));
        let (art, art_state) = self.art.get(self.lookup.art(hit.track));
        Some(SearchRow {
            title: pieces(&track.title, &hit.title_marks),
            artist: pieces(&artist, &hit.artist_marks),
            artist_link: !control::artists_of_track(track).is_empty(),
            album,
            file,
            time: time(track.length).into(),
            name: name.into(),
            playing: self.playing == Some(hit.track),
            art,
            art_state,
        })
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
