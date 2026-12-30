//! What Home shows (docs/design.md section 3), made from the plays. The rules are in
//! tests/features/home.feature.

use std::collections::{HashMap, HashSet};

use crate::albums::Album;
use crate::history::{RecentPlays, Span, Started};
use crate::playlists::{Kind, Node};

const QUICK_TILES: usize = 6;

/// The time spans Home counts plays over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HomePage {
    pub albums: Span,
    pub tracks: Span,
}

/// Albums are places in the album list, playlists ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QuickTile {
    Album(usize),
    Playlist(i64),
}

/// The albums and playlists played last, the last first.
pub fn quick_tiles(albums: &[Album], nodes: &[Node], recent: &RecentPlays) -> Vec<QuickTile> {
    let album_of = albums_by_track(albums);
    let is_playlist = |id: i64| {
        (nodes.iter()).any(|node| node.id == id && matches!(node.kind, Kind::Playlist(_)))
    };
    let mut shown = HashSet::new();
    (recent.started.iter())
        .filter_map(|started| match *started {
            Started::AlbumOf(track) => album_of.get(&track).copied().map(QuickTile::Album),
            Started::Playlist(id) => is_playlist(id).then_some(QuickTile::Playlist(id)),
        })
        .filter(|&tile| shown.insert(tile))
        .take(QUICK_TILES)
        .collect()
}

/// The albums of the tracks that were chosen, the last played first.
pub fn recent_albums(albums: &[Album], recent: &RecentPlays) -> Vec<usize> {
    let album_of = albums_by_track(albums);
    let mut shown = HashSet::new();
    (recent.chosen.iter())
        .filter_map(|track| album_of.get(track).copied())
        .filter(|&album| shown.insert(album))
        .collect()
}

/// The albums that were played, by the plays of their tracks together, from the counts of a
/// Plays counted event. With as many, they come in the order of their most played tracks.
pub fn most_played_albums(albums: &[Album], counts: &[(usize, usize)]) -> Vec<usize> {
    let album_of = albums_by_track(albums);
    let mut plays: HashMap<usize, usize> = HashMap::new();
    let mut played = Vec::new();
    for (track, times) in counts {
        if let Some(&album) = album_of.get(track) {
            if !plays.contains_key(&album) {
                played.push(album);
            }
            *plays.entry(album).or_default() += times;
        }
    }
    played.sort_by_key(|album| std::cmp::Reverse(plays[album]));
    played
}

fn albums_by_track(albums: &[Album]) -> HashMap<usize, usize> {
    (albums.iter().enumerate())
        .flat_map(|(place, album)| album.tracks.iter().map(move |&track| (track, place)))
        .collect()
}
