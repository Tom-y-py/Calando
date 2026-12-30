use std::time::Duration;

use calando_core::control::{
    self, Album, Command, Event, HomePage, Kind, Node, QueuePart, QuickTile, RecentPlays, Start,
    most_played_albums, quick_tiles, recent_albums,
};
use cucumber::{given, then, when};

use crate::history::{counted, settle, span_named, titles};
use crate::playlists::entries;
use crate::world::*;

#[derive(Debug, Default)]
pub(crate) struct HomeTest {
    /// The titles of the albums played, in order.
    heard: Vec<String>,
}

fn hear(world: &mut Calando) {
    let heard = Duration::from_secs(300);
    world.core().handle.send(Command::PretendHeard(heard));
}

fn play(world: &mut Calando, node: &Node, tracks: Vec<usize>) {
    world.core().handle.send(Command::PlayPlaylist {
        id: node.id,
        name: node.name.clone(),
        tracks,
        start: Start::Whole,
    });
}

#[when(expr = "I play the playlist {string}")]
fn play_playlist(world: &mut Calando, name: String) {
    let node = world.node(&name);
    let tracks = entries(&node).iter().filter_map(|e| e.track).collect();
    play(world, &node, tracks);
}

#[when(expr = "I play {string} as all of the folder {string}")]
fn play_folder(world: &mut Calando, track: String, folder: String) {
    let node = world.node(&folder);
    assert_eq!(node.kind, Kind::Folder);
    let tracks = vec![world.core().number(&track)];
    play(world, &node, tracks);
}

#[when(expr = "I play {string} as the artist {string}")]
fn play_artist(world: &mut Calando, track: String, name: String) {
    let tracks = vec![world.core().number(&track)];
    world.core().handle.send(Command::PlayArtist {
        name,
        tracks,
        start: Start::Whole,
    });
}

#[when(expr = "I play and hear {int} different albums")]
fn hear_albums(world: &mut Calando, count: usize) {
    let albums = albums(world);
    for album in &albums[..count] {
        world.core().handle.send(Command::PlayAlbum {
            name: album.title.clone(),
            tracks: album.tracks.clone(),
            start: Start::Whole,
        });
        hear(world);
        world.home_page.heard.push(album.title.clone());
    }
}

#[when(expr = "I send Jump to track {int} of \"Next from\"")]
fn jump(world: &mut Calando, track: usize) {
    let jump = Command::JumpTo(QueuePart::NextFrom, track - 1);
    world.core().handle.send(jump);
}

fn albums(world: &mut Calando) -> Vec<Album> {
    // After a restart the track list may not have come yet.
    settle(world);
    control::albums(&world.core().tracks)
}

fn recent(world: &mut Calando) -> RecentPlays {
    world.core().handle.send(Command::FindRecentPlays);
    let found = world.core().wait_for(Duration::from_secs(10), |e| {
        matches!(e, Event::RecentPlaysFound(_))
    });
    let Some(Event::RecentPlaysFound(recent)) = found else {
        panic!("no Recent plays found event");
    };
    (*recent).clone()
}

/// Such as `the album "Low Tide"`.
fn tiles(world: &mut Calando) -> Vec<String> {
    let albums = albums(world);
    let recent = recent(world);
    let nodes = world.core().playlists.clone();
    let name = |tile| match tile {
        QuickTile::Album(place) => format!("the album {:?}", albums[place].title),
        QuickTile::Playlist(id) => {
            let node = nodes.iter().find(|n| n.id == id).expect("a playlist");
            format!("the playlist {:?}", node.name)
        }
    };
    let tiles = quick_tiles(&albums, &nodes, &recent);
    tiles.into_iter().map(name).collect()
}

#[then(regex = r#"^the quick tiles are (the (?:album|playlist) ".+)$"#)]
fn tiles_are(world: &mut Calando, want: String) {
    assert_eq!(tiles(world).join(", "), want);
}

#[then("there are no quick tiles")]
fn no_tiles(world: &mut Calando) {
    assert_eq!(tiles(world), Vec::<String>::new());
}

#[then(expr = "the quick tiles are the last {int} of them")]
fn last_tiles(world: &mut Calando, count: usize) {
    let heard = world.home_page.heard.clone();
    let last = heard.iter().rev().take(count);
    let want: Vec<String> = last.map(|title| format!("the album {title:?}")).collect();
    assert_eq!(tiles(world), want);
}

fn names(albums: &[Album], places: Vec<usize>) -> Vec<String> {
    let title = |place: usize| albums[place].title.clone();
    places.into_iter().map(title).collect()
}

#[then(regex = r"^Recently played (?:shows (.+)|is empty)$")]
fn recently_played(world: &mut Calando, want: String) {
    let albums = albums(world);
    let recent = recent(world);
    assert_eq!(
        names(&albums, recent_albums(&albums, &recent)),
        titles(&want)
    );
}

#[then("1 album is in Recently played")]
fn one_recent(world: &mut Calando) {
    let albums = albums(world);
    let recent = recent(world);
    assert_eq!(recent_albums(&albums, &recent).len(), 1);
}

#[then(regex = r"^the most played albums of (this month|this year|all time) are (.+)$")]
fn most_played(world: &mut Calando, span: String, want: String) {
    let albums = albums(world);
    let counts = counted(world, span_named(&span));
    assert_eq!(
        names(&albums, most_played_albums(&albums, &counts)),
        titles(&want)
    );
}

#[then(expr = "{int} tracks have play counts for all time")]
fn tracks_counted(world: &mut Calando, want: usize) {
    settle(world);
    assert_eq!(counted(world, span_named("all time")).len(), want);
}

#[when("the core is restarted on its database as schema version 14 left it")]
fn restart_from_version_14(world: &mut Calando) {
    let path = world.database().path;
    world.restart_core_with(|_| {
        let db = rusqlite::Connection::open(&path).expect("open the database");
        db.execute_batch(
            "DROP TABLE home_page; ALTER TABLE queue_state DROP COLUMN from_origin;
             ALTER TABLE queue_state DROP COLUMN from_playlist;
             ALTER TABLE queue_state DROP COLUMN picked;
             ALTER TABLE plays DROP COLUMN origin; ALTER TABLE plays DROP COLUMN playlist;
             PRAGMA user_version = 14;",
        )
        .expect("take schema step 15 back");
    });
}

#[given(
    regex = r"^I choose for Home: albums over (this \w+|all time), tracks over (this \w+|all time)$"
)]
#[when(
    regex = r"^I choose for Home: albums over (this \w+|all time), tracks over (this \w+|all time)$"
)]
fn choose(world: &mut Calando, albums: String, tracks: String) {
    let page = HomePage {
        albums: span_named(&albums),
        tracks: span_named(&tracks),
    };
    world.core().handle.send(Command::SetHomePage(page));
}

#[then(
    regex = r"^Home counts albums over (this \w+|all time) and tracks over (this \w+|all time)$"
)]
fn home_counts(world: &mut Calando, albums: String, tracks: String) {
    // A library where nothing was chosen yet says nothing: the defaults hold.
    let event = world.core().wait_for(Duration::from_secs(3), |e| {
        matches!(e, Event::HomePageChanged(_))
    });
    let shown = match event {
        Some(Event::HomePageChanged(shown)) => shown,
        _ => HomePage::default(),
    };
    let want = HomePage {
        albums: span_named(&albums),
        tracks: span_named(&tracks),
    };
    assert_eq!(shown, want);
}
