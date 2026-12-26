use std::time::{Duration, SystemTime};

use calando_core::Track;
use calando_core::control::{self, Album, Command, Details, Event, Sort};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, TagExt};

use crate::grouping::spec;
use crate::scan::{cell, table_rows};
use crate::world::*;

#[derive(Debug, Default)]
pub(crate) struct Browse {
    /// The albums as the window last asked for them.
    sorted: Vec<Album>,
    album: Option<Album>,
    details: Option<Details>,
    album_format: Option<String>,
    noted_first_seen: Option<i64>,
}

impl Calando {
    fn tracks(&mut self) -> std::sync::Arc<Vec<Track>> {
        self.core().tracks.clone()
    }

    fn first_seen(&mut self, album: &str) -> i64 {
        let tracks = self.tracks();
        let album = self.album_named(album, None);
        album
            .tracks
            .iter()
            .map(|&n| tracks[n].first_seen_ms.expect("first seen is stored"))
            .min()
            .expect("the album has tracks")
    }

    fn sorted_titles(&self) -> Vec<(String, String)> {
        let sorted = &self.browse.sorted;
        sorted
            .iter()
            .map(|a| (a.title.clone(), a.artist.clone()))
            .collect()
    }

    fn thumbnails_named(&mut self) -> Vec<String> {
        let core = self.core();
        let made = core.seen.iter().rev().find_map(|e| match e {
            Event::ThumbnailsReady(made) => Some(made.clone()),
            _ => None,
        });
        made.expect("a Thumbnails ready event came")
    }

    fn albums_with_hashes(&mut self, hashes: &[String]) -> Vec<String> {
        let tracks = self.tracks();
        let mut titles: Vec<String> = control::albums(&tracks)
            .into_iter()
            .filter(|a| a.art.as_ref().is_some_and(|art| hashes.contains(&art.hash)))
            .map(|a| a.title)
            .collect();
        titles.sort();
        titles
    }
}

fn set_file_date(path: &std::path::Path, date: &str) {
    let (y, rest) = date.split_once('-').expect("YYYY-MM-DD");
    let (m, d) = rest.split_once('-').expect("YYYY-MM-DD");
    let (y, m, d): (i64, i64, i64) = (y.parse().unwrap(), m.parse().unwrap(), d.parse().unwrap());
    // Days from 1970-01-01 to the date (Howard Hinnant's civil-from-days, inverted).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs((days * 86_400) as u64);
    let file = std::fs::File::options()
        .write(true)
        .open(path)
        .expect("open file");
    file.set_modified(time).expect("set the file date");
}

fn retag(path: &std::path::Path, change: impl FnOnce(&mut lofty::tag::Tag)) {
    let mut file = Probe::open(path).expect("open").read().expect("read tags");
    let tag = file.primary_tag_mut().expect("the file has a tag");
    change(tag);
    tag.save_to_path(path, WriteOptions::default())
        .expect("save tags");
}

fn sort_named(name: &str) -> Sort {
    match name {
        "Artist" => Sort::Artist,
        "Album" => Sort::Album,
        "Year" => Sort::Year,
        "Recently added" => Sort::RecentlyAdded,
        other => panic!("no sort order {other:?}"),
    }
}

fn quoted(list: &str) -> Vec<String> {
    list.split(", ")
        .map(|s| s.trim_matches('"').to_string())
        .collect()
}

#[given(expr = "the files of {string} are dated {word}")]
fn files_dated(world: &mut Calando, folder: String, date: String) {
    for file in walk(&world.in_music_folder(&folder)) {
        if file.is_file() {
            set_file_date(&file, &date);
        }
    }
}

#[given("a millisecond has passed")]
fn a_millisecond(_: &mut Calando) {
    std::thread::sleep(Duration::from_millis(5));
}

#[given(regex = r#"^"([^"]*)" is copied to "([^"]*)" with the album "([^"]*)", dated (\S+)$"#)]
fn copy_as_new_album(world: &mut Calando, from: String, to: String, album: String, date: String) {
    let to = world.in_music_folder(&to);
    std::fs::create_dir_all(to.parent().expect("a folder")).expect("make folder");
    std::fs::copy(world.in_music_folder(&from), &to).expect("copy file");
    retag(&to, |tag| {
        tag.set_album(album.clone());
        tag.insert_text(ItemKey::AlbumArtist, album.clone());
        tag.set_title(album);
    });
    set_file_date(&to, &date);
}

#[given(expr = "I note when {string} was first seen")]
fn note_first_seen(world: &mut Calando, album: String) {
    world.browse.noted_first_seen = Some(world.first_seen(&album));
}

#[when(expr = "the album tag of {string} is changed to {string}")]
fn change_album_tag(world: &mut Calando, file: String, album: String) {
    retag(&world.in_music_folder(&file), |tag| tag.set_album(album));
}

#[when(expr = "the folder {string} is renamed {string}")]
fn rename_folder(world: &mut Calando, from: String, to: String) {
    std::fs::rename(world.in_music_folder(&from), world.in_music_folder(&to)).expect("rename");
}

#[then(expr = "{string} was first seen at the time noted")]
fn first_seen_kept(world: &mut Calando, album: String) {
    let noted = world.browse.noted_first_seen.expect("a time was noted");
    assert_eq!(world.first_seen(&album), noted);
}

#[when(expr = "the window asks for the albums sorted by {}")]
fn ask_sorted(world: &mut Calando, sort: String) {
    let tracks = world.tracks();
    let albums = control::albums(&tracks);
    let order = control::sorted(&albums, &tracks, sort_named(&sort));
    world.browse.sorted = order.into_iter().map(|i| albums[i].clone()).collect();
}

#[then("the albums' artists come in the order of the spec's artist_order")]
fn artists_in_spec_order(world: &mut Calando) {
    let spec = spec();
    let expected: Vec<String> = spec["library"]["artist_order"]
        .as_array()
        .expect("artist_order")
        .iter()
        .map(|v| v.as_str().expect("name").to_string())
        .collect();
    let mut artists: Vec<String> = Vec::new();
    for album in &world.browse.sorted {
        if artists.last() != Some(&album.artist) {
            artists.push(album.artist.clone());
        }
    }
    // Spelling variants of one artist (rule 5) show once in the spec.
    let fold = |s: &String| s.trim().to_lowercase();
    artists.dedup_by(|a, b| fold(a) == fold(b));
    let only_album_artists: Vec<String> = expected
        .iter()
        .filter(|name| artists.iter().any(|a| fold(a) == fold(name)))
        .cloned()
        .collect();
    assert_eq!(
        artists.iter().map(fold).collect::<Vec<_>>(),
        only_album_artists.iter().map(fold).collect::<Vec<_>>()
    );
}

#[then("the albums of one artist come in album title order")]
fn titles_within_artist(world: &mut Calando) {
    let key = |t: &str| t.to_lowercase();
    for pair in world.browse.sorted.windows(2) {
        if pair[0].artist == pair[1].artist {
            assert!(
                key(&pair[0].title) <= key(&pair[1].title),
                "{:?} before {:?}",
                pair[0].title,
                pair[1].title
            );
        }
    }
}

#[then(expr = "every compilation comes after every named artist and before {string}")]
fn compilations_last(world: &mut Calando, unknown: String) {
    let sorted = &world.browse.sorted;
    let first_compilation = sorted
        .iter()
        .position(|a| a.compilation)
        .expect("a compilation");
    let named = |a: &Album| !a.compilation && a.artist != unknown;
    assert!(
        sorted[first_compilation..].iter().all(|a| !named(a)),
        "{:?}",
        world.sorted_titles()
    );
    let first_unknown = sorted
        .iter()
        .position(|a| a.artist == unknown)
        .expect("an unknown artist");
    assert!(sorted[..first_unknown].iter().all(|a| a.artist != unknown));
    assert!(
        sorted[first_unknown..].iter().all(|a| a.artist == unknown),
        "{:?}",
        world.sorted_titles()
    );
    assert!(first_compilation < first_unknown);
}

#[then(
    expr = "{string} by {string} comes after the albums of {string} and before those of {string}"
)]
fn comes_between(
    world: &mut Calando,
    title: String,
    artist: String,
    after: String,
    before: String,
) {
    let sorted = &world.browse.sorted;
    let at = sorted
        .iter()
        .position(|a| a.title == title && a.artist == artist)
        .expect("the album is listed");
    let last_after = sorted
        .iter()
        .rposition(|a| a.artist == after)
        .expect("albums of the first artist");
    let first_before = sorted
        .iter()
        .position(|a| a.artist == before)
        .expect("albums of the second artist");
    assert!(
        last_after < at && at < first_before,
        "{:?}",
        world.sorted_titles()
    );
}

#[then("every album comes once")]
fn every_album_once(world: &mut Calando) {
    let tracks = world.tracks();
    let mut all: Vec<(String, String)> = control::albums(&tracks)
        .into_iter()
        .map(|a| (a.title, a.artist))
        .collect();
    let mut sorted = world.sorted_titles();
    all.sort();
    sorted.sort();
    assert_eq!(sorted, all);
}

#[then("these albums come in this order:")]
fn albums_in_order(world: &mut Calando, step: &Step) {
    let sorted = world.sorted_titles();
    let places: Vec<usize> = table_rows(step)
        .iter()
        .map(|row| {
            let wanted = (
                cell(row, "title").to_string(),
                cell(row, "artist").to_string(),
            );
            sorted
                .iter()
                .position(|a| *a == wanted)
                .unwrap_or_else(|| panic!("{wanted:?} is listed"))
        })
        .collect();
    assert!(
        places.windows(2).all(|p| p[0] < p[1]),
        "places {places:?} in {sorted:?}"
    );
}

#[then("the first albums are:")]
fn first_albums(world: &mut Calando, step: &Step) {
    let rows = table_rows(step);
    for (row, album) in rows.iter().zip(&world.browse.sorted) {
        assert_eq!(album.title, cell(row, "title"));
        assert_eq!(
            album.year.map(|y| y.to_string()).as_deref(),
            Some(cell(row, "year"))
        );
    }
}

#[then("every album after them has no year, and they come in artist order")]
fn rest_without_year(world: &mut Calando) {
    let with_year = world
        .browse
        .sorted
        .iter()
        .take_while(|a| a.year.is_some())
        .count();
    let rest: Vec<(String, String)> = world.browse.sorted[with_year..]
        .iter()
        .map(|a| (a.title.clone(), a.artist.clone()))
        .collect();
    assert!(
        world.browse.sorted[with_year..]
            .iter()
            .all(|a| a.year.is_none())
    );
    let tracks = world.tracks();
    let albums = control::albums(&tracks);
    let by_artist: Vec<(String, String)> = control::sorted(&albums, &tracks, Sort::Artist)
        .into_iter()
        .map(|i| (albums[i].title.clone(), albums[i].artist.clone()))
        .filter(|a| rest.contains(a))
        .collect();
    assert_eq!(rest, by_artist);
}

#[then(expr = "{string} comes before {string}")]
fn comes_before(world: &mut Calando, first: String, second: String) {
    let titles = world.sorted_titles();
    let at = |t: &str| {
        titles
            .iter()
            .position(|(title, _)| title == t)
            .expect("listed")
    };
    assert!(at(&first) < at(&second), "{titles:?}");
}

#[then(expr = "the first album is {string}")]
fn first_album(world: &mut Calando, title: String) {
    assert_eq!(
        world.browse.sorted.first().map(|a| a.title.clone()),
        Some(title)
    );
}

#[when(expr = "the window asks for the album {string} by {string}")]
fn ask_album(world: &mut Calando, title: String, artist: String) {
    world.browse.album = Some(world.album_named(&title, Some(&artist)));
}

#[then(expr = "its tracks are {}")]
fn its_tracks(world: &mut Calando, list: String) {
    let tracks = world.tracks();
    let album = world.browse.album.as_ref().expect("an album was asked for");
    let titles: Vec<String> = album
        .tracks
        .iter()
        .map(|&n| tracks[n].title.clone())
        .collect();
    assert_eq!(titles, quoted(&list));
}

#[then(expr = "its totals read {string}")]
fn its_totals(world: &mut Calando, expected: String) {
    let tracks = world.tracks();
    let album = world.browse.album.as_ref().expect("an album was asked for");
    assert_eq!(control::totals(album, &tracks), expected);
}

#[when(expr = "the window asks for the details of {string}")]
fn ask_details(world: &mut Calando, file: String) {
    let details = control::details(&world.in_music_folder(&file)).expect("details");
    world.browse.album_format = Some(details.format.clone());
    world.browse.details = Some(details);
}

#[when(expr = "the window asks for the album details of {string} by {string}")]
fn ask_album_details(world: &mut Calando, title: String, artist: String) {
    let tracks = world.tracks();
    let album = world.album_named(&title, Some(&artist));
    let details: Vec<Details> = album
        .tracks
        .iter()
        .map(|&n| control::details(&tracks[n].path).expect("details"))
        .collect();
    world.browse.album_format = Some(control::album_format(&details));
}

impl Calando {
    fn details(&self) -> &Details {
        self.browse
            .details
            .as_ref()
            .expect("details were asked for")
    }
}

#[then(expr = "the format reads {string}")]
fn format_reads(world: &mut Calando, expected: String) {
    assert_eq!(
        world.browse.album_format.as_deref(),
        Some(expected.as_str())
    );
}

#[then(expr = "the sample rate is {int} Hz")]
fn sample_rate(world: &mut Calando, rate: u32) {
    assert_eq!(world.details().sample_rate, Some(rate));
}

#[then(expr = "the bit depth is {string}")]
fn bit_depth(world: &mut Calando, expected: String) {
    let shown = world
        .details()
        .bit_depth
        .map_or("none".to_string(), |d| format!("{d}-bit"));
    assert_eq!(shown, expected);
}

#[then(expr = "the bitrate is {string}")]
fn bitrate(world: &mut Calando, expected: String) {
    let kbps = world.details().bitrate_kbps;
    match expected.as_str() {
        "any" => assert!(kbps.is_some_and(|k| k > 0), "{kbps:?}"),
        _ => assert_eq!(
            kbps.map(|k| format!("{k} kbps")).as_deref(),
            Some(expected.as_str())
        ),
    }
}

#[given(expr = "{string} gets the track gain {string} and the track peak {string}")]
fn set_replaygain(world: &mut Calando, file: String, gain: String, peak: String) {
    retag(&world.in_music_folder(&file), |tag| {
        tag.insert_text(ItemKey::ReplayGainTrackGain, gain);
        tag.insert_text(ItemKey::ReplayGainTrackPeak, peak);
    });
}

#[then(expr = "the track gain reads {string} and the track peak {string}")]
fn track_gain_reads(world: &mut Calando, gain: String, peak: String) {
    let details = world.details();
    assert_eq!(details.track_gain.as_deref(), Some(gain.as_str()));
    assert_eq!(details.track_peak.as_deref(), Some(peak.as_str()));
}

#[then(expr = "the album gain and peak read {string}")]
fn album_gain_reads(world: &mut Calando, expected: String) {
    assert_eq!(expected, "none");
    let details = world.details();
    assert_eq!((&details.album_gain, &details.album_peak), (&None, &None));
}

#[when(expr = "I play track {int} of the album {string} by {string}")]
fn play_album_track(world: &mut Calando, number: usize, title: String, artist: String) {
    let album = world.album_named(&title, Some(&artist));
    world.core().handle.send(Command::PlayList {
        name: album.title,
        tracks: album.tracks,
        start: number - 1,
    });
}

#[when(expr = "I play the second of {string}, {string}, {string} as {string}")]
fn play_list(world: &mut Calando, a: String, b: String, c: String, name: String) {
    let core = world.core();
    let tracks = vec![core.number(&a), core.number(&b), core.number(&c)];
    core.handle.send(Command::PlayList {
        name,
        tracks,
        start: 1,
    });
}

impl Calando {
    fn first_queue_after_play(&mut self) -> std::sync::Arc<control::QueueView> {
        let event = self.core().wait_for(Duration::from_secs(10), |e| {
            matches!(e, Event::QueueChanged(_))
        });
        match event {
            Some(Event::QueueChanged(queue)) => queue,
            _ => panic!("a Queue changed event came within 10 s"),
        }
    }
}

#[then(expr = "Calando plays {string}")]
fn calando_plays(world: &mut Calando, title: String) {
    let queue = world.first_queue_after_play();
    world.core().seen.push(Event::QueueChanged(queue.clone()));
    let tracks = world.tracks();
    let playing = queue.playing.map(|n| tracks[n].title.clone());
    assert_eq!(playing, Some(title));
}

#[then(expr = "next from {string} holds {}")]
fn next_from_holds(world: &mut Calando, name: String, list: String) {
    let queue = world
        .core()
        .seen
        .iter()
        .rev()
        .find_map(|e| match e {
            Event::QueueChanged(queue) => Some(queue.clone()),
            _ => None,
        })
        .expect("a Queue changed event came");
    let tracks = world.tracks();
    let titles: Vec<String> = queue
        .next_from
        .iter()
        .map(|&n| tracks[n].title.clone())
        .collect();
    assert_eq!(queue.next_from_name, name);
    assert_eq!(titles, quoted(&list));
}

#[then("a Scan finished event has come and the art folder holds 0 files")]
fn finished_before_thumbnails(world: &mut Calando) {
    let finished = world.core().wait_for(Duration::from_secs(10), |e| {
        matches!(e, Event::ScanFinished { .. })
    });
    let finished = finished.expect("Scan finished came while the thumbnails are held");
    world.core().seen.push(finished);
    assert_eq!(world.art_files(), Vec::<String>::new());
}

#[then("Thumbnails ready names exactly the albums with art")]
fn names_albums_with_art(world: &mut Calando) {
    let named = world.thumbnails_named();
    let tracks = world.tracks();
    let mut with_art: Vec<String> = control::albums(&tracks)
        .into_iter()
        .filter_map(|a| a.art.map(|art| art.hash))
        .collect();
    with_art.sort();
    with_art.dedup();
    assert!(!with_art.is_empty());
    assert_eq!(named, with_art);
}

#[then(expr = "Thumbnails ready names only {string}")]
fn names_only(world: &mut Calando, title: String) {
    let named = world.thumbnails_named();
    assert_eq!(world.albums_with_hashes(&named), vec![title]);
}

#[then("Thumbnails ready names no album")]
fn names_none(world: &mut Calando) {
    assert_eq!(world.thumbnails_named(), Vec::<String>::new());
}

#[then(expr = "the album {string} by {string} has a thumbnail file")]
fn has_thumbnail(world: &mut Calando, title: String, artist: String) {
    let album = world.album_named(&title, Some(&artist));
    let hash = album.art.expect("the album has art").hash;
    assert!(control::thumbnail_file(&world.art_folder(), &hash).is_file());
}

#[then(expr = "the album {string} by {string} has no thumbnail file")]
fn has_no_thumbnail(world: &mut Calando, title: String, artist: String) {
    let album = world.album_named(&title, Some(&artist));
    assert!(album.art.is_none(), "{:?}", album.art);
}
