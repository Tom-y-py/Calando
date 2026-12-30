//! The side panel's Now playing tab (docs/design.md sections 7 and 14): the track playing with
//! its big art, and the track after it.

use calando_core::control::{self, Album};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};

use crate::grid::Grid;
use crate::{AppWindow, NowPlayingInfo};

/// The big art's size: the panel's width less its padding (section 14). Section 16's
/// "at most two kept" holds: this one and the album page's.
const BIG_ART: u32 = 288;
const LOADING: i32 = 1;
const SHOWN: i32 = 2;

#[derive(Default)]
pub struct NowPlaying {
    /// The tab is on screen.
    shown: bool,
    /// The playing album, for its art, and the next track's art.
    album: Option<Album>,
    next_art: Option<String>,
    /// The art the big image was decoded from, once it is shown.
    big: Option<String>,
}

impl NowPlaying {
    /// The track playing and the one after it changed, or may have.
    pub fn show(
        &mut self,
        app: &AppWindow,
        grid: &mut Grid,
        now: Option<usize>,
        next: Option<usize>,
    ) {
        let mut info = NowPlayingInfo::default();
        let track = now.and_then(|n| grid.tracks().get(n).cloned().map(|t| (n, t)));
        let album = now.and_then(|n| grid.album_of(n).cloned());
        if let Some((_, track)) = &track {
            let artist = control::artist_text(track);
            let name = album
                .as_ref()
                .map(|a| a.title.clone())
                .or_else(|| track.album.clone())
                .unwrap_or_default();
            let year = album.as_ref().and_then(|a| a.year);
            info.playing = true;
            info.title = track.title.as_str().into();
            info.artist = artist.as_str().into();
            info.artist_link = !control::artists_of_track(track).is_empty();
            info.album = match year {
                Some(year) => format!("{name} - {year}"),
                None => name.clone(),
            }
            .into();
            info.album_name = name.as_str().into();
            let mut group = format!("Now playing: {}", track.title);
            if !artist.is_empty() {
                group += &format!(" by {artist}");
            }
            if !name.is_empty() {
                group += &format!(", from {name}");
            }
            if let Some(year) = year {
                group += &format!(", {year}");
            }
            info.group = group.into();
        }
        self.next_art = None;
        if let Some(number) = next
            && let Some(track) = grid.tracks().get(number).cloned()
        {
            self.next_art = grid
                .album_of(number)
                .and_then(|a| a.art.as_ref().map(|a| a.hash.clone()));
            info.has_next = true;
            info.next_title = track.title.as_str().into();
            info.next_artist = control::artist_text(&track).into();
            (info.next_art, info.next_art_state) = grid.art_for(self.next_art.as_deref());
        }
        let same_art = hash(&album) == hash(&self.album);
        self.album = album;
        if same_art && self.big.is_some() {
            let old = app.get_now_playing();
            (info.art, info.art_state) = (old.art, old.art_state);
        } else {
            self.big = None;
            (info.art, info.art_state) = self.thumbnail(grid);
        }
        app.set_now_playing(info);
        self.want(grid);
        self.load_big(app);
    }

    /// The tab shows or hides: its big art is decoded only while shown, and dropped after.
    pub fn set_shown(&mut self, app: &AppWindow, grid: &mut Grid, shown: bool) {
        self.shown = shown;
        if !shown && self.big.take().is_some() {
            let mut info = app.get_now_playing();
            (info.art, info.art_state) = self.thumbnail(grid);
            app.set_now_playing(info);
        }
        self.want(grid);
        self.load_big(app);
    }

    fn thumbnail(&self, grid: &Grid) -> (Image, i32) {
        match hash(&self.album) {
            Some(hash) => grid.art_for(Some(hash)),
            None => (Image::default(), 0),
        }
    }

    fn want(&self, grid: &mut Grid) {
        let hashes = if self.shown {
            let album = hash(&self.album).map(str::to_string);
            album.into_iter().chain(self.next_art.clone()).collect()
        } else {
            Vec::new()
        };
        grid.set_now_art(hashes);
    }

    fn load_big(&mut self, app: &AppWindow) {
        let art = self.album.as_ref().and_then(|a| a.art.clone());
        let Some(art) = art.filter(|_| self.shown && self.big.is_none()) else {
            return;
        };
        self.big = Some(art.hash.clone());
        let w = app.as_weak();
        std::thread::spawn(move || {
            let big = control::read_big_art(&art, BIG_ART);
            let _ = w.upgrade_in_event_loop(move |app| {
                crate::with_now(|now| {
                    if now.big.as_deref() != Some(art.hash.as_str()) {
                        return;
                    }
                    let mut info = app.get_now_playing();
                    match big {
                        Some((width, height, rgba)) => {
                            let pixels = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                &rgba, width, height,
                            );
                            info.art = Image::from_rgba8(pixels);
                            info.art_state = SHOWN;
                        }
                        // Unreadable art with no thumbnail in memory shows as no art.
                        None if info.art_state == LOADING => info.art_state = 0,
                        None => {}
                    }
                    app.set_now_playing(info);
                });
            });
        });
    }

    /// This art was loaded or dropped from memory.
    pub fn art_changed(&self, app: &AppWindow, grid: &Grid, hash: &str) {
        let mut info = app.get_now_playing();
        let mut changed = false;
        if self.next_art.as_deref() == Some(hash) {
            (info.next_art, info.next_art_state) = grid.art_for(Some(hash));
            changed = true;
        }
        if self::hash(&self.album) == Some(hash) && info.art_state != SHOWN {
            (info.art, info.art_state) = grid.art_for(Some(hash));
            changed = true;
        }
        if changed {
            app.set_now_playing(info);
        }
    }
}

fn hash(album: &Option<Album>) -> Option<&str> {
    album.as_ref()?.art.as_ref().map(|a| a.hash.as_str())
}
