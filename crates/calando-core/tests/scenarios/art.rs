use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use calando_core::albums::{self, Album};
use calando_core::control::Event;
use cucumber::{given, then, when};

use crate::grouping::{spec, spec_case, spec_cases};
use crate::world::*;

/// The generator's art colours (tools/make-test-library.py), as RGB.
const ART_COLOURS: &[(&str, [u8; 3])] = &[
    ("black", [0x00, 0x00, 0x00]),
    ("blue", [0x00, 0x00, 0xff]),
    ("green", [0x00, 0xa0, 0x00]),
    ("grey", [0x80, 0x80, 0x80]),
    ("navy", [0x00, 0x00, 0x80]),
    ("orange", [0xff, 0x80, 0x00]),
    ("pink", [0xff, 0x80, 0xc0]),
    ("purple", [0x80, 0x00, 0x80]),
    ("red", [0xff, 0x00, 0x00]),
    ("teal", [0x00, 0x80, 0x80]),
    ("white", [0xff, 0xff, 0xff]),
    ("yellow", [0xff, 0xff, 0x00]),
];
/// JPEG shifts colours a little; the test colours are much further apart than this.
const COLOUR_TOLERANCE: i32 = 24;

fn blake3_hex(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

impl Calando {
    pub(crate) fn art_folder(&self) -> PathBuf {
        self.home.path("~/.cache/calando/art")
    }

    /// The art folder's file names, sorted; none when the folder is missing.
    pub(crate) fn art_files(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.art_folder()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    pub(crate) fn current_albums(&self) -> Vec<Album> {
        albums::group(&self.core.as_ref().expect("the core was started").tracks)
    }

    /// The one album with this title, and with this artist when one is given.
    pub(crate) fn album_named(&self, title: &str, artist: Option<&str>) -> Album {
        let found: Vec<Album> = self
            .current_albums()
            .into_iter()
            .filter(|a| a.title == title && artist.is_none_or(|artist| a.artist == artist))
            .collect();
        assert_eq!(found.len(), 1, "albums called {title:?} by {artist:?}");
        found.into_iter().next().expect("one album")
    }

    pub(crate) fn thumbnails_by_album(&self) -> HashMap<String, String> {
        let Some(core) = &self.core else {
            return HashMap::new();
        };
        albums::group(&core.tracks)
            .into_iter()
            .filter_map(|a| Some((a.title, thumbnail_name(&a.art?.hash))))
            .collect()
    }

    /// Checks the album's art: "none", or a thumbnail in the art folder of that colour.
    fn assert_art(&self, album: &Album, colour: &str) {
        let label = format!("{} by {}", album.title, album.artist);
        if colour == "none" {
            assert_eq!(album.art, None, "{label} has no art");
            return;
        }
        let art = album
            .art
            .as_ref()
            .unwrap_or_else(|| panic!("{label} has no art, but the spec says {colour}"));
        let path = self.art_folder().join(thumbnail_name(&art.hash));
        let thumbnail = image::open(&path)
            .unwrap_or_else(|e| panic!("{label}: thumbnail {}: {e}", path.display()))
            .to_rgb8();
        let middle = thumbnail
            .get_pixel(thumbnail.width() / 2, thumbnail.height() / 2)
            .0;
        let want = ART_COLOURS
            .iter()
            .find(|(name, _)| *name == colour)
            .unwrap_or_else(|| panic!("unknown colour {colour:?}"))
            .1;
        let near = middle
            .iter()
            .zip(want)
            .all(|(&got, want)| (i32::from(got) - i32::from(want)).abs() <= COLOUR_TOLERANCE);
        assert!(
            near,
            "{label}: middle pixel {middle:?}, {colour} is {want:?}"
        );
    }
}

fn thumbnail_name(hash: &str) -> String {
    format!("{hash}-160.jpg")
}

/// Each spec album of the case with its art colour.
fn spec_album_art(case: &toml::Table) -> Vec<(String, String, String)> {
    case.get("album")
        .and_then(|a| a.as_array())
        .map(|albums| {
            albums
                .iter()
                .map(|a| {
                    let text = |key: &str| a[key].as_str().expect(key).to_string();
                    (text("title"), text("artist"), text("art"))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[given("XDG_CACHE_HOME is not set")]
fn xdg_cache_not_set(world: &mut Calando) {
    world.xdg_cache_home = None;
}

#[given(expr = "XDG_CACHE_HOME is {string}")]
fn xdg_cache_is(world: &mut Calando, value: String) {
    let value = if value.starts_with('~') {
        world.home.path(&value).into_os_string()
    } else {
        OsString::from(value)
    };
    world.xdg_cache_home = Some(value);
}

#[then(expr = "the art folder is {string}")]
fn art_folder_is(world: &mut Calando, expected: String) {
    assert_eq!(world.art_dir, Some(world.home.path(&expected)));
}

#[then(expr = "each album of case {string} has the art written in messy-library.toml")]
fn case_album_art(world: &mut Calando, id: String) {
    let spec = spec();
    let expected = spec_album_art(spec_case(&spec, &id));
    assert!(!expected.is_empty(), "case {id:?} lists no albums");
    for (title, artist, colour) in expected {
        let album = world.album_named(&title, Some(&artist));
        world.assert_art(&album, &colour);
    }
}

#[then(
    expr = "every album the spec lists has the art it gives, and the art folder holds {int} files, one per different picture the spec uses"
)]
fn library_art(world: &mut Calando, files: usize) {
    let spec = spec();
    let expected: Vec<(String, String, String)> = spec_cases(&spec)
        .iter()
        .filter_map(|c| c.as_table())
        .flat_map(spec_album_art)
        .collect();
    assert_eq!(expected.len(), world.current_albums().len());
    for (title, artist, colour) in &expected {
        let album = world.album_named(title, Some(artist));
        world.assert_art(&album, colour);
    }
    assert_eq!(world.art_files().len(), files, "{:?}", world.art_files());
}

#[then(expr = "the album {string} has {word} art")]
fn album_has_art(world: &mut Calando, title: String, colour: String) {
    let album = world.album_named(&title, None);
    world.assert_art(&album, &colour);
}

#[when(expr = "{string} is replaced by a copy of {string} with a modification time {int} s later")]
fn replace_with_copy(world: &mut Calando, target: String, source: String, secs: u64) {
    let target = world.in_music_folder(&target);
    let modified = std::fs::metadata(&target)
        .and_then(|m| m.modified())
        .expect("modification time");
    std::fs::copy(world.in_music_folder(&source), &target).expect("copy file");
    let file = std::fs::File::options()
        .write(true)
        .open(&target)
        .expect("open file");
    file.set_modified(modified + Duration::from_secs(secs))
        .expect("set modification time");
}

#[then("its thumbnail has a different name from before")]
fn thumbnail_renamed(world: &mut Calando) {
    let now = world.thumbnails_by_album();
    let changed: Vec<&String> = now
        .iter()
        .filter(|(title, name)| {
            world
                .thumbnails_before
                .get(*title)
                .is_some_and(|b| b != *name)
        })
        .map(|(title, _)| title)
        .collect();
    assert_eq!(
        changed.len(),
        1,
        "albums whose thumbnail changed: {changed:?}"
    );
}

#[then("the thumbnail it had before is gone from the art folder")]
fn old_thumbnail_gone(world: &mut Calando) {
    let now = world.thumbnails_by_album();
    let files = world.art_files();
    let old: Vec<&String> = world
        .thumbnails_before
        .iter()
        .filter(|(title, name)| now.get(*title).is_some_and(|n| n != *name))
        .map(|(_, name)| name)
        .collect();
    assert_eq!(old.len(), 1, "albums whose thumbnail changed");
    assert!(!files.contains(old[0]), "{} is still there", old[0]);
}

#[when(expr = "the embedded art of {string} is replaced by the picture {string}")]
fn replace_embedded_art(world: &mut Calando, file: String, picture: String) {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::TagExt;
    let path = world.in_music_folder(&file);
    let data = std::fs::read(world.in_music_folder(&picture)).expect("read picture");
    let mut tagged = lofty::read_from_path(&path).expect("read tags");
    let tag = tagged.primary_tag_mut().expect("a primary tag");
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
    tag.push_picture(
        Picture::unchecked(data)
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    tag.save_to_path(&path, WriteOptions::default())
        .expect("save tags");
}

#[then(expr = "the art folder holds {int} file(s)")]
#[given(expr = "the art folder holds {int} file(s)")]
fn art_folder_holds(world: &mut Calando, count: usize) {
    let files = world.art_files();
    assert_eq!(files.len(), count, "{files:?}");
}

#[then(expr = "its name is the BLAKE3 hash of {string} followed by {string}")]
fn named_after_hash(world: &mut Calando, file: String, ending: String) {
    let bytes = std::fs::read(world.in_music_folder(&file)).expect("read file");
    assert_eq!(
        world.art_files(),
        vec![format!("{}{ending}", blake3_hex(&bytes))]
    );
}

#[then(expr = "it is a JPEG image {int} by {int} px")]
fn jpeg_of_size(world: &mut Calando, width: u32, height: u32) {
    let files = world.art_files();
    let path = world.art_folder().join(&files[0]);
    let bytes = std::fs::read(&path).expect("read thumbnail");
    assert_eq!(
        image::guess_format(&bytes).expect("an image format"),
        image::ImageFormat::Jpeg
    );
    let decoded = image::load_from_memory(&bytes).expect("decode thumbnail");
    assert_eq!((decoded.width(), decoded.height()), (width, height));
}

#[then(expr = "the albums {string} and {string} use the same thumbnail file")]
fn same_thumbnail(world: &mut Calando, a: String, b: String) {
    let (a, b) = (world.album_named(&a, None), world.album_named(&b, None));
    assert_same_thumbnail(world, &a, &b);
}

#[then(expr = "the albums {string} by {string} and {string} use the same thumbnail file")]
fn same_thumbnail_by(world: &mut Calando, a: String, artist: String, b: String) {
    let (a, b) = (
        world.album_named(&a, Some(&artist)),
        world.album_named(&b, None),
    );
    assert_same_thumbnail(world, &a, &b);
}

fn assert_same_thumbnail(world: &Calando, a: &Album, b: &Album) {
    let (a, b) = (
        a.art.as_ref().expect("first album has art"),
        b.art.as_ref().expect("second album has art"),
    );
    assert_ne!(a.source, b.source, "the art comes from two different files");
    assert_eq!(a.hash, b.hash);
    assert!(world.art_files().contains(&thumbnail_name(&a.hash)));
}

#[then(expr = "no file in the art folder is the thumbnail of {string}")]
fn not_the_thumbnail_of(world: &mut Calando, file: String) {
    let source = world
        .copied_from
        .clone()
        .expect("the music folder is a copy");
    let bytes = std::fs::read(source.join(file)).expect("read the original");
    let name = thumbnail_name(&blake3_hex(&bytes));
    assert!(!world.art_files().contains(&name), "{name} is still there");
}

#[given(expr = "a file {string} holding {string} is in the art folder")]
fn file_in_art_folder(world: &mut Calando, name: String, text: String) {
    let folder = world.art_folder();
    std::fs::create_dir_all(&folder).expect("create art folder");
    std::fs::write(folder.join(name), text).expect("write file");
}

#[then(expr = "{string} in the art folder still holds {string}")]
fn art_file_still_holds(world: &mut Calando, name: String, text: String) {
    let found = std::fs::read_to_string(world.art_folder().join(&name)).expect("read file");
    assert_eq!(found, text);
}

#[then(expr = "{string} is gone from the art folder")]
fn gone_from_art_folder(world: &mut Calando, name: String) {
    assert!(
        !world.art_folder().join(&name).exists(),
        "{name} is still there"
    );
}

#[when("the art folder is deleted")]
fn delete_art_folder(world: &mut Calando) {
    std::fs::remove_dir_all(world.art_folder()).expect("delete the art folder");
}

#[then(expr = "the art folder holds the same {int} file names as after the first scan")]
fn same_art_files(world: &mut Calando, count: usize) {
    assert_eq!(
        world.art_files_before.len(),
        count,
        "{:?}",
        world.art_files_before
    );
    assert_eq!(world.art_files(), world.art_files_before);
}

#[then(expr = "the scan finishes within {int} s")]
fn scan_finishes_within(world: &mut Calando, secs: u64) {
    // Scan finished comes before the thumbnails; the scan is over when they are made.
    let core = world.core();
    let made = core.wait_for(Duration::from_secs(secs), |e| {
        matches!(e, Event::ThumbnailsReady(_))
    });
    core.seen.push(made.expect("the scan made its thumbnails"));
}
