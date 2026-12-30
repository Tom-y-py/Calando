//! What an artist's page holds and how it plays (docs/design.md section 4). The rules are in
//! tests/features/artist.feature.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::albums::{
    Album, UNKNOWN_ARTIST, VARIOUS_ARTISTS, artist_keys, artist_text, fold_case, most_common,
    sort_key, title_key, trimmed,
};
use crate::history::Span;
use crate::scan::Track;

/// How many top tracks a page can show.
const TOP_TRACKS: usize = 10;
/// Best first, for a folder that has several.
const PHOTO_EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArtistSort {
    #[default]
    Newest,
    Oldest,
    Title,
}

impl ArtistSort {
    pub(crate) fn name(self) -> &'static str {
        match self {
            ArtistSort::Newest => "newest",
            ArtistSort::Oldest => "oldest",
            ArtistSort::Title => "title",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [ArtistSort::Newest, ArtistSort::Oldest, ArtistSort::Title]
            .into_iter()
            .find(|s| s.name() == name)
    }
}

/// The choices that hold for all artist pages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtistPage {
    /// "Albums in order": Play goes album by album.
    pub in_order: bool,
    /// The time the top tracks are counted over.
    pub span: Span,
    pub sort: ArtistSort,
}

/// An artist's page: albums are places in the album list, tracks numbers in the track list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Artist {
    pub name: String,
    pub albums: Vec<usize>,
    pub singles: Vec<usize>,
    pub appears_on: Vec<usize>,
    /// Every track of the page once, in the order of its sections.
    pub tracks: Vec<usize>,
}

/// An artist with a page, as lists and search results show them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedArtist {
    pub name: String,
    /// Their own.
    pub albums: usize,
    pub singles: usize,
    /// Tracks whose artist tag names them.
    pub tracks: usize,
}

/// Every artist who has a page, in the order of rule 14. The Artists tab shows those with an
/// album or single of their own.
pub fn artists(albums: &[Album], tracks: &[Track]) -> Vec<ListedArtist> {
    let mut found: HashMap<String, (ListedArtist, Vec<(String, usize)>)> = HashMap::new();
    let spelled = |name: &str, spellings: &mut Vec<(String, usize)>| match spellings
        .iter_mut()
        .find(|(s, _)| s == name)
    {
        Some((_, count)) => *count += 1,
        None => spellings.push((name.to_string(), 1)),
    };
    for track in tracks {
        for name in artists_of_track(track) {
            found.entry(fold_case(&name)).or_default().0.tracks += 1;
        }
        for name in &track.artists {
            if let Some((_, spellings)) = found.get_mut(&fold_case(name)) {
                spelled(name, spellings);
            }
        }
    }
    for album in albums {
        for name in artists_of_album(album, tracks) {
            let (artist, spellings) = found.entry(fold_case(&name)).or_default();
            match is_single(album, tracks) {
                true => artist.singles += 1,
                false => artist.albums += 1,
            }
            if name == album.artist.trim() {
                spelled(&album.artist, spellings);
            }
        }
    }
    let keys = artist_keys(albums);
    let mut artists: Vec<(String, ListedArtist)> = (found.into_iter())
        .map(|(folded, (artist, spellings))| {
            let most = spellings.iter().map(|(_, count)| *count).max();
            let name = spellings
                .into_iter()
                .find(|(_, count)| Some(*count) == most);
            let name = name.map(|(name, _)| name.trim().to_string());
            let name = name.unwrap_or_default();
            (folded, ListedArtist { name, ..artist })
        })
        .collect();
    artists.sort_by_cached_key(|(folded, artist)| {
        let key = keys.get(folded).cloned();
        (
            key.unwrap_or_else(|| sort_key(&artist.name)),
            folded.clone(),
        )
    });
    artists.into_iter().map(|(_, artist)| artist).collect()
}

/// What stands under an artist's name: "12 albums, 3 singles and EPs", or "2 tracks" for one
/// who is only on others' albums.
pub fn artist_size(artist: &ListedArtist) -> String {
    let own = counts(&[
        (artist.albums, "album", "albums"),
        (artist.singles, "single or EP", "singles and EPs"),
    ]);
    match own.is_empty() {
        true => counts(&[(artist.tracks, "track", "tracks")]),
        false => own,
    }
}

/// The artists a track's tag names who have a page, each once.
pub fn artists_of_track(track: &Track) -> Vec<String> {
    with_page(track.artists.iter().map(String::as_str))
}

/// Whose own album it is: its artist's, or, when that is several names joined for lack of an
/// album artist tag, each one's.
pub fn artists_of_album(album: &Album, tracks: &[Track]) -> Vec<String> {
    if album.compilation {
        return Vec::new();
    }
    let single = (!is_joined(album, tracks)).then_some(album.artist.as_str());
    let shared = (album.tracks.iter())
        .map(|&t| &tracks[t])
        .filter(|track| {
            track.artists.len() > 1
                && trimmed(&track.album_artist).is_none()
                && fold_case(&artist_text(track)) == fold_case(&album.artist)
        })
        .flat_map(|track| track.artists.iter().map(String::as_str));
    with_page(single.into_iter().chain(shared))
}

/// The names without the placeholders, each once.
fn with_page<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = Vec::new();
    names
        .filter(|name| {
            let folded = fold_case(name);
            let new = !is_placeholder(&folded) && !seen.contains(&folded);
            seen.push(folded);
            new
        })
        .map(|name| name.trim().to_string())
        .collect()
}

fn is_placeholder(folded: &str) -> bool {
    folded.is_empty()
        || [VARIOUS_ARTISTS, UNKNOWN_ARTIST]
            .iter()
            .any(|name| fold_case(name) == folded)
}

/// The page of the artist with this name, if there is one.
pub fn artist(albums: &[Album], tracks: &[Track], name: &str, sort: ArtistSort) -> Option<Artist> {
    let wanted = fold_case(name);
    if is_placeholder(&wanted) {
        return None;
    }
    let by_artist = |t: usize| tracks[t].artists.iter().any(|a| fold_case(a) == wanted);
    let mut page = Artist::default();
    let mut spellings = Vec::new();
    for (i, album) in albums.iter().enumerate() {
        let own = artists_of_album(album, tracks);
        if let Some(name) = own.iter().find(|name| fold_case(name) == wanted) {
            if *name == album.artist.trim() {
                spellings.push(album.artist.clone());
            }
            match is_single(album, tracks) {
                true => page.singles.push(i),
                false => page.albums.push(i),
            }
        } else if album.tracks.iter().any(|&t| by_artist(t)) {
            page.appears_on.push(i);
        }
    }
    for section in [&mut page.albums, &mut page.singles, &mut page.appears_on] {
        section.sort_by_cached_key(|&i| {
            let album = &albums[i];
            let year = match (sort, album.year) {
                (ArtistSort::Title, _) => (false, 0),
                (_, None) => (true, 0),
                (ArtistSort::Newest, Some(year)) => (false, -i64::from(year)),
                (ArtistSort::Oldest, Some(year)) => (false, i64::from(year)),
            };
            (year, title_key(&album.title), i)
        });
    }
    for &i in page.albums.iter().chain(&page.singles) {
        page.tracks.extend(&albums[i].tracks);
    }
    for &i in &page.appears_on {
        let theirs = albums[i].tracks.iter().filter(|&&t| by_artist(t));
        page.tracks.extend(theirs);
    }
    // In the track list's order, so that a tie is not settled by how the page is sorted.
    let mut numbers = page.tracks.clone();
    numbers.sort();
    let tagged = numbers.iter().flat_map(|&t| &tracks[t].artists);
    spellings.splice(0..0, tagged.filter(|a| fold_case(a) == wanted).cloned());
    if page.tracks.is_empty() {
        return None;
    }
    page.name = most_common(&spellings).trim().to_string();
    Some(page)
}

/// Whether the album's artist is not a name but several joined, for want of an album artist tag.
fn is_joined(album: &Album, tracks: &[Track]) -> bool {
    album.tracks.iter().all(|&t| {
        let track = &tracks[t];
        track.artists.len() > 1 && trimmed(&track.album_artist).is_none()
    })
}

/// Whether most of the tracks that have a release type tag say single or EP.
fn is_single(album: &Album, tracks: &[Track]) -> bool {
    let types = (album.tracks.iter()).filter_map(|&t| tracks[t].release_type.as_deref());
    let (single, other): (Vec<&str>, Vec<&str>) = types.partition(|t| {
        t.split(';')
            .any(|kind| matches!(kind.trim(), "single" | "ep"))
    });
    single.len() > other.len()
}

/// "12 albums, 3 singles and EPs, 148 tracks", without the parts that are none.
pub fn artist_totals(artist: &Artist) -> String {
    counts(&[
        (artist.albums.len(), "album", "albums"),
        (artist.singles.len(), "single or EP", "singles and EPs"),
        (artist.tracks.len(), "track", "tracks"),
    ])
}

fn counts(parts: &[(usize, &str, &str)]) -> String {
    (parts.iter())
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many)| format!("{n} {}", if *n == 1 { one } else { many }))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The artist's most played tracks, from the counts of a Plays counted event.
pub fn top_tracks(artist: &Artist, counts: &[(usize, usize)]) -> Vec<usize> {
    let theirs: HashSet<usize> = artist.tracks.iter().copied().collect();
    (counts.iter())
        .map(|&(track, _)| track)
        .filter(|track| theirs.contains(track))
        .take(TOP_TRACKS)
        .collect()
}

/// What Play plays: the top tracks as shown and then the rest shuffled, or, `in_order`, the
/// sections as they are sorted. With `from`, one of the top tracks, also the place to start at.
pub fn artist_play_list(
    artist: &Artist,
    top: &[usize],
    in_order: bool,
    from: Option<usize>,
) -> (Vec<usize>, usize) {
    let first: Vec<usize> = match in_order {
        true => from.into_iter().collect(),
        false => top.to_vec(),
    };
    let mut rest: Vec<usize> = (artist.tracks.iter().copied())
        .filter(|t| !first.contains(t))
        .collect();
    if !in_order {
        fastrand::shuffle(&mut rest);
    }
    let list = [first, rest].concat();
    let start = from.and_then(|from| list.iter().position(|&t| t == from));
    (list, start.unwrap_or(0))
}

/// The artist's own photo file, looked for on disk.
pub fn artist_photo(
    artist: &Artist,
    albums: &[Album],
    tracks: &[Track],
    music_folders: &[PathBuf],
) -> Option<PathBuf> {
    let wanted = fold_case(&artist.name);
    let own: HashSet<usize> = (artist.albums.iter().chain(&artist.singles))
        .filter(|&&i| fold_case(&albums[i].artist) == wanted)
        .flat_map(|&i| albums[i].tracks.iter().copied())
        .collect();
    let others: Vec<&Path> = (tracks.iter().enumerate())
        .filter(|(t, _)| !own.contains(t))
        .map(|(_, track)| track.path.as_path())
        .collect();
    let mut folders: Vec<&Path> = Vec::new();
    for &t in &own {
        for folder in tracks[t].path.ancestors().skip(1) {
            let inside = music_folders.iter().any(|m| folder.starts_with(m));
            if !inside || folders.contains(&folder) || others.iter().any(|p| p.starts_with(folder))
            {
                break;
            }
            folders.push(folder);
        }
    }
    folders.sort_by_key(|f| (f.components().count(), *f));
    folders.into_iter().find_map(photo_in)
}

fn photo_in(folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let stem = path.file_stem().and_then(|s| s.to_str());
            stem.is_some_and(|s| s.eq_ignore_ascii_case("artist"))
        })
        .filter_map(|path| {
            let extension = path.extension()?.to_str()?.to_ascii_lowercase();
            let rank = PHOTO_EXTENSIONS.iter().position(|e| *e == extension)?;
            Some((rank, path))
        })
        .min()
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_most_ten_top_tracks() {
        let artist = Artist {
            tracks: (0..20).collect(),
            ..Artist::default()
        };
        let counts: Vec<(usize, usize)> = (0..15).map(|t| (t, 15 - t)).collect();
        assert_eq!(top_tracks(&artist, &counts), Vec::from_iter(0..10));
    }
}
