use std::path::PathBuf;

use calando_core::scan::{self, Library};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::world::*;

impl Calando {
    pub(crate) fn library(&self) -> &Library {
        self.library
            .as_ref()
            .expect("the music folders were scanned")
    }

    /// A path as written in the scenarios: relative to the music folder.
    pub(crate) fn relative(&self, path: &std::path::Path) -> String {
        let folder = self.music_folder.as_ref().expect("music folder set");
        path.strip_prefix(folder)
            .expect("path inside the music folder")
            .to_string_lossy()
            .into_owned()
    }

    fn track(&self, file: &str) -> &scan::Track {
        let folder = self.music_folder.as_ref().expect("music folder set");
        let path = folder.join(file);
        self.library()
            .tracks
            .iter()
            .find(|t| t.path == path)
            .unwrap_or_else(|| panic!("no track {file}"))
    }
}

/// Table rows below the header, each as (header, cell) pairs.
pub(crate) fn table_rows(step: &Step) -> Vec<Vec<(String, String)>> {
    let table = step.table.as_ref().expect("step has a table");
    let header = &table.rows[0];
    table.rows[1..]
        .iter()
        .map(|row| header.iter().cloned().zip(row.iter().cloned()).collect())
        .collect()
}

pub(crate) fn cell<'a>(row: &'a [(String, String)], column: &str) -> &'a str {
    &row.iter()
        .find(|(h, _)| h == column)
        .expect("column exists")
        .1
}

#[given("the messy test library is the only music folder")]
pub(crate) fn messy_library(world: &mut Calando) {
    let folder = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../test-data/messy"
    ));
    assert!(
        folder.is_dir(),
        "test-data/messy/ is missing: run python3 tools/make-test-library.py --messy"
    );
    world.music_folder = Some(folder.canonicalize().expect("canonical path"));
}

#[when("Calando scans the music folders")]
fn scan_folders(world: &mut Calando) {
    let folder = world.music_folder.clone().expect("music folder set");
    world.library = Some(scan::scan(&[folder], |_| {}));
}

#[then(expr = "it finds {int} tracks and {int} failed files")]
fn finds_counts(world: &mut Calando, tracks: usize, failed: usize) {
    let library = world.library();
    assert_eq!(
        (library.tracks.len(), library.failed.len()),
        (tracks, failed),
        "failed: {:?}",
        library.failed
    );
}

#[then("these files are tracks:")]
fn files_are_tracks(world: &mut Calando, step: &Step) {
    for row in table_rows(step) {
        world.track(cell(&row, "file"));
    }
}

#[then("these files are neither tracks nor failed:")]
fn files_skipped(world: &mut Calando, step: &Step) {
    let found: Vec<String> = world
        .library()
        .tracks
        .iter()
        .map(|t| world.relative(&t.path))
        .chain(
            world
                .library()
                .failed
                .iter()
                .map(|f| world.relative(&f.path)),
        )
        .collect();
    for row in table_rows(step) {
        let file = cell(&row, "file");
        assert!(!found.iter().any(|f| f == file), "{file} was picked up");
    }
}

#[then(expr = "no file is found through {string}")]
fn nothing_through(world: &mut Calando, link: String) {
    let library = world.library();
    let paths = library
        .tracks
        .iter()
        .map(|t| &t.path)
        .chain(library.failed.iter().map(|f| &f.path));
    for path in paths {
        assert!(
            !world.relative(path).starts_with(&link),
            "{} found through the link",
            path.display()
        );
    }
}

#[then("the failed files are:")]
fn failed_files(world: &mut Calando, step: &Step) {
    let mut got: Vec<(String, String)> = world
        .library()
        .failed
        .iter()
        .map(|f| (world.relative(&f.path), f.reason.clone()))
        .collect();
    got.sort();
    let want: Vec<(String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "file").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}

#[then("these tracks read:")]
fn tracks_read(world: &mut Calando, step: &Step) {
    for row in table_rows(step) {
        let file = cell(&row, "file");
        let track = world.track(file);
        for (column, want) in &row {
            let got = match column.as_str() {
                "file" => continue,
                "title" => track.title.clone(),
                "artist" => track.artists.join(", "),
                "album" => track.album.clone().unwrap_or_default(),
                "number" => track.number.map(|n| n.to_string()).unwrap_or_default(),
                "length" => format!("{} s", track.length.as_secs_f64().round()),
                other => panic!("unknown column {other}"),
            };
            assert_eq!(&got, want, "{column} of {file}");
        }
    }
}

#[then("the tag problems are:")]
fn tag_problems(world: &mut Calando, step: &Step) {
    let mut got: Vec<(String, String)> = world
        .library()
        .problems
        .iter()
        .map(|p| (world.relative(&p.folder), p.reason.clone()))
        .collect();
    got.sort();
    let want: Vec<(String, String)> = table_rows(step)
        .iter()
        .map(|row| {
            (
                cell(row, "folder").to_string(),
                cell(row, "reason").to_string(),
            )
        })
        .collect();
    assert_eq!(got, want);
}
