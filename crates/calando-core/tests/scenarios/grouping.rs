use calando_core::Track;
use calando_core::albums::{self, Album};
use cucumber::{then, when};

use crate::world::*;

/// An album as the spec writes it: title, artist, compilation, per track (disc, number,
/// title, artist) with no disc or number for unnumbered tracks, and its year.
type AlbumShape = (
    String,
    String,
    bool,
    Vec<(Option<i64>, Option<i64>, String, String)>,
    Option<i64>,
);

pub(crate) fn spec() -> toml::Table {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/messy-library.toml");
    std::fs::read_to_string(path)
        .expect("read messy-library.toml")
        .parse()
        .expect("messy-library.toml parses")
}

pub(crate) fn spec_cases(spec: &toml::Table) -> &Vec<toml::Value> {
    spec["case"].as_array().expect("[[case]] entries")
}

pub(crate) fn spec_case<'a>(spec: &'a toml::Table, id: &str) -> &'a toml::Table {
    let found: Vec<&toml::Table> = spec_cases(spec)
        .iter()
        .filter_map(|c| c.as_table())
        .filter(|c| c.get("id").and_then(|v| v.as_str()) == Some(id))
        .collect();
    assert_eq!(found.len(), 1, "case {id:?} in messy-library.toml");
    found[0]
}

fn spec_albums(case: &toml::Table) -> Vec<AlbumShape> {
    let text = |t: &toml::Table, key: &str| t[key].as_str().expect(key).to_string();
    let Some(albums) = case.get("album").and_then(|a| a.as_array()) else {
        return Vec::new();
    };
    albums
        .iter()
        .map(|a| {
            let a = a.as_table().expect("album table");
            let tracks = a["tracks"]
                .as_array()
                .expect("tracks")
                .iter()
                .map(|t| {
                    let t = t.as_table().expect("track table");
                    (
                        t.get("disc").and_then(|v| v.as_integer()),
                        t.get("n").and_then(|v| v.as_integer()),
                        text(t, "title"),
                        text(t, "artist"),
                    )
                })
                .collect();
            let compilation = a
                .get("compilation")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let year = a.get("year").and_then(|v| v.as_integer());
            (
                text(a, "title"),
                text(a, "artist"),
                compilation,
                tracks,
                year,
            )
        })
        .collect()
}

impl Calando {
    fn albums(&self) -> &[Album] {
        self.albums.as_deref().expect("the tracks were grouped")
    }

    fn album_shapes(&self) -> Vec<AlbumShape> {
        let tracks = &self.library().tracks;
        self.albums()
            .iter()
            .map(|album| {
                let rows = album
                    .tracks
                    .iter()
                    .map(|&n| {
                        let t = &tracks[n];
                        let number = t.number.map(i64::from);
                        let disc = number.map(|_| i64::from(t.disc.unwrap_or(1)));
                        (disc, number, t.title.clone(), albums::artist_text(t))
                    })
                    .collect();
                (
                    album.title.clone(),
                    album.artist.clone(),
                    album.compilation,
                    rows,
                    album.year.map(i64::from),
                )
            })
            .collect()
    }
}

#[when("Calando groups the tracks into albums")]
fn group_albums(world: &mut Calando) {
    world.albums = Some(albums::group(&world.library().tracks));
}

#[then(expr = "the albums of case {string} come out as written in messy-library.toml")]
fn case_albums(world: &mut Calando, id: String) {
    let spec = spec();
    let expected = spec_albums(spec_case(&spec, &id));
    assert!(!expected.is_empty(), "case {id:?} lists no albums");
    let actual = world.album_shapes();
    for album in &expected {
        let matches = actual.iter().filter(|a| *a == album).count();
        assert_eq!(
            matches,
            1,
            "spec album {album:?}\nalbums with that title: {:?}",
            actual.iter().filter(|a| a.0 == album.0).collect::<Vec<_>>()
        );
    }
}

#[then(
    "each track_artists entry's title names exactly one track of its case, listed under exactly those artists"
)]
fn track_artists_hold(world: &mut Calando) {
    let spec = spec();
    let mut checked = 0;
    for case in spec_cases(&spec).iter().filter_map(|c| c.as_table()) {
        let Some(entries) = case.get("track_artists").and_then(|v| v.as_array()) else {
            continue;
        };
        let files: Vec<&str> = case["file"]
            .as_array()
            .expect("case files")
            .iter()
            .filter_map(|f| f.get("path").and_then(|p| p.as_str()))
            .collect();
        for entry in entries {
            let title = entry["title"].as_str().expect("title");
            let listed: Vec<&str> = entry["listed_under"]
                .as_array()
                .expect("listed_under")
                .iter()
                .map(|v| v.as_str().expect("artist"))
                .collect();
            let found: Vec<&Track> = world
                .library()
                .tracks
                .iter()
                .filter(|t| t.title == title && files.contains(&world.relative(&t.path).as_str()))
                .collect();
            assert_eq!(found.len(), 1, "tracks called {title:?} in its case");
            assert_eq!(found[0].artists, listed, "{title}");
            checked += 1;
        }
    }
    assert!(checked > 0, "no track_artists entries found");
}

#[then(expr = "there are {int} albums holding {int} tracks, as the spec's library section says")]
fn album_totals(world: &mut Calando, albums: usize, tracks: usize) {
    let spec = spec();
    let library = spec["library"].as_table().expect("[library]");
    assert_eq!(library["albums"].as_integer(), Some(albums as i64));
    assert_eq!(library["tracks"].as_integer(), Some(tracks as i64));
    assert_eq!(world.albums().len(), albums);
    let held: usize = world.albums().iter().map(|a| a.tracks.len()).sum();
    assert_eq!(held, tracks);
}

#[then("every album the spec lists comes out exactly once, and no other album comes out")]
fn albums_exactly_the_spec(world: &mut Calando) {
    let spec = spec();
    let expected: Vec<AlbumShape> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table())
        .flat_map(spec_albums)
        .collect();
    let mut actual = world.album_shapes();
    for album in &expected {
        let at = actual.iter().position(|a| a == album);
        let at = at.unwrap_or_else(|| panic!("spec album did not come out: {album:?}"));
        actual.remove(at);
    }
    assert!(actual.is_empty(), "albums not in the spec: {actual:?}");
}

#[then("the album artists in sort order are the spec's artist_order")]
fn artist_order(world: &mut Calando) {
    let spec = spec();
    let expected: Vec<&str> = spec["library"]["artist_order"]
        .as_array()
        .expect("artist_order")
        .iter()
        .map(|v| v.as_str().expect("artist"))
        .collect();
    assert_eq!(albums::album_artists(world.albums()), expected);
}
