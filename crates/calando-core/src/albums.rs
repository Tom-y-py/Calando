use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::art::{Art, Source};
use crate::scan::Track;

pub const VARIOUS_ARTISTS: &str = "Various artists";
pub const UNKNOWN_ARTIST: &str = "Unknown artist";
pub const UNKNOWN_ALBUM: &str = "Unknown album";

/// An album as the scanner spec's rules 4-9 make it: tracks are numbers in the track list.
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub title: String,
    pub artist: String,
    pub compilation: bool,
    pub tracks: Vec<usize>,
    pub art: Option<Art>,
    /// Rule 15.
    pub year: Option<u32>,
    /// Rule 14: the sort tag sorted by in place of `artist`, if any.
    pub artist_sort: Option<String>,
}

/// The Library's sort orders (docs/design.md section 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// A-Z by album artist, then album title.
    Artist,
    /// A-Z by album title, then album artist.
    Album,
    /// Newest first; albums without a year last, by artist.
    Year,
    /// When a scan first saw the album's files, newest first, then their file date.
    RecentlyAdded,
}

/// The Tracks tab's columns (docs/design.md section 14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackSort {
    Title,
    Artist,
    Album,
    Time,
}

/// The track's artists as shown: several joined with ", ", none as "Unknown artist".
pub fn artist_text(track: &Track) -> String {
    if track.artists.is_empty() {
        UNKNOWN_ARTIST.to_string()
    } else {
        track.artists.join(", ")
    }
}

/// Groups the tracks into albums, in the order each album's first track appears.
pub fn group(tracks: &[Track]) -> Vec<Album> {
    let compilations = compilations(tracks);
    let mut albums: Vec<Building> = Vec::new();
    let mut by_key: HashMap<(String, String), usize> = HashMap::new();
    for (number, track) in tracks.iter().enumerate() {
        let title = trimmed(&track.album).unwrap_or(UNKNOWN_ALBUM).to_string();
        let tagged_artist = trimmed(&track.album_artist);
        // A flag on another track of the album never overrides this track's own album artist.
        let compilation = track.compilation
            || tagged_artist.is_some_and(is_various)
            || (tagged_artist.is_none() && compilations.contains(&number));
        let artist = match (compilation, tagged_artist) {
            (true, _) => VARIOUS_ARTISTS.to_string(),
            (false, Some(artist)) => artist.to_string(),
            (false, None) => artist_text(track).trim().to_string(),
        };
        let key = (fold_case(&title), fold_case(&artist));
        let at = *by_key.entry(key).or_insert_with(|| {
            albums.push(Building::default());
            albums.len() - 1
        });
        let album = &mut albums[at];
        album.titles.push(title);
        album.artists.push(artist);
        album.compilation |= compilation;
        album.tracks.push(number);
        album.years.extend(track.year);
        let sort_tag = match tagged_artist {
            Some(_) => &track.album_artist_sort,
            None => &track.artist_sort,
        };
        album
            .sort_tags
            .extend(trimmed(sort_tag).map(str::to_string));
    }
    albums
        .into_iter()
        .map(|mut album| {
            album
                .tracks
                .sort_by(|&a, &b| track_order(&tracks[a], &tracks[b]));
            Album {
                title: most_common(&album.titles),
                artist: most_common(&album.artists),
                compilation: album.compilation,
                art: art(&album.tracks, tracks),
                year: album_year(&album.years),
                artist_sort: match album.compilation || album.sort_tags.is_empty() {
                    true => None,
                    false => Some(most_common(&album.sort_tags)),
                },
                tracks: album.tracks,
            }
        })
        .collect()
}

/// Rule 10: the embedded art of the album's first track that has any, else the cover or
/// folder image in the first track's folder. `album` is in track order.
fn art(album: &[usize], tracks: &[Track]) -> Option<Art> {
    let embedded = album.iter().find_map(|&n| {
        let track = &tracks[n];
        track.embedded_art.as_ref().map(|hash| Art {
            hash: hash.clone(),
            source: Source::Embedded(track.path.clone()),
        })
    });
    embedded.or_else(|| {
        let image = tracks[*album.first()?].folder_art.as_ref()?;
        Some(Art {
            hash: image.hash.clone(),
            source: Source::Image(image.path.clone()),
        })
    })
}

/// The album artists, each once, in the spec's rule 14 order.
pub fn album_artists(albums: &[Album]) -> Vec<String> {
    let keys = artist_keys(albums);
    let mut artists: Vec<(String, &(u8, String))> = Vec::new();
    for album in albums {
        let folded = fold_case(&album.artist);
        if !artists.iter().any(|(a, _)| fold_case(a) == folded) {
            artists.push((album.artist.clone(), &keys[&folded]));
        }
    }
    artists.sort_by(|(a, x), (b, y)| x.cmp(y).then_with(|| a.cmp(b)));
    artists.into_iter().map(|(name, _)| name).collect()
}

/// One sort key per artist (case folded), so all of an artist's albums stay together: the
/// sort tag of the first of its albums that has one, else the name.
pub(crate) fn artist_keys(albums: &[Album]) -> HashMap<String, (u8, String)> {
    let mut keys: HashMap<String, ((u8, String), bool)> = HashMap::new();
    for album in albums {
        let tagged = album.artist_sort.is_some() && album.artist != UNKNOWN_ARTIST;
        let key = keys
            .entry(fold_case(&album.artist))
            .or_insert_with(|| (artist_key(album), tagged));
        if tagged && !key.1 {
            *key = (artist_key(album), true);
        }
    }
    keys.into_iter()
        .map(|(name, (key, _))| (name, key))
        .collect()
}

#[derive(Default)]
struct Building {
    titles: Vec<String>,
    artists: Vec<String>,
    compilation: bool,
    tracks: Vec<usize>,
    years: Vec<u32>,
    sort_tags: Vec<String>,
}

/// Rule 15: the year most tracks have, the earliest on a tie.
fn album_year(years: &[u32]) -> Option<u32> {
    let count = |y: u32| years.iter().filter(|&&x| x == y).count();
    years
        .iter()
        .copied()
        .min_by_key(|&y| (std::cmp::Reverse(count(y)), y))
}

/// The albums in the given order, as positions in `albums`.
pub fn sorted(albums: &[Album], tracks: &[Track], sort: Sort) -> Vec<usize> {
    let title = |a: &Album| title_key(&a.title);
    let keys = artist_keys(albums);
    let artist_key = |a: &Album| keys[&fold_case(&a.artist)].clone();
    let mut order: Vec<usize> = (0..albums.len()).collect();
    match sort {
        Sort::Artist => order.sort_by_cached_key(|&i| (artist_key(&albums[i]), title(&albums[i]))),
        Sort::Album => order.sort_by_cached_key(|&i| (title(&albums[i]), artist_key(&albums[i]))),
        Sort::Year => order.sort_by_cached_key(|&i| {
            let album = &albums[i];
            (
                album.year.is_none(),
                std::cmp::Reverse(album.year),
                artist_key(album),
                title(album),
            )
        }),
        Sort::RecentlyAdded => order.sort_by_cached_key(|&i| {
            let album = &albums[i];
            let earliest = |of: fn(&Track) -> Option<i64>| {
                album
                    .tracks
                    .iter()
                    .map(|&n| of(&tracks[n]).unwrap_or(i64::MAX))
                    .min()
            };
            // A track the database has not stored yet is newer than any it has.
            let first_seen = earliest(|t| t.first_seen_ms);
            let file_date = earliest(|t| t.stamp.map(|s| s.modified_ns));
            (
                std::cmp::Reverse(first_seen),
                std::cmp::Reverse(file_date),
                artist_key(album),
                title(album),
            )
        }),
    }
    order
}

/// Every track in the Tracks tab's order, as track list numbers; `reversed` turns the whole list
/// round, as a second click on the column header does. Albums come in the Album sort's order,
/// the tracks of one album in the album page's order.
pub fn sorted_tracks(
    albums: &[Album],
    tracks: &[Track],
    sort: TrackSort,
    reversed: bool,
) -> Vec<usize> {
    let keys = artist_keys(albums);
    // Each track's album, as its place in the Album sort, and its place on the album page.
    let mut place = vec![(usize::MAX, 0); tracks.len()];
    for (rank, a) in sorted(albums, tracks, Sort::Album).into_iter().enumerate() {
        for (at, &t) in albums[a].tracks.iter().enumerate() {
            place[t] = (rank, at);
        }
    }
    // Rule 14 for a track: its own sort tag, else the one the albums use for its artist name.
    let artist_key = |t: usize| {
        let track = &tracks[t];
        if let Some(tag) = track.artist_sort.as_deref()
            && !tag.trim().is_empty()
            && !track.artists.is_empty()
        {
            return tag_key(tag);
        }
        let text = artist_text(track);
        keys.get(&fold_case(&text))
            .cloned()
            .unwrap_or_else(|| sort_key(&text))
    };
    let title = |t: usize| title_key(&tracks[t].title);
    let seconds = |t: usize| tracks[t].length.as_secs_f64().round() as u64;
    let mut order: Vec<usize> = (0..tracks.len()).collect();
    match sort {
        TrackSort::Title => order.sort_by_cached_key(|&t| (title(t), artist_key(t), place[t], t)),
        TrackSort::Artist => order.sort_by_cached_key(|&t| (artist_key(t), place[t], t)),
        TrackSort::Album => order.sort_by_cached_key(|&t| (place[t], t)),
        TrackSort::Time => {
            order.sort_by_cached_key(|&t| (seconds(t), title(t), artist_key(t), place[t], t))
        }
    }
    if reversed {
        order.reverse();
    }
    order
}

/// "42 s", "38 min", "2 h 4 min"
pub fn length_text(length: std::time::Duration) -> String {
    let seconds = length.as_secs_f64().round() as u64;
    let minutes = (seconds as f64 / 60.0).round() as u64;
    match (seconds, minutes) {
        (0..60, _) => format!("{seconds} s"),
        (_, 0..60) => format!("{minutes} min"),
        _ => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// "2 discs, 32 tracks, 2 h 4 min": the exact lengths added up, rounded once.
pub fn totals(album: &Album, tracks: &[Track]) -> String {
    let discs = {
        let mut discs: Vec<u32> = album
            .tracks
            .iter()
            .map(|&n| tracks[n].disc.unwrap_or(1))
            .collect();
        discs.sort();
        discs.dedup();
        discs.len()
    };
    let length: std::time::Duration = album.tracks.iter().map(|&n| tracks[n].length).sum();
    let time = length_text(length);
    let count =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    let tracks = count(album.tracks.len(), "track", "tracks");
    match discs {
        1 => format!("{tracks}, {time}"),
        n => format!("{}, {tracks}, {time}", count(n, "disc", "discs")),
    }
}

/// Album titles sort with case and accents ignored; unlike artists, "The" counts.
pub(crate) fn title_key(title: &str) -> String {
    title
        .trim()
        .to_lowercase()
        .chars()
        .map(fold_accent)
        .collect()
}

/// Rule 14 for an album: its sort tag when it has one, else its artist name.
fn artist_key(album: &Album) -> (u8, String) {
    match &album.artist_sort {
        Some(tag) if album.artist != UNKNOWN_ARTIST => tag_key(tag),
        _ => sort_key(&album.artist),
    }
}

/// Rule 14 for a sort tag: case and accents ignored, but not a leading "The".
fn tag_key(tag: &str) -> (u8, String) {
    let folded: String = tag.trim().to_lowercase().chars().map(fold_accent).collect();
    (if is_latin(&folded) { 0 } else { 1 }, folded)
}

/// Rule 6, for tracks that share one folder and one album title: the compilation flag on any
/// of them, or no album artist on any and three or more different track artists (each value
/// of a multi-artist tag counted on its own). A missing album title is never grouped this way.
/// A compilation found in one folder also takes in the same album title in sibling folders,
/// so discs kept in CD1 and CD2 folders stay one album.
fn compilations(tracks: &[Track]) -> HashSet<usize> {
    let mut groups: HashMap<(&Path, String), Vec<usize>> = HashMap::new();
    for (number, track) in tracks.iter().enumerate() {
        let (Some(album), Some(folder)) = (trimmed(&track.album), track.path.parent()) else {
            continue;
        };
        groups
            .entry((folder, fold_case(album)))
            .or_default()
            .push(number);
    }
    let found: Vec<(&Path, String)> = groups
        .iter()
        .filter(|(_, numbers)| {
            let group = || numbers.iter().map(|&n| &tracks[n]);
            if group().any(|t| t.compilation) {
                return true;
            }
            if group().any(|t| trimmed(&t.album_artist).is_some()) {
                return false;
            }
            let mut artists: Vec<String> = group()
                .flat_map(|t| t.artists.iter().map(|a| fold_case(a)))
                .collect();
            artists.sort();
            artists.dedup();
            artists.len() >= 3
        })
        .map(|((folder, album), _)| (folder.parent().unwrap_or(folder), album.clone()))
        .collect();
    groups
        .into_iter()
        .filter(|((folder, album), _)| {
            let parent = folder.parent().unwrap_or(folder);
            found.iter().any(|(p, a)| *p == parent && a == album)
        })
        .flat_map(|(_, numbers)| numbers)
        .collect()
}

fn is_various(artist: &str) -> bool {
    matches!(
        fold_case(artist).as_str(),
        "various artists" | "various" | "va"
    )
}

pub(crate) fn trimmed(text: &Option<String>) -> Option<&str> {
    text.as_deref().map(str::trim).filter(|t| !t.is_empty())
}

/// What tells albums apart (rules 4-9): title and artist with case ignored, so an album keeps
/// it when a retag changes which spelling is shown.
pub fn key(album: &Album) -> (String, String) {
    (fold_case(&album.title), fold_case(&album.artist))
}

pub(crate) fn fold_case(text: &str) -> String {
    text.trim().to_lowercase()
}

/// The spelling most tracks use; the first one seen on a tie.
pub(crate) fn most_common(spellings: &[String]) -> String {
    let count = |s: &String| spellings.iter().filter(|t| *t == s).count();
    let mut best = &spellings[0];
    for spelling in spellings {
        if count(spelling) > count(best) {
            best = spelling;
        }
    }
    best.clone()
}

/// Rule 9: disc (none counts as 1), then track number; tracks without a number come after
/// the numbered ones, by file name.
fn track_order(a: &Track, b: &Track) -> Ordering {
    let place = |t: &Track| t.number.map(|n| (t.disc.unwrap_or(1), n));
    match (place(a), place(b)) {
        (Some(x), Some(y)) => x
            .cmp(&y)
            .then_with(|| a.path.file_name().cmp(&b.path.file_name())),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.path.file_name().cmp(&b.path.file_name()),
    }
}

/// Rule 14: a leading "The " is ignored, and case and accents; Latin names first, then other
/// scripts in Unicode order; "Various artists" and "Unknown artist" last.
pub(crate) fn sort_key(name: &str) -> (u8, String) {
    if name == VARIOUS_ARTISTS {
        return (2, String::new());
    }
    if name == UNKNOWN_ARTIST {
        return (3, String::new());
    }
    let lower = name.trim().to_lowercase();
    let without_the = lower.strip_prefix("the ").unwrap_or(&lower);
    let folded: String = without_the.chars().map(fold_accent).collect();
    (if is_latin(&folded) { 0 } else { 1 }, folded)
}

/// Latin-1, Latin Extended-A and -B, and Latin Extended Additional (Vietnamese and others).
fn is_latin(text: &str) -> bool {
    text.chars()
        .next()
        .is_some_and(|c| matches!(c as u32, 0..=0x24F | 0x1E00..=0x1EFF))
}

/// The base letter of a Latin letter with an accent (U+00C0 to U+017F): from Unicode's
/// decompositions, and hand-picked for letters that have none (æ ø ß ð þ ł đ ħ ı œ ŋ ŧ ĸ ŉ);
/// any other character is kept.
pub(crate) fn fold_accent(c: char) -> char {
    const BASE: &str = "aaaaaaaceeeeiiiidnooooo×ouuuuytsaaaaaaaceeeeiiiidnooooo÷ouuuuytyaaaaaaccccccccddddeeeeeeeeeegggggggghhhhiiiiiiiiiiiijjkkkllllllllllnnnnnnnnnoooooooorrrrrrssssssssttttttuuuuuuuuuuuuwwyyyzzzzzzs";
    match c as u32 {
        0xC0..=0x17F => BASE.chars().nth(c as usize - 0xC0).unwrap_or(c),
        _ => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::FolderArt;
    use std::path::PathBuf;
    use std::time::Duration;

    fn track(path: &str, artist: &str, album: &str, album_artist: Option<&str>) -> Track {
        Track {
            path: PathBuf::from(path),
            title: path.to_string(),
            has_title: true,
            artists: vec![artist.to_string()],
            album: (!album.is_empty()).then(|| album.to_string()),
            album_artist: album_artist.map(str::to_string),
            number: None,
            disc: None,
            compilation: false,
            length: Duration::from_secs(4),
            ..Track::default()
        }
    }

    #[test]
    fn va_and_various_in_any_case_make_a_compilation() {
        for name in ["VA", "va", "Various", "VARIOUS ARTISTS"] {
            let albums = group(&[track("/m/a.mp3", "One", "Mix", Some(name))]);
            assert_eq!(albums[0].artist, VARIOUS_ARTISTS, "{name}");
            assert!(albums[0].compilation, "{name}");
        }
    }

    #[test]
    fn two_artists_in_one_folder_are_not_a_guessed_compilation() {
        let albums = group(&[
            track("/m/x/a.mp3", "One", "Split", None),
            track("/m/x/b.mp3", "Two", "Split", None),
        ]);
        assert_eq!(albums.len(), 2);
        assert!(albums.iter().all(|a| !a.compilation));
    }

    #[test]
    fn three_values_of_one_multi_artist_tag_are_three_artists() {
        let mut both = track("/m/x/a.mp3", "One", "Trio", None);
        both.artists = vec!["One".to_string(), "Two".to_string()];
        let albums = group(&[both, track("/m/x/b.mp3", "Three", "Trio", None)]);
        assert_eq!(albums.len(), 1);
        assert!(albums[0].compilation);
    }

    #[test]
    fn a_missing_album_title_never_makes_a_guessed_compilation() {
        let albums = group(&[
            track("/m/x/a.mp3", "One", "", None),
            track("/m/x/b.mp3", "Two", "", None),
            track("/m/x/c.mp3", "Three", "", None),
        ]);
        assert_eq!(albums.len(), 3);
        assert!(
            albums
                .iter()
                .all(|a| a.title == UNKNOWN_ALBUM && !a.compilation)
        );
    }

    #[test]
    fn a_flagged_track_with_no_album_title_is_a_compilation() {
        let mut flagged = track("/m/x/a.mp3", "One", "", None);
        flagged.compilation = true;
        let albums = group(&[flagged]);
        assert!(albums[0].compilation);
        assert_eq!(albums[0].artist, VARIOUS_ARTISTS);
    }

    #[test]
    fn a_flag_on_another_track_keeps_a_tracks_own_album_artist() {
        let mut flagged = track("/m/x/a.mp3", "One", "Mix", None);
        flagged.compilation = true;
        let albums = group(&[
            flagged,
            track("/m/x/b.mp3", "Tape Hiss", "Mix", Some("Tape Hiss")),
        ]);
        assert_eq!(albums.len(), 2);
        assert_eq!(albums[1].artist, "Tape Hiss");
    }

    fn with_art(mut track: Track, embedded: Option<&str>, image: Option<&str>) -> Track {
        track.embedded_art = embedded.map(str::to_string);
        track.folder_art = image.map(|hash| FolderArt {
            path: track.path.with_file_name("cover.jpg"),
            stamp: None,
            hash: hash.to_string(),
        });
        track
    }

    #[test]
    fn embedded_art_comes_from_the_first_track_that_has_any() {
        let mut first = track("/m/a/1.flac", "A", "Album", None);
        first.number = Some(1);
        let mut second = track("/m/a/2.flac", "A", "Album", None);
        second.number = Some(2);
        // The track list holds the second track first, so album order is what counts.
        let tracks = [
            with_art(second, Some("second"), Some("image")),
            with_art(first, None, Some("image")),
        ];
        let art = group(&tracks)[0].art.clone().expect("the album has art");
        assert_eq!(art.hash, "second");
        assert_eq!(art.source, Source::Embedded(PathBuf::from("/m/a/2.flac")));
    }

    #[test]
    fn without_embedded_art_the_first_tracks_folder_image_is_used() {
        let mut first = track("/m/a/CD1/1.flac", "A", "Album", None);
        first.number = Some(1);
        first.disc = Some(1);
        let mut later = track("/m/a/CD2/1.flac", "A", "Album", None);
        later.number = Some(1);
        later.disc = Some(2);
        let tracks = [
            with_art(later, None, Some("cd2")),
            with_art(first, None, Some("cd1")),
        ];
        let art = group(&tracks)[0].art.clone().expect("the album has art");
        assert_eq!(art.hash, "cd1");
        assert_eq!(
            art.source,
            Source::Image(PathBuf::from("/m/a/CD1/cover.jpg"))
        );
    }

    #[test]
    fn latin_names_outside_the_folding_table_still_sort_with_latin_names() {
        let album = |artist: &str| Album {
            title: "A".to_string(),
            artist: artist.to_string(),
            compilation: false,
            tracks: vec![],
            art: None,
            year: None,
            artist_sort: None,
        };
        // Ở (U+1EDE) has a code point above Cyrillic, so only the Latin check puts it first.
        let sorted = album_artists(&[album("Беларусь"), album("Ở Đây"), album("Zed")]);
        assert_eq!(sorted, ["Zed", "Ở Đây", "Беларусь"]);
    }

    #[test]
    fn a_compilation_split_into_disc_folders_stays_one_album() {
        let albums = group(&[
            track("/m/Mix/CD1/a.mp3", "One", "Mix", None),
            track("/m/Mix/CD1/b.mp3", "Two", "Mix", None),
            track("/m/Mix/CD1/c.mp3", "Three", "Mix", None),
            track("/m/Mix/CD2/d.mp3", "One", "Mix", None),
            track("/m/Mix/CD2/e.mp3", "Four", "Mix", None),
        ]);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].artist, VARIOUS_ARTISTS);
        assert_eq!(albums[0].tracks.len(), 5);
    }

    #[test]
    fn a_flag_on_some_tracks_makes_the_whole_album_a_compilation() {
        let mut flagged = track("/m/x/a.mp3", "One", "Mix", None);
        flagged.compilation = true;
        let albums = group(&[flagged, track("/m/x/b.mp3", "Two", "Mix", None)]);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].artist, VARIOUS_ARTISTS);
        assert_eq!(albums[0].tracks, [0, 1]);
    }

    fn album(title: &str, artist: &str, sort: Option<&str>) -> Album {
        Album {
            title: title.to_string(),
            artist: artist.to_string(),
            compilation: false,
            tracks: vec![],
            art: None,
            year: None,
            artist_sort: sort.map(str::to_string),
        }
    }

    fn titles(albums: &[Album], sort: Sort) -> Vec<&str> {
        sorted(albums, &[], sort)
            .into_iter()
            .map(|i| albums[i].title.as_str())
            .collect()
    }

    #[test]
    fn totals_just_under_an_hour_read_in_hours() {
        let mut tracks = vec![track("/m/a.flac", "A", "X", None)];
        tracks[0].length = Duration::from_secs(3580);
        let album = Album {
            tracks: vec![0],
            ..album("X", "A", None)
        };
        assert_eq!(totals(&album, &tracks), "1 track, 1 h 0 min");
        tracks[0].length = Duration::from_secs(3569);
        assert_eq!(totals(&album, &tracks), "1 track, 59 min");
    }

    #[test]
    fn unknown_artist_stays_last_even_with_a_sort_tag() {
        let albums = [
            album("U", UNKNOWN_ARTIST, Some("Aaa")),
            album("Z", "Zed", None),
        ];
        assert_eq!(titles(&albums, Sort::Artist), ["Z", "U"]);
    }

    #[test]
    fn one_tagged_album_gives_the_whole_artist_its_sort_key() {
        let albums = [
            album("B1", "The Band", None),
            album("M", "Middle", None),
            album("B2", "The Band", Some("Zzz Band")),
        ];
        assert_eq!(titles(&albums, Sort::Artist), ["M", "B1", "B2"]);
        assert_eq!(album_artists(&albums), ["Middle", "The Band"]);
    }

    #[test]
    fn a_guest_track_sorts_by_the_sort_tag_its_artist_has_on_albums() {
        let mut own = track(
            "/m/k/updraft.flac",
            "DJ Kestrel",
            "Updraft",
            Some("DJ Kestrel"),
        );
        own.album_artist_sort = Some("Kestrel, DJ".to_string());
        let guest = track("/m/a/guest.flac", "DJ Kestrel", "Duets", Some("Ana"));
        let tracks = [
            track("/m/i/kito.flac", "Kito", "Signals", Some("Kito")),
            guest,
            track("/m/a/ana.flac", "Ana", "Duets", Some("Ana")),
            own,
        ];
        let albums = group(&tracks);
        let order = sorted_tracks(&albums, &tracks, TrackSort::Artist, false);
        let titles: Vec<&str> = order.iter().map(|&t| tracks[t].title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "/m/a/ana.flac",
                "/m/a/guest.flac",
                "/m/k/updraft.flac",
                "/m/i/kito.flac"
            ]
        );
    }
}
