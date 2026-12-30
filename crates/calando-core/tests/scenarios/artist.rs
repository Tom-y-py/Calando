use std::path::{Path, PathBuf};
use std::time::Duration;

use calando_core::Track;
use calando_core::control::{
    self, Album, Artist, ArtistPage, ArtistSort, Command, Event, ListedArtist, Start, artist_photo,
    artist_play_list, artist_size, artist_totals, top_tracks,
};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::AudioFile;
use lofty::id3::v2::Id3v2Tag;
use lofty::mp4::{Atom, AtomData, AtomIdent};
use lofty::ogg::tag::VorbisComments;
use lofty::tag::TagExt;

use crate::history::{counted, span_named, titles};
use crate::scan::{cell, table_rows};
use crate::world::*;

#[derive(Debug, Default)]
pub(crate) struct ArtistTest {
    tracks: Vec<Track>,
    albums: Vec<Album>,
    page: Option<Artist>,
    /// The orders Play gave, by title.
    played: Vec<Vec<String>>,
    top: Vec<String>,
    photo: Option<PathBuf>,
    /// The Artists tab.
    listed: Vec<ListedArtist>,
    leads_to: Vec<String>,
}

impl ArtistTest {
    fn page(&self) -> &Artist {
        self.page.as_ref().expect("the artist has a page")
    }

    fn album_titles(&self, albums: &[usize]) -> Vec<String> {
        (albums.iter())
            .map(|&i| self.albums[i].title.clone())
            .collect()
    }

    fn track_titles(&self, tracks: &[usize]) -> Vec<String> {
        (tracks.iter())
            .map(|&t| self.tracks[t].title.clone())
            .collect()
    }

    fn numbers(&self, list: &str) -> Vec<usize> {
        let number = |title: &String| self.tracks.iter().position(|t| t.title == *title);
        (titles(list).iter())
            .map(|title| number(title).expect("a track with that title"))
            .collect()
    }

    fn open(&mut self, name: &str, sort: ArtistSort) {
        self.albums = control::albums(&self.tracks);
        self.page = control::artist(&self.albums, &self.tracks, name, sort);
    }

    /// The tracks as the core has them now.
    fn take_list(&mut self, tracks: &[Track], name: &str) {
        self.tracks = tracks.to_vec();
        self.open(name, ArtistSort::Newest);
    }
}

fn sort_named(name: &str) -> ArtistSort {
    match name {
        "Newest" => ArtistSort::Newest,
        "Oldest" => ArtistSort::Oldest,
        "A-Z" => ArtistSort::Title,
        other => panic!("no sort {other:?}"),
    }
}

#[given("a library of these releases:")]
fn library_of_releases(world: &mut Calando, step: &Step) {
    let optional = |text: &str| (!text.is_empty()).then(|| text.to_string());
    world.artist.tracks = table_rows(step)
        .iter()
        .map(|row| Track {
            path: PathBuf::from("/music").join(cell(row, "file")),
            title: cell(row, "title").to_string(),
            has_title: true,
            artists: (cell(row, "artist").split(", "))
                .filter(|a| !a.is_empty())
                .map(str::to_string)
                .collect(),
            album: optional(cell(row, "album")),
            album_artist: optional(cell(row, "album artist")),
            release_type: optional(cell(row, "type")),
            year: optional(cell(row, "year")).map(|y| y.parse().expect("a year")),
            number: optional(cell(row, "n")).map(|n| n.parse().expect("a number")),
            length: Duration::from_secs(1),
            ..Track::default()
        })
        .collect();
}

#[given(expr = "the release type of every track of {string} is {string}")]
fn set_release_type(world: &mut Calando, album: String, kind: String) {
    let of_album = |t: &&mut Track| t.album.as_ref() == Some(&album);
    for track in world.artist.tracks.iter_mut().filter(of_album) {
        track.release_type = Some(kind.clone());
    }
}

#[when(regex = r#"^the window asks for the page of "([^"]*)"(?:, sorted (Oldest|A-Z))?$"#)]
fn ask_for_page(world: &mut Calando, name: String, sort: String) {
    let sort = if sort.is_empty() { "Newest" } else { &sort };
    world.artist.open(&name, sort_named(sort));
}

#[then(regex = r"^(?:its|the) (Albums|Singles and EPs|Appears on|tracks on it) (?:is|are) (.+)$")]
fn section_is(world: &mut Calando, section: String, want: String) {
    let test = &world.artist;
    let page = test.page();
    let shown = match section.as_str() {
        "Albums" => test.album_titles(&page.albums),
        "Singles and EPs" => test.album_titles(&page.singles),
        "Appears on" => test.album_titles(&page.appears_on),
        _ => test.track_titles(&page.tracks),
    };
    assert!(want == "empty" || want.starts_with('"'), "{want}");
    assert_eq!(shown, titles(&want));
}

#[then(regex = r#"^"([^"]*)" is under (Albums|Singles and EPs)$"#)]
fn album_is_under(world: &mut Calando, album: String, section: String) {
    let test = &world.artist;
    let (albums, singles) = (
        test.album_titles(&test.page().albums).contains(&album),
        test.album_titles(&test.page().singles).contains(&album),
    );
    assert_eq!(
        (albums, singles),
        (section == "Albums", section != "Albums")
    );
}

#[then(expr = "its header says {string}")]
fn header_says(world: &mut Calando, want: String) {
    assert_eq!(artist_totals(world.artist.page()), want);
}

#[then(expr = "it is the page of {string}")]
fn page_of(world: &mut Calando, want: String) {
    assert_eq!(world.artist.page().name, want);
}

#[when("the window asks for the Artists tab")]
fn ask_for_tab(world: &mut Calando) {
    let core = world.core.as_ref().map(|core| core.tracks.clone());
    let test = &mut world.artist;
    if let Some(tracks) = core {
        test.tracks = tracks.to_vec();
    }
    test.listed = control::artists(&control::albums(&test.tracks), &test.tracks);
    test.listed.retain(|a| a.albums + a.singles > 0);
}

#[then("it lists:")]
fn tab_lists(world: &mut Calando, step: &Step) {
    let listed = (world.artist.listed.iter()).map(|a| (a.name.clone(), artist_size(a)));
    let want = table_rows(step);
    let want = (want.iter()).map(|row| {
        let text = |column| cell(row, column).to_string();
        (text("artist"), text("under the name"))
    });
    assert_eq!(listed.collect::<Vec<_>>(), want.collect::<Vec<_>>());
}

#[then(r#"its artists are the spec's artist_order without "Various artists" and "Unknown artist""#)]
fn tab_is_the_specs(world: &mut Calando) {
    let spec = crate::grouping::spec();
    let order = spec["library"]["artist_order"].as_array();
    let want: Vec<&str> = (order.expect("artist_order").iter())
        .map(|name| name.as_str().expect("a name"))
        .filter(|name| !["Various artists", "Unknown artist"].contains(name))
        .collect();
    let listed: Vec<&str> = (world.artist.listed.iter())
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(listed, want);
}

#[when(regex = r#"^the window asks which artists the (track|album) "([^"]*)" leads to$"#)]
fn ask_where_it_leads(world: &mut Calando, kind: String, title: String) {
    let test = &mut world.artist;
    let albums = control::albums(&test.tracks);
    test.leads_to = match kind.as_str() {
        "track" => {
            let track = test.tracks.iter().find(|t| t.title == title);
            control::artists_of_track(track.expect("that track"))
        }
        _ => {
            let album = albums.iter().find(|a| a.title == title);
            control::artists_of_album(album.expect("that album"), &test.tracks)
        }
    };
}

#[then(regex = r"^it leads to (.+)$")]
fn leads_to(world: &mut Calando, want: String) {
    let test = &world.artist;
    let want = match want.as_str() {
        "nobody" => Vec::new(),
        names => titles(names),
    };
    assert_eq!(test.leads_to, want);
    let albums = control::albums(&test.tracks);
    for name in &want {
        let page = control::artist(&albums, &test.tracks, name, ArtistSort::Newest);
        assert!(page.is_some(), "{name} has a page");
    }
}

#[then("there is no such page")]
fn no_page(world: &mut Calando) {
    assert_eq!(world.artist.page, None);
}

#[when(
    regex = r#"^the window asks (?:(\d+) times )?how "([^"]*)" plays( in album order)?(?: from "([^"]*)")?(?:, sorted (Oldest))?(?:, with no top tracks|, with the top tracks (.+))?$"#
)]
fn ask_how_it_plays(
    world: &mut Calando,
    times: String,
    name: String,
    in_order: String,
    from: String,
    sort: String,
    top: String,
) {
    let sort = if sort.is_empty() { "Newest" } else { &sort };
    let test = &mut world.artist;
    test.open(&name, sort_named(sort));
    let top = test.numbers(&top);
    let from = match from.is_empty() {
        true => None,
        false => Some(test.numbers(&format!("\"{from}\""))[0]),
    };
    let times = times.parse().unwrap_or(1);
    test.played = (0..times)
        .map(|_| {
            let (list, start) = artist_play_list(test.page(), &top, !in_order.is_empty(), from);
            assert_eq!(from.unwrap_or(list[start]), list[start]);
            test.track_titles(&list)[start..].to_vec()
        })
        .collect();
}

#[then(regex = r"^it plays (.+)$")]
fn it_plays(world: &mut Calando, want: String) {
    assert_eq!(world.artist.played, [titles(&want)]);
}

#[then(regex = r"^each time it starts with (.+)$")]
fn starts_with(world: &mut Calando, want: String) {
    let want = titles(&want);
    for played in &world.artist.played {
        assert_eq!(played[..want.len()], want);
    }
}

#[then(regex = r"^each time every one of (.+) comes once$")]
fn all_once(world: &mut Calando, want: String) {
    for played in &world.artist.played {
        let mut played = played.clone();
        played.sort();
        assert_eq!(played, titles(&want));
    }
}

#[then("not every time in the same order")]
fn orders_differ(world: &mut Calando) {
    let played = &world.artist.played;
    assert!(played.len() > 1 && played.iter().any(|p| *p != played[0]));
}

#[then(regex = r#"^it starts at "([^"]*)", then "([^"]*)", and the rest is (.+) in any order$"#)]
fn starts_at_then(world: &mut Calando, first: String, second: String, rest: String) {
    let played = &world.artist.played[0];
    assert_eq!(played[..2], [first, second]);
    let mut others = played[2..].to_vec();
    others.sort();
    assert_eq!(others, titles(&rest));
}

#[when(
    regex = r#"^the window asks for the top tracks of "([^"]*)" for (this month|this year|all time)$"#
)]
fn ask_for_top_tracks(world: &mut Calando, name: String, span: String) {
    let counts = counted(world, span_named(&span));
    let tracks = world.core().tracks.clone();
    let test = &mut world.artist;
    test.take_list(&tracks, &name);
    test.top = test.track_titles(&top_tracks(test.page(), &counts));
}

#[then(regex = r#"^they are ("[^"]*"(?:, "[^"]*")*)$"#)]
fn top_tracks_are(world: &mut Calando, want: String) {
    assert_eq!(world.artist.top, titles(&want));
}

#[then("there are none")]
fn no_top_tracks(world: &mut Calando) {
    assert_eq!(world.artist.top, Vec::<String>::new());
}

#[given(expr = "an image {string} is added to the music folder")]
fn add_image(world: &mut Calando, name: String) {
    let to = world.in_music_folder(&name);
    std::fs::copy(world.messy_source("Art/Cover Wins/cover.jpg"), to).expect("copy the image");
}

#[when(expr = "the window asks for the photo of {string}")]
fn ask_for_photo(world: &mut Calando, name: String) {
    let folder = world.music_folder.clone().expect("music folder set");
    let tracks = world.core().tracks.clone();
    let test = &mut world.artist;
    test.take_list(&tracks, &name);
    test.photo = artist_photo(test.page(), &test.albums, &test.tracks, &[folder]);
}

#[then(regex = r#"^it is "([^"]*)"$"#)]
fn photo_is(world: &mut Calando, want: String) {
    assert_eq!(world.artist.photo, Some(world.in_music_folder(&want)));
}

#[then("there is none")]
fn no_photo(world: &mut Calando) {
    assert_eq!(world.artist.photo, None);
}

/// Written under the names Picard uses, not through lofty's names for them: those are what the
/// scanner reads by.
fn write_release_types(path: &Path, kinds: &[&str]) {
    const ID3: &str = "MusicBrainz Album Type";
    let options = ParseOptions::new();
    let mut open = std::fs::File::open(path).expect("open the file");
    let vorbis = |comments: &VorbisComments| {
        let mut comments = comments.clone();
        for kind in kinds {
            comments.push("RELEASETYPE".to_string(), kind.to_string());
        }
        comments
            .save_to_path(path, WriteOptions::default())
            .expect("save tags");
    };
    let id3 = |tag: &Id3v2Tag| {
        let mut tag = tag.clone();
        tag.insert_user_text(ID3.to_string(), kinds.join("\0"));
        tag.save_to_path(path, WriteOptions::default())
            .expect("save tags");
    };
    let extension = path.extension().and_then(|e| e.to_str()).expect("a name");
    match extension.to_lowercase().as_str() {
        "flac" => {
            let file = lofty::flac::FlacFile::read_from(&mut open, options).expect("read");
            vorbis(file.vorbis_comments().expect("tags"));
        }
        "ogg" => {
            let file = lofty::ogg::VorbisFile::read_from(&mut open, options).expect("read");
            vorbis(file.vorbis_comments());
        }
        "opus" => {
            let file = lofty::ogg::OpusFile::read_from(&mut open, options).expect("read");
            vorbis(file.vorbis_comments());
        }
        "mp3" => {
            let file = lofty::mpeg::MpegFile::read_from(&mut open, options).expect("read");
            id3(file.id3v2().expect("tags"));
        }
        "wav" => {
            let file = lofty::iff::wav::WavFile::read_from(&mut open, options).expect("read");
            id3(file.id3v2().expect("tags"));
        }
        "m4a" => {
            let file = lofty::mp4::Mp4File::read_from(&mut open, options).expect("read");
            let mut tag = file.ilst().expect("tags").clone();
            let name = AtomIdent::Freeform {
                mean: "com.apple.iTunes".into(),
                name: ID3.into(),
            };
            let values = kinds.iter().map(|k| AtomData::UTF8(k.to_string()));
            tag.insert(Atom::from_collection(name, values.collect()).expect("a value"));
            tag.save_to_path(path, WriteOptions::default())
                .expect("save tags");
        }
        other => panic!("no release type for .{other}"),
    }
}

#[given(expr = "the release type tag of {string} is {string}")]
fn tag_release_type(world: &mut Calando, file: String, kind: String) {
    write_release_types(&world.in_music_folder(&file), &[&kind]);
}

#[given(expr = "the release type tags of {string} are {string} and {string}")]
fn tag_release_types(world: &mut Calando, file: String, one: String, two: String) {
    write_release_types(&world.in_music_folder(&file), &[&one, &two]);
}

/// After a restart the stored list may still be on its way.
fn release_type(world: &mut Calando, title: &str) -> Option<String> {
    let core = world.core();
    if core.tracks.is_empty() {
        core.wait_for(Duration::from_secs(10), |e| {
            matches!(e, Event::TrackListChanged(_))
        });
    }
    core.tracks[core.number(title)].release_type.clone()
}

#[then(expr = "{string} in the list has the release type {string}")]
fn has_release_type(world: &mut Calando, title: String, want: String) {
    assert_eq!(release_type(world, &title), Some(want));
}

#[then(expr = "{string} in the list has no release type")]
fn has_no_release_type(world: &mut Calando, title: String) {
    assert_eq!(release_type(world, &title), None);
}

#[when("the core is restarted on its database as schema version 13 left it")]
fn restart_from_version_13(world: &mut Calando) {
    let path = world.database().path;
    world.restart_core_with(|_| {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        db.execute_batch(
            "DROP TABLE home_page; ALTER TABLE queue_state DROP COLUMN from_origin;
             ALTER TABLE queue_state DROP COLUMN from_playlist;
             ALTER TABLE queue_state DROP COLUMN picked;
             ALTER TABLE plays DROP COLUMN origin; ALTER TABLE plays DROP COLUMN playlist;
             DROP TABLE artist_page; ALTER TABLE queue_state DROP COLUMN from_artist;
             ALTER TABLE tracks DROP COLUMN release_type;
             ALTER TABLE tracks DROP COLUMN read_again; PRAGMA user_version = 13;",
        )
        .expect("take schema steps 14 and 15 back");
    });
}

#[when(expr = "the file of {string} is moved into a new folder {string}")]
fn move_file(world: &mut Calando, title: String, folder: String) {
    release_type(world, &title);
    let core = world.core();
    let from = core.tracks[core.number(&title)].path.clone();
    let folder = world.in_music_folder(&folder);
    std::fs::create_dir(&folder).expect("create the folder");
    std::fs::rename(&from, folder.join(from.file_name().expect("a name"))).expect("move the file");
}

fn choices(text: &str) -> ArtistPage {
    let parts: Vec<&str> = text.split(", ").collect();
    ArtistPage {
        in_order: match parts[0] {
            "in order" => true,
            "not in order" => false,
            other => panic!("no order {other:?}"),
        },
        span: span_named(parts[1]),
        sort: sort_named(parts[2]),
    }
}

#[when(regex = r"^I choose for the artist pages: (.+)$")]
fn choose(world: &mut Calando, want: String) {
    world
        .core()
        .handle
        .send(Command::SetArtistPage(choices(&want)));
}

#[then(regex = r"^the artist page choices are: (.+)$")]
fn choices_are(world: &mut Calando, want: String) {
    // A library where nothing was chosen yet says nothing: the defaults hold.
    let event = world.core().wait_for(Duration::from_secs(3), |e| {
        matches!(e, Event::ArtistPageChanged(_))
    });
    let shown = match event {
        Some(Event::ArtistPageChanged(shown)) => shown,
        _ => ArtistPage::default(),
    };
    assert_eq!(shown, choices(&want));
}

#[when(regex = r#"^I play the tracks of (an artist|an album) called "([^"]*)"$"#)]
fn play_tracks_of(world: &mut Calando, kind: String, name: String) {
    let (tracks, start) = (vec![0, 1], Start::Whole);
    world.core().handle.send(match kind == "an artist" {
        true => Command::PlayArtist {
            name,
            tracks,
            start,
        },
        false => Command::PlayAlbum {
            name,
            tracks,
            start,
        },
    });
}

#[then(regex = r#"^the queue plays from (an artist|an album) called "([^"]*)"$"#)]
fn queue_plays_from(world: &mut Calando, kind: String, name: String) {
    let artist = kind == "an artist";
    let event = world.core().wait_for(
        Duration::from_secs(10),
        |e| matches!(e, Event::QueueChanged(q) if q.next_from_name == name),
    );
    let Some(Event::QueueChanged(queue)) = event else {
        panic!("no queue from {name}");
    };
    assert_eq!(queue.next_from_artist, artist);
}
