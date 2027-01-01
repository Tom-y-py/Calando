//! Adding tracks to a playlist, by the menus or by dragging them onto the sidebar, and moving
//! playlists into folders (docs/design.md sections 8 and 14). The list that asks which playlist
//! also asks which copy of a duplicate, and which of several artists.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use calando_core::control::{Command, CoreHandle};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::grid::Cards;
use crate::listed;
use crate::{
    Adding, AppWindow, PickRow, Question, Source, ask, say, with_album, with_artist, with_grid,
    with_home, with_list, with_listed, with_playlists, with_queue, with_search,
};

/// Lines of the picker that are no playlist or folder.
pub const NEW_PLAYLIST: i32 = -1;
pub const TOP_LEVEL: i32 = -2;

/// What the open list of playlists or folders is for. Tracks are kept by path: their numbers
/// change when a scan ends meanwhile.
enum Purpose {
    Add(Vec<PathBuf>),
    Move(i64),
    /// A copy of a duplicate, to open its folder or to copy its path.
    Copy(Vec<PathBuf>, fn(&AppWindow, &Path)),
    /// An artist of several, to open the page.
    Artist(Vec<String>),
}

thread_local! {
    static PURPOSE: RefCell<Option<Purpose>> = const { RefCell::new(None) };
    static DRAGGED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

pub fn connect(app: &AppWindow, core: &Rc<CoreHandle>) {
    let adding = app.global::<Adding>();
    let w = app.as_weak();
    adding.on_pick(move |source, index, x, y| {
        let (_, paths) = tracks_from(source, index);
        if !paths.is_empty()
            && let Some(rows) = with_playlists(|p| p.playlist_lines())
        {
            show_picker(
                &w.unwrap(),
                Purpose::Add(paths),
                "Add to playlist",
                rows,
                (x, y),
            );
        }
    });
    let w = app.as_weak();
    adding.on_drag(move |source, index| {
        let (title, paths) = tracks_from(source, index);
        let app = w.unwrap();
        let adding = app.global::<Adding>();
        adding.set_text(title.into());
        adding.set_dragging(!paths.is_empty());
        DRAGGED.set(paths);
    });
    let (c, w) = (core.clone(), app.as_weak());
    adding.on_drop(move || {
        let app = w.unwrap();
        // Read while the drag is still on: the target is worked out from the pointer.
        let target = app.get_drop_target();
        app.global::<Adding>().set_dragging(false);
        let paths = DRAGGED.take();
        if target >= 0 && !paths.is_empty() {
            add(&app, &c, target.into(), paths);
        }
    });
    let w = app.as_weak();
    app.on_move_to_folder(move |id, x, y| {
        if let Some(rows) = with_playlists(|p| p.folder_lines(id.into())) {
            show_picker(
                &w.unwrap(),
                Purpose::Move(id.into()),
                "Move to folder",
                rows,
                (x, y),
            );
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_picked(move |line| {
        let app = w.unwrap();
        match PURPOSE.take() {
            Some(Purpose::Add(paths)) if line == NEW_PLAYLIST => {
                if let Some(name) = with_playlists(|p| p.new_name("New playlist")) {
                    c.send(Command::CreatePlaylist {
                        name,
                        folder: None,
                        tracks: paths,
                    });
                }
            }
            Some(Purpose::Add(paths)) => add(&app, &c, line.into(), paths),
            Some(Purpose::Move(id)) => {
                let folder = (line != TOP_LEVEL).then_some(line.into());
                let moved = with_playlists(|p| p.move_into(id, folder)).flatten();
                send_move(&app, &c, moved);
            }
            Some(Purpose::Copy(files, act)) => {
                if let Some(file) = files.get(line.max(0) as usize) {
                    act(&app, file);
                }
            }
            Some(Purpose::Artist(names)) => {
                if let Some(name) = names.get(line.max(0) as usize) {
                    listed::open_named(&app, name);
                }
            }
            None => {}
        }
    });
    let (c, w) = (core.clone(), app.as_weak());
    app.on_move_node(move |id, line, part| {
        let moved = with_playlists(|p| p.drop_node(id.into(), line as usize, part)).flatten();
        send_move(&w.unwrap(), &c, moved);
    });
}

/// Asks which copy of a duplicate is meant; `lines` are the files' paths as shown.
pub fn pick_copy(
    app: &AppWindow,
    files: Vec<PathBuf>,
    lines: Vec<String>,
    at: (f32, f32),
    act: fn(&AppWindow, &Path),
) {
    let rows = pick_rows(&lines);
    show_picker(app, Purpose::Copy(files, act), "Which copy?", rows, at);
}

/// Asks which of a track's or album's artists to open.
pub fn pick_artist(app: &AppWindow, names: Vec<String>, at: (f32, f32)) {
    let rows = pick_rows(&names);
    show_picker(app, Purpose::Artist(names), "Go to artist", rows, at);
}

fn pick_rows(lines: &[String]) -> Vec<PickRow> {
    let row = |(line, n): (&String, i32)| PickRow {
        id: n,
        name: line.into(),
        spoken: line.into(),
        depth: 0,
        place: n,
    };
    lines.iter().zip(0..).map(row).collect()
}

fn show_picker(
    app: &AppWindow,
    purpose: Purpose,
    heading: &str,
    rows: Vec<PickRow>,
    (x, y): (f32, f32),
) {
    // Two copies often differ only at the end of a long path.
    app.set_pick_width(match purpose {
        Purpose::Copy(..) => 560.0,
        _ => 260.0,
    });
    PURPOSE.set(Some(purpose));
    app.set_pick_count(rows.iter().filter(|r| r.place >= 0).count() as i32);
    app.set_pick_heading(heading.into());
    app.set_pick_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
    app.invoke_show_picker(x, y);
}

fn send_move(app: &AppWindow, core: &CoreHandle, moved: Option<(Command, Option<String>)>) {
    if let Some((command, text)) = moved {
        core.send(command);
        if let Some(text) = text {
            say(app, text);
        }
    }
}

/// The place among the grid's albums of the album a card is of.
pub fn album_at(source: Source, index: i32) -> Option<usize> {
    let card = |cards| with_grid(|g| g.album_at(cards, index.max(0) as usize)).flatten();
    match source {
        Source::LibraryCard => card(Cards::Library),
        Source::SearchCard => card(Cards::Search),
        Source::ArtistCard => with_artist(|a| a.album_at(index)).flatten(),
        Source::HomeCard => with_home(|h| h.album_at(index)).flatten(),
        Source::ShownCard => with_home(|h| h.shown_album(index.max(0) as usize)).flatten(),
        _ => None,
    }
}

/// The track list number of the track a row is of, unless its file is gone, or of the one playing.
pub fn track_at(source: Source, index: i32) -> Option<usize> {
    let row = index.max(0) as usize;
    match source {
        Source::AlbumTrack => with_album(|a| match a.is_missing(row) {
            true => None,
            false => a.track_of(row),
        }),
        Source::ArtistTrack => with_artist(|a| a.top_track(row)),
        Source::HomeTrack => with_grid(|g| with_home(|h| h.track_at(g, row))).flatten(),
        Source::ListTrack => with_list(|l| l.track_of(row)),
        Source::SearchTrack => with_search(|s| s.track_of(row)),
        Source::PlaylistTrack => with_playlists(|p| p.entry(row).and_then(|e| e.track)),
        Source::Playing => with_queue(|q| q.now_playing()),
        _ => None,
    }
    .flatten()
}

/// The tracks a row or card stands for, with the name to drag them by.
fn tracks_from(source: Source, index: i32) -> (String, Vec<PathBuf>) {
    let artist = |found| {
        let name = with_listed(|l| l.name(found, index.max(0) as usize)).flatten();
        name.map(|name| listed::tracks_of(&name))
    };
    let tracks = match source {
        Source::Album => with_album(|a| a.playable()),
        Source::Artist => with_artist(|a| a.all()),
        Source::LibraryArtist => artist(false),
        Source::SearchArtist => artist(true),
        _ => match album_at(source, index) {
            Some(album) => with_grid(|g| g.albums()[album].tracks.clone()),
            None => track_at(source, index).map(|t| vec![t]),
        },
    };
    let tracks = tracks.unwrap_or_default();
    with_grid(|g| {
        let found: Vec<_> = tracks.iter().filter_map(|&t| g.tracks().get(t)).collect();
        let title = found.first().map(|t| t.title.clone()).unwrap_or_default();
        (title, found.iter().map(|t| t.path.clone()).collect())
    })
    .unwrap_or_default()
}

/// Adds tracks to a playlist, asking first when it already holds some of them.
pub fn add(app: &AppWindow, core: &CoreHandle, playlist: i64, paths: Vec<PathBuf>) {
    let Some((name, fresh)) = with_playlists(|p| (p.name(playlist), p.not_in(playlist, &paths)))
    else {
        return;
    };
    let known = paths.len() - fresh.len();
    if known == 0 {
        send_add(app, core, playlist, paths);
        return;
    }
    let (heading, text, safe, action) = if paths.len() == 1 {
        let heading = format!("Already in {name}");
        (heading, "Add anyway?", "Skip", "Add anyway")
    } else {
        let are = if known == 1 { "is" } else { "are" };
        let heading = format!("{known} of {} tracks {are} already in {name}", paths.len());
        (heading, "", "Skip duplicates", "Add all")
    };
    let question = Question::Add {
        playlist,
        fresh,
        all: paths,
    };
    ask(app, question, &heading, text, safe, action);
}

pub fn send_add(app: &AppWindow, core: &CoreHandle, playlist: i64, paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    let name = with_playlists(|p| p.name(playlist)).unwrap_or_default();
    core.send(Command::AddToPlaylist(playlist, paths));
    say(app, format!("Added to {name}"));
}
