use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use calando_core::Track;
use calando_core::control::{
    self, Command, Entry, Event, Kind, Node, SearchIndex, SearchResults, Top,
};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::scan::{cell, table_rows};
use crate::world::*;

/// Made-up tracks for the search scenarios, and the last results.
#[derive(Debug, Default)]
pub(crate) struct SearchTest {
    tracks: Vec<Track>,
    albums: Vec<control::Album>,
    playlists: Vec<Node>,
    results: SearchResults,
}

/// `"A", "B", "C"` as names; "nothing" as none.
fn quoted(list: &str) -> Vec<String> {
    if list == "nothing" {
        return Vec::new();
    }
    list.split("\", \"")
        .map(|s| s.trim().trim_matches('"').to_string())
        .collect()
}

fn made_up_track(file: &str, title: &str, artist: &str) -> Track {
    let path = PathBuf::from("/music").join(file);
    let stem = path
        .file_stem()
        .expect("a file name")
        .to_string_lossy()
        .into_owned();
    Track {
        has_title: !title.is_empty(),
        title: if title.is_empty() {
            stem
        } else {
            title.to_string()
        },
        artists: (!artist.is_empty())
            .then(|| artist.to_string())
            .into_iter()
            .collect(),
        path,
        length: Duration::from_secs(1),
        ..Track::default()
    }
}

impl SearchTest {
    fn track_title(&self, n: usize) -> &str {
        &self.tracks[n].title
    }

    fn playlist_name(&self, id: i64) -> &str {
        let found = self.playlists.iter().find(|n| n.id == id);
        &found.expect("a playlist with that id").name
    }

    fn track_hit(&self, title: &str) -> &control::TrackHit {
        let found: Vec<_> = self
            .results
            .tracks
            .iter()
            .filter(|h| self.track_title(h.track) == title)
            .collect();
        assert_eq!(found.len(), 1, "track results called {title:?}");
        found[0]
    }

    fn album_hit(&self, title: &str) -> &control::AlbumHit {
        let found: Vec<_> = self
            .results
            .albums
            .iter()
            .filter(|h| self.albums[h.album].title == title)
            .collect();
        assert_eq!(found.len(), 1, "album results called {title:?}");
        found[0]
    }
}

fn marked(text: &str, marks: &[std::ops::Range<usize>]) -> Vec<String> {
    marks.iter().map(|r| text[r.clone()].to_string()).collect()
}

#[given("a library of these tracks:")]
fn library_of_tracks(world: &mut Calando, step: &Step) {
    let optional = |text: &str| (!text.is_empty()).then(|| text.to_string());
    world.search.tracks = table_rows(step)
        .iter()
        .map(|row| Track {
            album: optional(cell(row, "album")),
            album_artist: optional(cell(row, "album artist")),
            genres: optional(cell(row, "genre")).into_iter().collect(),
            year: optional(cell(row, "year")).map(|y| y.parse().expect("a year")),
            number: optional(cell(row, "n")).map(|n| n.parse().expect("a number")),
            ..made_up_track(cell(row, "file"), cell(row, "title"), cell(row, "artist"))
        })
        .collect();
}

#[given(
    regex = r#"^a track "([^"]*)" by "([^"]*)" whose artist is stored decomposed, "o" followed by a combining diaeresis$"#
)]
fn decomposed_track(world: &mut Calando, title: String, artist: String) {
    let decomposed = artist.replace('ö', "o\u{308}");
    assert_ne!(decomposed, artist, "the artist has an ö");
    let file = format!("Decomposed/{title}.flac");
    world
        .search
        .tracks
        .push(made_up_track(&file, &title, &decomposed));
}

#[when(expr = "I search for {string}")]
fn search_for(world: &mut Calando, text: String) {
    let test = &mut world.search;
    test.albums = control::albums(&test.tracks);
    let index = SearchIndex::new(&test.tracks, &test.albums);
    test.results = index.search(&text, &test.playlists);
}

#[then(expr = "the track results are {}")]
fn track_results(world: &mut Calando, list: String) {
    let test = &world.search;
    let titles: Vec<&str> = test
        .results
        .tracks
        .iter()
        .map(|h| test.track_title(h.track))
        .collect();
    assert_eq!(titles, quoted(&list));
}

#[given("these playlists:")]
fn these_playlists(world: &mut Calando, step: &Step) {
    world.search.playlists = (1..)
        .zip(table_rows(step))
        .map(|(id, row)| Node {
            id,
            parent: None,
            name: cell(&row, "name").to_string(),
            kind: match cell(&row, "folder") {
                "yes" => Kind::Folder,
                _ => Kind::Playlist(Vec::new()),
            },
        })
        .collect();
}

#[given(expr = "the playlist {string} holds {string}")]
fn playlist_holds(world: &mut Calando, name: String, title: String) {
    let test = &mut world.search;
    let n = (test.tracks.iter().position(|t| t.title == title)).expect("a track with that title");
    let node = (test.playlists.iter_mut().find(|p| p.name == name)).expect("that playlist");
    node.kind = Kind::Playlist(vec![Entry {
        id: 1,
        track: Some(n),
        missing: false,
        path: test.tracks[n].path.clone(),
        title,
        artists: test.tracks[n].artists.clone(),
        length: test.tracks[n].length,
        added_ms: 0,
    }]);
}

#[then(expr = "the playlist results are {}")]
fn playlist_results(world: &mut Calando, list: String) {
    let test = &world.search;
    let names: Vec<&str> = (test.results.playlists.iter())
        .map(|h| test.playlist_name(h.id))
        .collect();
    assert_eq!(names, quoted(&list));
}

#[then(expr = "the playlist result {string} marks {string}")]
fn playlist_marks(world: &mut Calando, name: String, in_name: String) {
    let test = &world.search;
    let hit = (test.results.playlists.iter())
        .find(|h| test.playlist_name(h.id) == name)
        .expect("that playlist in the results");
    assert_eq!(marked(&name, &hit.name_marks), [in_name]);
}

#[then(expr = "the album results are {}")]
fn album_results(world: &mut Calando, list: String) {
    let test = &world.search;
    let titles: Vec<&str> = test
        .results
        .albums
        .iter()
        .map(|h| test.albums[h.album].title.as_str())
        .collect();
    assert_eq!(titles, quoted(&list));
}

#[then(expr = "the artist results are {}")]
fn artist_results(world: &mut Calando, list: String) {
    let results = &world.search.results;
    let names: Vec<&str> = (results.artists.iter())
        .map(|h| h.artist.name.as_str())
        .collect();
    assert_eq!(names, quoted(&list));
}

#[then(regex = r#"^the artist result "([^"]*)" (says|marks) "([^"]*)"$"#)]
fn artist_result(world: &mut Calando, name: String, what: String, want: String) {
    let results = &world.search.results;
    let hit = (results.artists.iter())
        .find(|h| h.artist.name == name)
        .expect("that artist in the results");
    let shown = match what.as_str() {
        "says" => vec![control::artist_size(&hit.artist)],
        _ => marked(&name, &hit.name_marks),
    };
    assert_eq!(shown, [want]);
}

#[given("these tracks too:")]
fn these_tracks_too(world: &mut Calando, step: &Step) {
    let optional = |text: &str| (!text.is_empty()).then(|| text.to_string());
    let made = table_rows(step).into_iter().map(|row| Track {
        artists: (cell(&row, "artist").split(", "))
            .map(str::to_string)
            .collect(),
        album: optional(cell(&row, "album")),
        album_artist: optional(cell(&row, "album artist")),
        ..made_up_track(cell(&row, "file"), cell(&row, "title"), "")
    });
    world.search.tracks.extend(made);
}

#[given(expr = "a track {string} by {string} on an album")]
fn track_by(world: &mut Calando, title: String, artist: String) {
    let track = Track {
        album: Some("Other".to_string()),
        ..made_up_track("Other/1.flac", &title, &artist)
    };
    world.search.tracks.push(track);
}

#[then("there are no results")]
fn no_results(world: &mut Calando) {
    let results = &world.search.results;
    assert!(
        results.tracks.is_empty()
            && results.albums.is_empty()
            && results.artists.is_empty()
            && results.playlists.is_empty(),
        "{results:?}"
    );
}

#[then("there is no top result")]
fn no_top(world: &mut Calando) {
    assert_eq!(world.search.results.top, None);
}

#[then(regex = r#"^the top result is the (artist|album|playlist|track) "([^"]*)"$"#)]
fn top_result(world: &mut Calando, kind: String, title: String) {
    let test = &world.search;
    let shown = match test.results.top {
        Some(Top::Artist(a)) => ("artist", test.results.artists[a].artist.name.as_str()),
        Some(Top::Album(a)) => ("album", test.albums[a].title.as_str()),
        Some(Top::Playlist(id)) => ("playlist", test.playlist_name(id)),
        Some(Top::Track(n)) => ("track", test.track_title(n)),
        None => panic!("there is no top result"),
    };
    assert_eq!(shown, (kind.as_str(), title.as_str()));
}

#[then(
    regex = r#"^the result "([^"]*)" marks "([^"]*)" in its title and "([^"]*)" in its artist$"#
)]
fn marks_title_and_artist(world: &mut Calando, title: String, in_title: String, in_artist: String) {
    let test = &world.search;
    let hit = test.track_hit(&title);
    let track = &test.tracks[hit.track];
    assert_eq!(marked(&track.title, &hit.title_marks), [in_title]);
    let artist = control::artist_text(track);
    assert_eq!(marked(&artist, &hit.artist_marks), [in_artist]);
}

#[then(regex = r#"^the result "([^"]*)" marks "([^"]*)" in its artist(, the accent included)?$"#)]
fn marks_artist(world: &mut Calando, title: String, in_artist: String, accent: String) {
    use unicode_normalization::UnicodeNormalization;
    let test = &world.search;
    let hit = test.track_hit(&title);
    let artist = control::artist_text(&test.tracks[hit.track]);
    let shown = marked(&artist, &hit.artist_marks);
    if accent.is_empty() {
        assert_eq!(shown, [in_artist]);
    } else {
        // The mark covers the separate accent character too, so it reads as one letter.
        let composed: Vec<String> = shown.iter().map(|s| s.nfc().collect()).collect();
        assert_eq!(composed, [in_artist]);
        assert_eq!(
            shown,
            std::slice::from_ref(&artist),
            "the whole stored name, accent included"
        );
    }
}

#[then(
    regex = r#"^the album result "([^"]*)" marks "([^"]*)" in its title and nothing in its artist$"#
)]
fn album_marks(world: &mut Calando, title: String, in_title: String) {
    let test = &world.search;
    let hit = test.album_hit(&title);
    let album = &test.albums[hit.album];
    assert_eq!(marked(&album.title, &hit.title_marks), [in_title]);
    assert!(hit.artist_marks.is_empty(), "{:?}", hit.artist_marks);
}

#[then(
    regex = r#"^the result "([^"]*)" says it was found by its file name "([^"]*)", marking "([^"]*)" and "([^"]*)"$"#
)]
fn found_by_file_name(
    world: &mut Calando,
    title: String,
    name: String,
    first: String,
    second: String,
) {
    let hit = world.search.track_hit(&title);
    let (shown, marks) = hit.file_name.as_ref().expect("found by its file name");
    assert_eq!(*shown, name);
    assert_eq!(marked(shown, marks), [first, second]);
}

#[when(expr = "I send Remember search for {}")]
fn remember(world: &mut Calando, list: String) {
    let core = world.core();
    for text in quoted(&list) {
        core.handle.send(Command::RememberSearch(text));
    }
}

#[when(expr = "I send Forget search for {string}")]
fn forget(world: &mut Calando, text: String) {
    world.core().handle.send(Command::ForgetSearch(text));
}

#[when("I send Clear searches")]
fn clear_searches(world: &mut Calando) {
    world.core().handle.send(Command::ClearSearches);
}

#[then(expr = "a Recent searches event lists {}")]
fn recent_searches(world: &mut Calando, list: String) {
    let expected = Arc::new(quoted(&list));
    let core = world.core();
    let wanted = |e: &Event| matches!(e, Event::RecentSearches(list) if *list == expected);
    if core.seen.iter().any(wanted) {
        return;
    }
    let seen = core.wait_for(Duration::from_secs(5), wanted);
    assert!(seen.is_some(), "events: {:?}", core.seen);
}

#[then(regex = r"^no (?:other )?Recent searches event arrives within (\d+) s$")]
fn no_recent_searches(world: &mut Calando, secs: u64) {
    let core = world.core();
    let seen_before = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::RecentSearches(_)))
        .count();
    let late = core.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::RecentSearches(_))
    });
    assert_eq!(late, None);
    let seen_after = core
        .seen
        .iter()
        .filter(|e| matches!(e, Event::RecentSearches(_)))
        .count();
    assert_eq!(seen_after, seen_before);
}
