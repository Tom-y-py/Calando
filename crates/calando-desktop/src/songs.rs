//! The "Add songs" window of a playlist (docs/design.md section 8): a search of its own whose
//! songs are added to the playlist, one after another.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use calando_core::Track;
use calando_core::control::{self, Command, CoreHandle};
use slint::{ComponentHandle, ModelRc};

use crate::album::{spoken_time, time};
use crate::rows::{AlbumLookup, OnDemand, Rows};
use crate::{
    AppWindow, SongRow, Songs, adding, give_memory_back_soon, say, with_grid, with_playlists,
    with_search,
};

/// The second click of a double click, or Enter held down, must not add a song twice.
const AGAIN: Duration = Duration::from_millis(600);

struct Open {
    playlist: i64,
    text: String,
    rows: Rc<OnDemand<Found>>,
    chosen: Option<(PathBuf, Instant)>,
}

#[derive(Default)]
struct Found {
    tracks: Arc<Vec<Track>>,
    lookup: Rc<AlbumLookup>,
    /// Track list numbers.
    found: Vec<usize>,
    /// What the playlist holds, and which of it came since the window opened.
    held: HashSet<PathBuf>,
    added: HashSet<PathBuf>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

impl Found {
    fn track(&self, row: usize) -> Option<&Track> {
        self.tracks.get(*self.found.get(row)?)
    }

    fn set_held(&mut self, held: HashSet<PathBuf>) {
        let new = held.difference(&self.held).cloned();
        self.added.extend(new);
        self.held = held;
    }

    fn mark(&self, track: &Track) -> &'static str {
        match (
            self.held.contains(&track.path),
            self.added.contains(&track.path),
        ) {
            (false, _) => "",
            (true, true) => "Added",
            (true, false) => "In playlist",
        }
    }
}

impl Rows for Found {
    type Row = SongRow;

    fn count(&self) -> usize {
        self.found.len()
    }

    fn row(&self, row: usize) -> Option<SongRow> {
        let track = self.track(row)?;
        let artist = control::artist_text(track);
        let album = self.lookup.title(self.found[row]);
        let mark = self.mark(track);
        let mut name = format!("{}, {artist}", track.title);
        for part in [album.as_str(), &spoken_time(track.length), mark] {
            if !part.is_empty() {
                name.push_str(", ");
                name.push_str(part);
            }
        }
        Some(SongRow {
            title: track.title.as_str().into(),
            artist: artist.into(),
            album,
            time: time(track.length).into(),
            mark: mark.into(),
            name: name.into(),
        })
    }
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    let w = app.as_weak();
    app.on_playlist_add_songs(move |id| open(&w.unwrap(), id.into()));
    let songs = app.global::<Songs>();
    let w = app.as_weak();
    songs.on_search(move |text| {
        let app = w.unwrap();
        OPEN.with_borrow_mut(|o| {
            if let Some(open) = o {
                open.text = text.to_string();
                open.search();
            }
        });
        app.global::<Songs>().set_selected(0);
        give_memory_back_soon();
    });
    let (c, w) = (core.clone(), app.as_weak());
    songs.on_choose(move |row| choose(&w.unwrap(), &c, row.max(0) as usize));
    app.on_songs_closed(move || {
        OPEN.set(None);
        // The index was built for this window.
        with_grid(|g| with_search(|s| s.hide(g)));
        give_memory_back_soon();
    });
}

fn held(playlist: i64) -> HashSet<PathBuf> {
    with_playlists(|p| p.paths(playlist)).unwrap_or_default()
}

fn open(app: &AppWindow, playlist: i64) {
    let rows = OnDemand::new(Found {
        held: held(playlist),
        ..Found::default()
    });
    let songs = app.global::<Songs>();
    songs.set_playlist(
        with_playlists(|p| p.name(playlist))
            .unwrap_or_default()
            .into(),
    );
    songs.set_rows(ModelRc::from(rows.clone()));
    songs.set_selected(0);
    OPEN.set(Some(Open {
        playlist,
        text: String::new(),
        rows,
        chosen: None,
    }));
    app.invoke_open_songs();
}

impl Open {
    fn search(&self) {
        let found = with_grid(|g| {
            let found = with_search(|s| s.songs(g, &self.text)).unwrap_or_default();
            (g.tracks().clone(), g.lookup(), found)
        });
        if let Some((tracks, lookup, found)) = found {
            self.rows.reset(|rows| {
                (rows.tracks, rows.lookup, rows.found) = (tracks, lookup, found);
            });
        }
    }
}

/// Adds the song of this row, asking first when the playlist holds it already.
fn choose(app: &AppWindow, core: &CoreHandle, row: usize) {
    let chosen = OPEN.with_borrow_mut(|o| {
        let open = o.as_mut()?;
        let (path, title, fresh) = {
            let rows = open.rows.state();
            let track = rows.track(row)?;
            let fresh = !rows.held.contains(&track.path);
            (track.path.clone(), track.title.clone(), fresh)
        };
        let again =
            (open.chosen.as_ref()).is_some_and(|(p, at)| *p == path && at.elapsed() < AGAIN);
        open.chosen = Some((path.clone(), Instant::now()));
        (!again).then_some((open.playlist, path, title, fresh))
    });
    let Some((playlist, path, title, fresh)) = chosen else {
        return;
    };
    if !fresh {
        adding::add(app, core, playlist, vec![path]);
        return;
    }
    let name = with_playlists(|p| p.name(playlist)).unwrap_or_default();
    core.send(Command::AddToPlaylist(playlist, vec![path]));
    // With the title, as screen readers stay silent when the same message comes again.
    say(app, format!("Added {title} to {name}"));
}

/// The playlists changed: what this one holds, or the window closes when it is gone.
pub fn playlists_changed(app: &AppWindow) {
    let Some(playlist) = OPEN.with_borrow(|o| o.as_ref().map(|o| o.playlist)) else {
        return;
    };
    if !with_playlists(|p| p.has(playlist)).unwrap_or(false) {
        app.invoke_close_songs();
        return;
    }
    let held = held(playlist);
    OPEN.with_borrow(|o| {
        if let Some(open) = o {
            open.rows.reset(|rows| rows.set_held(held));
        }
    });
}

/// A new track list: the same search again, with the same song selected if it is still found.
pub fn tracks_changed(app: &AppWindow) {
    let songs = app.global::<Songs>();
    let row = songs.get_selected().max(0) as usize;
    let to = OPEN.with_borrow(|o| {
        let open = o.as_ref()?;
        let path = open.rows.state().track(row).map(|t| t.path.clone());
        open.search();
        let rows = open.rows.state();
        let same = (0..rows.count()).find(|&r| rows.track(r).map(|t| &t.path) == path.as_ref());
        Some(same.unwrap_or(row.min(rows.count().saturating_sub(1))))
    });
    if let Some(to) = to {
        songs.set_selected(to as i32);
        if !app.get_confirm_open() {
            songs.set_refocus(songs.get_refocus() + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_song_is_marked_by_when_it_came() {
        let track = |path: &str| Track {
            path: path.into(),
            ..Track::default()
        };
        let held = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<HashSet<_>>();
        let mut found = Found {
            held: held(&["/a"]),
            ..Found::default()
        };
        found.set_held(held(&["/a", "/b"]));
        let marks = |f: &Found| ["/a", "/b", "/c"].map(|p| f.mark(&track(p)));
        assert_eq!(marks(&found), ["In playlist", "Added", ""]);
        found.set_held(held(&["/b"]));
        assert_eq!(marks(&found), ["", "Added", ""]);
    }
}
