//! Search as in docs/design.md section 5: every word must be found, in any field, with case
//! and accents ignored. The window builds an [`Index`] when the track list changes and asks
//! it on each key press.

use std::ops::Range;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::albums::{self, Album, Sort};
use crate::artists::{ListedArtist, artists};
use crate::playlists::{Kind, Node};
use crate::scan::Track;

/// Text folded for matching, with where each folded byte came from in the original.
#[derive(Debug, Default)]
struct Folded {
    text: String,
    /// For each byte of `text`, the start and end byte of the original character it came
    /// from; u32 rather than a range of usize halves the index (names are short). Empty when
    /// every byte stayed in its place, as in most names, which saves most of the index.
    from: Vec<(u32, u32)>,
}

impl Folded {
    fn new(original: &str) -> Folded {
        let mut folded = Folded::default();
        // Where the last character pushed starts in `text`, and whether it was Latin.
        let mut last: Option<(usize, bool)> = None;
        for (at, c) in original.char_indices() {
            let source = at..at + c.len_utf8();
            if let Some((start, latin)) = last {
                // A mark stored apart from its letter ("o" then U+0308) belongs to the letter
                // before: dropped after a Latin letter, joined to any other. Decomposed Hangul
                // (as macOS stores file names) is joined the same way.
                let previous = folded.text[start..].chars().next().expect("a character");
                let dropped = latin && is_combining_mark(c);
                let joined = (!latin)
                    .then(|| unicode_normalization::char::compose(previous, c))
                    .flatten();
                if dropped || joined.is_some() {
                    let from = folded.from[start].0;
                    folded.text.truncate(start);
                    folded.from.truncate(start);
                    let kept = joined.unwrap_or(previous);
                    folded.text.push(kept);
                    folded
                        .from
                        .extend((start..folded.text.len()).map(|_| (from, source.end as u32)));
                    continue;
                }
            }
            let base = std::iter::once(c).nfd().next().unwrap_or(c);
            let latin = is_latin(base);
            // Accents are dropped from Latin letters only: in Cyrillic, Japanese or Arabic
            // the marks make different letters.
            let letter = if latin { base } else { c };
            for lower in letter.to_lowercase() {
                let plain = if latin {
                    albums::fold_accent(lower)
                } else {
                    lower
                };
                let start = folded.text.len();
                folded.text.push(plain);
                folded.from.extend(
                    (start..folded.text.len()).map(|_| (source.start as u32, source.end as u32)),
                );
                last = Some((start, latin));
            }
        }
        let in_place = (folded.from.iter().enumerate())
            .all(|(i, &(start, end))| start as usize == i && end as usize == i + 1);
        if in_place {
            folded.from = Vec::new();
        } else {
            folded.from.shrink_to_fit();
        }
        folded.text.shrink_to_fit();
        folded
    }

    /// The original byte ranges where `word` is found, merged where they touch.
    fn marks(&self, word: &str, marks: &mut Vec<Range<usize>>) {
        let mut from = 0;
        while let Some(found) = self.text[from..].find(word) {
            let start = from + found;
            let end = start + word.len();
            marks.push(if self.from.is_empty() {
                start..end
            } else {
                self.from[start].0 as usize..self.from[end - 1].1 as usize
            });
            from = start + word.chars().next().map_or(1, char::len_utf8);
        }
    }
}

fn is_latin(c: char) -> bool {
    c.is_ascii_alphabetic() || matches!(c, '\u{C0}'..='\u{24F}' | '\u{1E00}'..='\u{1EFF}')
}

/// The text folded the way the index folds it, for search words.
fn fold(text: &str) -> String {
    Folded::new(text).text
}

/// The first year of the decade a search word names: "80s", "1980s", "'80s" or "eighties".
/// Two digits from 30 to 90 are the 1900s, 00 to 20 the 2000s.
fn decade(word: &str) -> Option<u32> {
    const WORDS: [(&str, u32); 8] = [
        ("twenties", 2020),
        ("thirties", 1930),
        ("forties", 1940),
        ("fifties", 1950),
        ("sixties", 1960),
        ("seventies", 1970),
        ("eighties", 1980),
        ("nineties", 1990),
    ];
    if let Some((_, start)) = WORDS.iter().find(|(name, _)| *name == word) {
        return Some(*start);
    }
    let digits = word
        .trim_start_matches(['\'', '\u{2018}', '\u{2019}'])
        .strip_suffix('s')?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || !digits.ends_with('0') {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    match digits.len() {
        4 => Some(number),
        2 if number >= 30 => Some(1900 + number),
        2 => Some(2000 + number),
        _ => None,
    }
}

#[derive(Debug)]
struct TrackEntry {
    title: Folded,
    artist: Folded,
    /// Album, album artist and genres, one per line.
    other: String,
    /// Boxed, as only files without a title tag have one.
    file_name: Option<Box<(String, Folded)>>,
    decade: Option<u32>,
}

#[derive(Debug)]
struct AlbumEntry {
    title: Folded,
    artist: Folded,
    genres: String,
    decades: Vec<u32>,
}

/// What a search looks through, built once per track list.
#[derive(Debug, Default)]
pub struct Index {
    tracks: Vec<TrackEntry>,
    albums: Vec<AlbumEntry>,
    artists: Vec<(ListedArtist, Folded)>,
    /// Tracks by album artist, album, disc and number; albums by Artist sort.
    track_order: Vec<usize>,
    album_order: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackHit {
    /// The track's number in the track list.
    pub track: usize,
    /// Byte ranges of the title and the artist text ([`albums::artist_text`]) that matched.
    pub title_marks: Vec<Range<usize>>,
    pub artist_marks: Vec<Range<usize>>,
    /// For a file with no title tag: its file name and the ranges of it that matched.
    pub file_name: Option<(String, Vec<Range<usize>>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumHit {
    /// The album's place in the albums the index was built from.
    pub album: usize,
    pub title_marks: Vec<Range<usize>>,
    pub artist_marks: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistHit {
    pub artist: ListedArtist,
    pub name_marks: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistHit {
    pub id: i64,
    pub name_marks: Vec<Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    /// The place in the results' artists.
    Artist(usize),
    Album(usize),
    /// The playlist's id.
    Playlist(i64),
    Track(usize),
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Results {
    pub top: Option<Top>,
    pub tracks: Vec<TrackHit>,
    pub albums: Vec<AlbumHit>,
    pub artists: Vec<ArtistHit>,
    pub playlists: Vec<PlaylistHit>,
}

impl Index {
    /// `albums` is the track list grouped by [`albums::group`].
    pub fn new(tracks: &[Track], albums: &[Album]) -> Index {
        let tracks_entries = tracks
            .iter()
            .map(|track| {
                let mut other: Vec<&str> = Vec::new();
                other.extend(track.album.as_deref());
                other.extend(track.album_artist.as_deref());
                other.extend(track.genres.iter().map(String::as_str));
                let file_name = (!track.has_title)
                    .then(|| track.path.file_name())
                    .flatten()
                    .map(|name| {
                        let name = name.to_string_lossy().into_owned();
                        let folded = Folded::new(&name);
                        Box::new((name, folded))
                    });
                TrackEntry {
                    title: Folded::new(&track.title),
                    // The artist text as shown, without the "Unknown artist" placeholder.
                    artist: Folded::new(&track.artists.join(", ")),
                    other: fold(&other.join("\n")),
                    file_name,
                    decade: track.year.map(|y| y / 10 * 10),
                }
            })
            .collect();
        let album_entries = albums
            .iter()
            .map(|album| {
                let genres: Vec<&str> = album
                    .tracks
                    .iter()
                    .flat_map(|&n| tracks[n].genres.iter().map(String::as_str))
                    .collect();
                let mut decades: Vec<u32> = album
                    .tracks
                    .iter()
                    .filter_map(|&n| tracks[n].year.map(|y| y / 10 * 10))
                    .collect();
                decades.sort();
                decades.dedup();
                let real = |name: &str, placeholders: &[&str]| {
                    Folded::new(if placeholders.contains(&name) {
                        ""
                    } else {
                        name
                    })
                };
                AlbumEntry {
                    title: real(&album.title, &[albums::UNKNOWN_ALBUM]),
                    artist: real(
                        &album.artist,
                        &[albums::UNKNOWN_ARTIST, albums::VARIOUS_ARTISTS],
                    ),
                    genres: fold(&genres.join("\n")),
                    decades,
                }
            })
            .collect();
        let artists = (artists(albums, tracks).into_iter())
            .map(|artist| {
                let name = Folded::new(&artist.name);
                (artist, name)
            })
            .collect();
        let album_order = albums::sorted(albums, tracks, Sort::Artist);
        let track_order = album_order
            .iter()
            .flat_map(|&a| albums[a].tracks.iter().copied())
            .collect();
        Index {
            tracks: tracks_entries,
            albums: album_entries,
            artists,
            track_order,
            album_order,
        }
    }

    /// Playlists are given with each search, not indexed: they change without the track list, and
    /// only their names are searched.
    pub fn search(&self, query: &str, playlists: &[Node]) -> Results {
        let words: Vec<String> = query.split_whitespace().map(fold).collect();
        if words.is_empty() {
            return Results::default();
        }
        let whole = words.join(" ");
        let is_whole =
            |f: &Folded| f.text.split_whitespace().collect::<Vec<_>>().join(" ") == whole;
        let marks = |f: &Folded| {
            let mut marks = Vec::new();
            for word in &words {
                f.marks(word, &mut marks);
            }
            merge(marks)
        };
        let decades: Vec<Option<u32>> = words.iter().map(|w| decade(w)).collect();

        let mut best: Option<((bool, u8, usize), Top)> = None;
        let mut consider = |key: (bool, u8, usize), top: Top| {
            if best.as_ref().is_none_or(|(b, _)| key < *b) {
                best = Some((key, top));
            }
        };

        let mut tracks = Vec::new();
        for (place, &n) in self.track_order.iter().enumerate() {
            let entry = &self.tracks[n];
            let found = words.iter().zip(&decades).all(|(word, decade)| {
                decade.is_some() && *decade == entry.decade
                    || entry.title.text.contains(word.as_str())
                    || entry.artist.text.contains(word.as_str())
                    || entry.other.contains(word.as_str())
                    || entry
                        .file_name
                        .as_deref()
                        .is_some_and(|(_, f)| f.text.contains(word.as_str()))
            });
            if !found {
                continue;
            }
            let whole_name = is_whole(&entry.title) || is_whole(&entry.artist);
            consider((!whole_name, 3, place), Top::Track(n));
            tracks.push(TrackHit {
                track: n,
                title_marks: marks(&entry.title),
                artist_marks: marks(&entry.artist),
                file_name: entry
                    .file_name
                    .as_deref()
                    .map(|(name, folded)| (name.clone(), marks(folded))),
            });
        }

        let mut albums = Vec::new();
        for (place, &a) in self.album_order.iter().enumerate() {
            let entry = &self.albums[a];
            let found = words.iter().zip(&decades).all(|(word, decade)| {
                decade.is_some_and(|d| entry.decades.contains(&d))
                    || entry.title.text.contains(word.as_str())
                    || entry.artist.text.contains(word.as_str())
                    || entry.genres.contains(word.as_str())
            });
            if !found {
                continue;
            }
            let whole_name = is_whole(&entry.title) || is_whole(&entry.artist);
            consider((!whole_name, 1, place), Top::Album(a));
            albums.push(AlbumHit {
                album: a,
                title_marks: marks(&entry.title),
                artist_marks: marks(&entry.artist),
            });
        }

        let mut found_artists = Vec::new();
        for (artist, name) in &self.artists {
            if words.iter().all(|word| name.text.contains(word.as_str())) {
                let place = found_artists.len();
                consider((!is_whole(name), 0, place), Top::Artist(place));
                found_artists.push(ArtistHit {
                    artist: artist.clone(),
                    name_marks: marks(name),
                });
            }
        }

        let mut found_playlists = Vec::new();
        for (place, node) in playlists.iter().enumerate() {
            if node.kind == Kind::Folder {
                continue;
            }
            let name = Folded::new(&node.name);
            if words.iter().all(|word| name.text.contains(word.as_str())) {
                consider((!is_whole(&name), 2, place), Top::Playlist(node.id));
                found_playlists.push(PlaylistHit {
                    id: node.id,
                    name_marks: marks(&name),
                });
            }
        }

        Results {
            top: best.map(|(_, top)| top),
            tracks,
            albums,
            artists: found_artists,
            playlists: found_playlists,
        }
    }
}

fn merge(mut marks: Vec<Range<usize>>) -> Vec<Range<usize>> {
    marks.sort_by_key(|r| (r.start, r.end));
    let mut merged: Vec<Range<usize>> = Vec::new();
    for mark in marks {
        match merged.last_mut() {
            Some(last) if mark.start <= last.end => last.end = last.end.max(mark.end),
            _ => merged.push(mark),
        }
    }
    merged
}

/// A search as stored in the recent list: trimmed, with inner spaces kept.
pub(crate) fn recent_text(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Recent searches are the same when they fold to the same words.
pub(crate) fn same_search(a: &str, b: &str) -> bool {
    let words = |t: &str| t.split_whitespace().map(fold).collect::<Vec<_>>();
    words(a) == words(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(original: &str, word: &str) -> Vec<String> {
        let folded = Folded::new(original);
        let mut marks = Vec::new();
        folded.marks(&fold(word), &mut marks);
        merge(marks)
            .into_iter()
            .map(|r| original[r].to_string())
            .collect()
    }

    #[test]
    fn accents_fold_on_latin_letters_only() {
        assert_eq!(fold("Björk"), "bjork");
        assert_eq!(fold("Bjo\u{308}rk"), "bjork");
        assert_eq!(fold("Tiếng Việt"), "tieng viet");
        assert_eq!(fold("Øresund Łódź"), "oresund lodz");
        assert_eq!(fold("Йод"), "йод");
        assert_eq!(fold("И\u{306}од"), "йод");
        assert_ne!(fold("Йод"), fold("Иод"));
        assert_eq!(fold("ド"), "ド");
        assert_eq!(fold("ト\u{3099}"), "ド");
        let hangul: String = "한국".nfd().collect();
        assert_ne!(hangul, "한국");
        assert_eq!(fold(&hangul), "한국");
    }

    #[test]
    fn marks_point_at_the_original_text() {
        assert_eq!(shown("Björk", "bjork"), ["Björk"]);
        assert_eq!(shown("Bjo\u{308}rk", "jo"), ["jo\u{308}"]);
        assert_eq!(shown("Blue in Green", "e"), ["e", "ee"]);
        assert_eq!(shown("坂本龍一", "龍"), ["龍"]);
    }

    #[test]
    fn decade_words() {
        assert_eq!(decade("80s"), Some(1980));
        assert_eq!(decade("'80s"), Some(1980));
        assert_eq!(decade("\u{2018}80s"), Some(1980));
        assert_eq!(decade("1980s"), Some(1980));
        assert_eq!(decade("00s"), Some(2000));
        assert_eq!(decade("20s"), Some(2020));
        assert_eq!(decade("30s"), Some(1930));
        assert_eq!(decade("eighties"), Some(1980));
        assert_eq!(decade("1985"), None);
        assert_eq!(decade("85s"), None);
        assert_eq!(decade("s"), None);
    }

    #[test]
    fn the_various_artists_placeholder_is_not_searched() {
        let track = |n: u32, artist: &str| Track {
            path: format!("/music/Hits/{n}.flac").into(),
            title: format!("Song {n}"),
            has_title: true,
            artists: vec![artist.to_string()],
            album: Some("Summer Hits".to_string()),
            number: Some(n),
            ..Track::default()
        };
        let tracks = [track(1, "Ann"), track(2, "Bob"), track(3, "Cy")];
        let albums = albums::group(&tracks);
        assert_eq!(albums[0].artist, albums::VARIOUS_ARTISTS);
        let index = Index::new(&tracks, &albums);
        assert_eq!(index.search("various", &[]), Results::default());
        assert_eq!(index.search("summer", &[]).albums.len(), 1);
    }
}
