//! The album page (docs/design.md sections 2 and 14): header, track rows with disc headers,
//! and the commands its buttons and rows send.

use std::rc::Rc;
use std::time::Duration;

use calando_core::Track;
use calando_core::control::{self, Album, Command, Start};
use slint::{ComponentHandle, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

use crate::grid::Grid;
use crate::{AppWindow, TrackRow};

/// Big art in the album header (docs/design.md section 11).
const HEADER_ART: u32 = 220;

const NO_ART: i32 = 0;
const LOADING: i32 = 1;
const SHOWN: i32 = 2;

/// An album as the window finds it again in a new track list.
pub type AlbumKey = (String, String);

pub fn key_of(album: &Album) -> AlbumKey {
    control::album_key(album)
}

#[derive(Default)]
pub struct AlbumPage {
    album: Option<Album>,
    /// Each row's place in the album's tracks; none for a disc header.
    row_track: Vec<Option<usize>>,
    missing: Vec<bool>,
    rows: Rc<VecModel<TrackRow>>,
    current: Option<usize>,
    playing_from: String,
    /// The art the header shows, so a big image decoded late for another album is dropped.
    art_hash: Option<String>,
}

impl AlbumPage {
    pub fn new(app: &AppWindow) -> Self {
        let page = AlbumPage::default();
        app.set_album_rows(ModelRc::from(page.rows.clone()));
        page
    }

    pub fn key(&self) -> Option<AlbumKey> {
        self.album.as_ref().map(key_of)
    }

    /// Shows album `a` of the grid's albums.
    pub fn show(&mut self, app: &AppWindow, grid: &Grid, a: usize) {
        let album = grid.albums()[a].clone();
        let tracks = grid.tracks();
        let art_hash = album.art.as_ref().map(|art| art.hash.clone());
        if art_hash != self.art_hash || self.album.as_ref().map(key_of) != Some(key_of(&album)) {
            self.show_art(app, grid, &album);
        }
        self.art_hash = art_hash;
        app.set_album_title(album.title.as_str().into());
        app.set_album_artist(album.artist.as_str().into());
        app.set_album_artist_link(!control::artists_of_album(&album, tracks).is_empty());
        app.set_album_year(album.year.map(|y| y.to_string()).unwrap_or_default().into());
        app.set_album_totals(control::totals(&album, tracks).into());
        let first = album
            .tracks
            .first()
            .map(|&t| control::artist_text(&tracks[t]));
        app.set_album_show_artist(
            album
                .tracks
                .iter()
                .any(|&t| Some(control::artist_text(&tracks[t])) != first),
        );
        self.missing = vec![false; album.tracks.len()];
        self.find_missing(app, &album, tracks);
        self.album = Some(album);
        self.make_rows(tracks);
        self.show_current(app);
    }

    /// Looks for missing files on a thread of its own, as a slow or sleeping disk would hold up
    /// the window; their rows are marked when the answer comes.
    fn find_missing(&self, app: &AppWindow, album: &Album, tracks: &[Track]) {
        let key = key_of(album);
        let paths: Vec<_> = album
            .tracks
            .iter()
            .map(|&t| tracks[t].path.clone())
            .collect();
        let w = app.as_weak();
        std::thread::spawn(move || {
            let missing: Vec<bool> = paths.iter().map(|p| !p.exists()).collect();
            if !missing.contains(&true) {
                return;
            }
            let _ = w.upgrade_in_event_loop(move |_| {
                crate::with_album(|page| page.missing_found(&key, missing));
            });
        });
    }

    fn missing_found(&mut self, key: &AlbumKey, missing: Vec<bool>) {
        if self.key().as_ref() != Some(key) || missing.len() != self.missing.len() {
            return;
        }
        self.missing = missing;
        for (row, place) in self.row_track.iter().enumerate() {
            if let Some(place) = place
                && let Some(mut data) = self.rows.row_data(row)
            {
                data.missing = self.missing[*place];
                self.rows.set_row_data(row, data);
            }
        }
    }

    /// The first track list number of each disc's first track decides where headers go; an
    /// album with one disc has none.
    fn make_rows(&mut self, tracks: &[Track]) {
        let Some(album) = &self.album else {
            return;
        };
        let disc = |t: usize| tracks[t].disc.unwrap_or(1);
        let several = album
            .tracks
            .iter()
            .any(|&t| disc(t) != disc(album.tracks[0]));
        let mut rows = Vec::new();
        self.row_track.clear();
        let mut last_disc = None;
        for (i, &t) in album.tracks.iter().enumerate() {
            let track = &tracks[t];
            if several && last_disc != Some(disc(t)) {
                last_disc = Some(disc(t));
                rows.push(TrackRow {
                    disc: format!("Disc {}", disc(t)).into(),
                    ..Default::default()
                });
                self.row_track.push(None);
            }
            rows.push(TrackRow {
                disc: "".into(),
                number: track
                    .number
                    .map(|n| n.to_string())
                    .unwrap_or_default()
                    .into(),
                title: track.title.as_str().into(),
                artist: control::artist_text(track).into(),
                artist_link: !control::artists_of_track(track).is_empty(),
                time: time(track.length).into(),
                spoken_time: spoken_time(track.length).into(),
                playing: self.current == Some(t),
                missing: self.missing[i],
            });
            self.row_track.push(Some(i));
        }
        self.rows.set_vec(rows);
    }

    fn show_art(&self, app: &AppWindow, grid: &Grid, album: &Album) {
        let Some(art) = album.art.clone() else {
            app.set_album_art_state(NO_ART);
            app.set_album_art(Image::default());
            return;
        };
        // The thumbnail at once if it is in memory, then the big art decoded from the original.
        match grid.thumbnail(&art.hash) {
            Some(image) => {
                app.set_album_art(image);
                app.set_album_art_state(SHOWN);
            }
            None => {
                app.set_album_art_state(LOADING);
                app.set_album_art(Image::default());
            }
        }
        let w = app.as_weak();
        std::thread::spawn(move || {
            let big = control::read_big_art(&art, HEADER_ART);
            let hash = art.hash;
            let _ = w.upgrade_in_event_loop(move |app| {
                crate::with_album(|page| {
                    if page.art_hash.as_deref() != Some(hash.as_str()) {
                        return;
                    }
                    match big {
                        Some((width, height, rgba)) => {
                            let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                &rgba, width, height,
                            );
                            app.set_album_art(Image::from_rgba8(pixels));
                            app.set_album_art_state(SHOWN);
                        }
                        // Unreadable art with no thumbnail in memory shows as no art.
                        None if app.get_album_art_state() == LOADING => {
                            app.set_album_art_state(NO_ART)
                        }
                        None => {}
                    }
                });
            });
        });
    }

    /// A new track list: the album again, found by title and artist. False when it is gone.
    pub fn refresh(&mut self, app: &AppWindow, grid: &Grid) -> bool {
        let Some(key) = self.key() else {
            return false;
        };
        self.current = None;
        match find(grid, &key) {
            Some(a) => {
                self.show(app, grid, a);
                app.invoke_album_rows_changed();
                true
            }
            None => {
                self.album = None;
                self.rows.set_vec(Vec::new());
                false
            }
        }
    }

    /// The track list number playing, if any: marks its row and turns Play into Pause.
    pub fn set_current(&mut self, app: &AppWindow, track: Option<usize>) {
        if track == self.current {
            return;
        }
        let old = self.current;
        self.current = track;
        if let Some(album) = &self.album {
            for (row, place) in self.row_track.iter().enumerate() {
                let Some(place) = place else { continue };
                let t = album.tracks[*place];
                if Some(t) == old || Some(t) == track {
                    let mut data = self.rows.row_data(row).unwrap_or_default();
                    data.playing = Some(t) == track;
                    self.rows.set_row_data(row, data);
                }
            }
        }
        self.show_current(app);
    }

    /// The name of the list the queue plays from. A track of the album that plays from another
    /// list, such as the library, leaves Play to start the album.
    pub fn set_playing_from(&mut self, app: &AppWindow, name: &str) {
        if self.playing_from != name {
            self.playing_from = name.to_string();
            self.show_current(app);
        }
    }

    fn show_current(&self, app: &AppWindow) {
        let has = match (&self.album, self.current) {
            (Some(album), Some(t)) => self.playing_from == album.title && album.tracks.contains(&t),
            _ => false,
        };
        app.set_album_has_current(has);
    }

    /// The tracks that can be played, as track list numbers.
    /// Its tracks without those whose file is gone.
    pub fn playable(&self) -> Vec<usize> {
        let Some(album) = &self.album else {
            return Vec::new();
        };
        album
            .tracks
            .iter()
            .zip(&self.missing)
            .filter(|(_, missing)| !**missing)
            .map(|(&t, _)| t)
            .collect()
    }

    /// Play: Pause while this album plays, Resume when paused on it, else from the first track.
    pub fn play_pause(&self, app: &AppWindow) -> Option<Command> {
        if app.get_album_has_current() {
            return Some(if app.get_playing() {
                Command::Pause
            } else {
                Command::Resume
            });
        }
        self.play_from(None)
    }

    /// Plays the album from the track of `row`, or the whole of it; missing files are left out.
    fn play_from(&self, row: Option<usize>) -> Option<Command> {
        let album = self.album.as_ref()?;
        let tracks = self.playable();
        let start = match row {
            Some(row) => {
                let t = album.tracks[(*self.row_track.get(row)?)?];
                Start::At(tracks.iter().position(|&x| x == t)?)
            }
            None => Start::Whole,
        };
        if tracks.is_empty() {
            return None;
        }
        Some(Command::PlayAlbum {
            name: album.title.clone(),
            tracks,
            start,
        })
    }

    /// Plays the whole album from any track, once shuffle is on.
    pub fn play_all(&self) -> Option<Command> {
        self.play_from(None)
    }

    pub fn play_row(&self, row: usize) -> Option<Command> {
        self.play_from(Some(row))
    }

    pub fn is_missing(&self, row: usize) -> bool {
        matches!(self.row_track.get(row), Some(Some(place)) if self.missing[*place])
    }

    /// The track list number of the track in `row`.
    pub fn track_of(&self, row: usize) -> Option<usize> {
        let album = self.album.as_ref()?;
        Some(album.tracks[(*self.row_track.get(row)?)?])
    }

    pub fn add_all(&self) -> Option<Command> {
        let tracks = self.playable();
        (!tracks.is_empty()).then_some(Command::AddToQueue(tracks))
    }

    pub fn add_row(&self, row: usize) -> Option<Command> {
        if self.is_missing(row) {
            return None;
        }
        Some(Command::AddToQueue(vec![self.track_of(row)?]))
    }

    pub fn album(&self) -> Option<&Album> {
        self.album.as_ref()
    }
}

/// The album with this title and artist among the grid's albums.
pub fn find(grid: &Grid, key: &AlbumKey) -> Option<usize> {
    grid.albums().iter().position(|a| &key_of(a) == key)
}

/// "4:23", "1:02:03"
pub fn time(length: Duration) -> String {
    let s = length.as_secs_f64().round() as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// "4 minutes 23", "45 seconds", "1 hour 2 minutes 3", for screen readers.
pub fn spoken_time(length: Duration) -> String {
    let s = length.as_secs_f64().round() as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    let unit = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(unit(h, "hour"));
    }
    if h > 0 || m > 0 {
        parts.push(unit(m, "minute"));
        if s > 0 {
            parts.push(s.to_string());
        }
    } else {
        parts.push(unit(s, "second"));
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_on_screen_and_spoken() {
        let at = |s: u64| Duration::from_secs(s);
        assert_eq!(time(at(263)), "4:23");
        assert_eq!(time(at(5)), "0:05");
        assert_eq!(time(at(3723)), "1:02:03");
        assert_eq!(spoken_time(at(263)), "4 minutes 23");
        assert_eq!(spoken_time(at(240)), "4 minutes");
        assert_eq!(spoken_time(at(61)), "1 minute 1");
        assert_eq!(spoken_time(at(45)), "45 seconds");
        assert_eq!(spoken_time(at(1)), "1 second");
        assert_eq!(spoken_time(at(3723)), "1 hour 2 minutes 3");
        assert_eq!(spoken_time(at(3600)), "1 hour 0 minutes");
        assert_eq!(spoken_time(Duration::from_millis(29_600)), "30 seconds");
    }
}
