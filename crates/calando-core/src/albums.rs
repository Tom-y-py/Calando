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
    let mut artists: Vec<String> = Vec::new();
    for album in albums {
        if !artists
            .iter()
            .any(|a| fold_case(a) == fold_case(&album.artist))
        {
            artists.push(album.artist.clone());
        }
    }
    artists.sort_by_cached_key(|name| (sort_key(name), name.clone()));
    artists
}

#[derive(Default)]
struct Building {
    titles: Vec<String>,
    artists: Vec<String>,
    compilation: bool,
    tracks: Vec<usize>,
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

pub(crate) fn fold_case(text: &str) -> String {
    text.trim().to_lowercase()
}

/// The spelling most tracks use; the first one seen on a tie.
fn most_common(spellings: &[String]) -> String {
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
fn sort_key(name: &str) -> (u8, String) {
    if name == VARIOUS_ARTISTS {
        return (2, String::new());
    }
    if name == UNKNOWN_ARTIST {
        return (3, String::new());
    }
    let lower = name.trim().to_lowercase();
    let without_the = lower.strip_prefix("the ").unwrap_or(&lower);
    let folded: String = without_the.chars().map(fold_accent).collect();
    // Latin-1, Latin Extended-A and -B, and Latin Extended Additional (Vietnamese and others).
    let latin = folded
        .chars()
        .next()
        .is_some_and(|c| matches!(c as u32, 0..=0x24F | 0x1E00..=0x1EFF));
    (if latin { 0 } else { 1 }, folded)
}

/// The base letter of a Latin letter with an accent (U+00C0 to U+017F): from Unicode's
/// decompositions, and hand-picked for letters that have none (æ ø ß ð þ ł đ ħ ı œ ŋ ŧ ĸ ŉ);
/// any other character is kept.
fn fold_accent(c: char) -> char {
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
            stamp: None,
            embedded_art: None,
            folder_art: None,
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
}
