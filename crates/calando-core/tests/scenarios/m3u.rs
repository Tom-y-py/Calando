use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Duration;

use calando_core::control::{Command, Event, Imported};
use cucumber::gherkin::Step;
use cucumber::{given, then, when};

use crate::playlists::entries;
use crate::rescan::copy_tree;
use crate::world::*;

impl Calando {
    fn in_lists(&self, file: &str) -> PathBuf {
        let folder = self.home.path("~/Lists");
        std::fs::create_dir_all(&folder).expect("create Lists");
        folder.join(file)
    }

    fn list_file(&self, file: &str, place: &str) -> PathBuf {
        match place {
            " in the music folder" => {
                let path = self.in_music_folder(file);
                std::fs::create_dir_all(path.parent().expect("parent")).expect("create folder");
                path
            }
            "" | " in Lists" => self.in_lists(file),
            other => panic!("no place {other:?}"),
        }
    }

    /// A step's text, with MUSIC as the music folder's path.
    fn list_text(&self, step: &Step) -> String {
        let music = self.in_music_folder("");
        let music = music.to_str().expect("UTF-8").trim_end_matches('/');
        doc_string(step).replace("MUSIC", music)
    }

    fn import(&mut self, file: PathBuf, folder: Option<i64>) {
        let files = vec![file];
        self.edit(Command::ImportPlaylists { files, folder });
    }

    fn imported(&mut self) -> Imported {
        let last = self.core().seen.iter().rev().find_map(|e| match e {
            Event::PlaylistsImported { made, .. } => made.last().cloned(),
            _ => None,
        });
        last.expect("an import was reported")
    }

    fn rename_to(&self, from: &str, to: OsString) {
        let folder = self.in_music_folder("");
        std::fs::rename(folder.join(from), folder.join(to)).expect("rename");
    }
}

#[when(regex = r#"^I export "([^"]*)" as "([^"]*)"( in the music folder| in Lists)?$"#)]
fn export(world: &mut Calando, name: String, file: String, place: String) {
    let file = world.list_file(&file, &place);
    let playlist = world.id(&name);
    world.edit(Command::ExportPlaylist { playlist, file });
}

#[when(regex = r#"^I import "([^"]*)"( in the music folder| in Lists)?$"#)]
fn import(world: &mut Calando, file: String, place: String) {
    let file = world.list_file(&file, &place);
    world.import(file, None);
}

#[when(expr = "I import {string} with the text:")]
fn import_text(world: &mut Calando, step: &Step, file: String) {
    let path = world.in_lists(&file);
    std::fs::write(&path, world.list_text(step)).expect("write the list");
    world.import(path, None);
}

#[when(expr = "I import {string} into {string} with the text:")]
fn import_into(world: &mut Calando, step: &Step, file: String, folder: String) {
    let path = world.in_lists(&file);
    std::fs::write(&path, world.list_text(step)).expect("write the list");
    let folder = world.id(&folder);
    world.import(path, Some(folder));
}

#[when(regex = r#"^I import "([^"]*)" written as (.+), with the text:$"#)]
fn import_encoded(world: &mut Calando, step: &Step, file: String, encoding: String) {
    let text = world.list_text(step);
    let bytes = match encoding.as_str() {
        "UTF-8" => text.into_bytes(),
        "UTF-8 with a mark" => format!("\u{feff}{text}").into_bytes(),
        "UTF-8 with Windows line ends" => text.replace('\n', "\r\n").into_bytes(),
        "Windows-1252" => {
            let (bytes, _, failed) = encoding_rs::WINDOWS_1252.encode(&text);
            assert!(!failed && std::str::from_utf8(&bytes).is_err());
            bytes.into_owned()
        }
        other => panic!("no encoding {other:?}"),
    };
    let path = world.in_lists(&file);
    std::fs::write(&path, bytes).expect("write the list");
    world.import(path, None);
}

#[when(regex = r"^I import (a .+)$")]
fn import_bad(world: &mut Calando, what: String) {
    let path = world.in_lists("Bad.m3u");
    let write = |bytes: &[u8]| std::fs::write(&path, bytes).expect("write the list");
    match what.as_str() {
        "a file that does not exist" => {}
        "a folder" => std::fs::create_dir(&path).expect("create folder"),
        "a named pipe" => {
            let made = std::process::Command::new("mkfifo").arg(&path).status();
            assert!(made.expect("run mkfifo").success());
        }
        "a photo with the name of a list" => write(b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\n\0\n"),
        "a line longer than any path" => write("x".repeat(5000).as_bytes()),
        "a list of more than 10 MB" => write("/a.mp3\n".repeat(1_500_000).as_bytes()),
        "a list of 100,001 tracks" => write("/a.mp3\n".repeat(100_001).as_bytes()),
        other => panic!("no bad file {other:?}"),
    }
    world.import(path, None);
}

#[when("three files are imported, the second one bad")]
fn import_three(world: &mut Calando) {
    let files = ["One.m3u", "Bad.m3u", "Two.m3u"].map(|f| world.in_lists(f));
    for file in [&files[0], &files[2]] {
        std::fs::write(file, "03 LOUD.MP3").expect("write the list");
    }
    world.edit(Command::ImportPlaylists {
        files: files.to_vec(),
        folder: None,
    });
}

#[then(expr = "one report names {string} and {string} as imported, and {string} as failed")]
fn one_report(world: &mut Calando, one: String, two: String, failure: String) {
    let reports: Vec<_> = (world.core().seen.iter())
        .filter_map(|e| match e {
            Event::PlaylistsImported { made, failed } => Some((made.clone(), failed.clone())),
            _ => None,
        })
        .collect();
    let [(made, failed)] = &reports[..] else {
        panic!("one report: {reports:?}");
    };
    let names: Vec<&str> = made.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, [one, two]);
    assert_eq!(failed.len(), 1);
    assert!(failed[0].starts_with(&failure), "{failed:?}");
}

/// Copies every file of the music folder into a folder inside it, with a new date, and scans.
#[given(expr = "every track gets a copy in the folder {string}")]
#[when(expr = "every track gets a copy in the folder {string}")]
fn copy_all(world: &mut Calando, folder: String) {
    let to = world.in_music_folder(&folder);
    std::fs::create_dir_all(&to).expect("create folder");
    for entry in std::fs::read_dir(world.in_music_folder("")).expect("read folder") {
        let path = entry.expect("entry").path();
        if path.is_file() {
            std::fs::copy(&path, to.join(path.file_name().expect("a name"))).expect("copy");
        }
    }
    world.core().scan();
}

#[when(expr = "half a second later a copy of {string} is added as {string}")]
fn copy_later(world: &mut Calando, from: String, to: String) {
    std::thread::sleep(Duration::from_millis(500));
    world.playlists.noted_ms = now_ms();
    std::fs::copy(world.in_music_folder(&from), world.in_music_folder(&to)).expect("copy");
}

fn now_ms() -> i64 {
    let now = std::time::UNIX_EPOCH.elapsed().expect("after 1970");
    now.as_millis() as i64
}

#[then(expr = "{string} was first seen after that half second")]
fn seen_later(world: &mut Calando, file: String) {
    let path = world.in_music_folder(&file);
    let tracks = world.core().tracks.clone();
    let track = tracks.iter().find(|t| t.path == path).expect("the track");
    assert!(track.first_seen_ms >= Some(world.playlists.noted_ms));
}

#[then(expr = "{string} has the same files as {string}")]
fn same_files(world: &mut Calando, one: String, other: String) {
    let mut files = |name: &str| -> Vec<PathBuf> {
        let node = world.node(name);
        entries(&node).iter().map(|e| e.path.clone()).collect()
    };
    assert_eq!(files(&one), files(&other));
}

#[when(expr = "a web address is imported with {int} letters and {string}")]
fn import_long_address(world: &mut Calando, letters: usize, file: String) {
    let path = world.in_lists("Long.m3u");
    let address = format!("http://radio.example/{}", "x".repeat(letters));
    let track = world.in_music_folder(&file);
    let text = format!("{address}\n{}\n", track.display());
    std::fs::write(&path, text).expect("write the list");
    world.import(path, None);
}

#[when("the core is started on a new database and its scan is held after 1 file")]
fn first_scan_held(world: &mut Calando) {
    let database = world.database().path;
    std::fs::remove_file(&database).expect("delete the database");
    crate::rescan::hold_scan(world, 1);
    world.core().handle.send(Command::Scan);
    crate::rescan::scan_is_held(world);
}

#[then(regex = r#"^the file "([^"]*)"( in the music folder)? holds:$"#)]
fn file_holds(world: &mut Calando, step: &Step, file: String, place: String) {
    let path = world.list_file(&file, &place);
    let text = std::fs::read_to_string(path).expect("read the list");
    assert_eq!(text.trim_end(), world.list_text(step).trim_end());
}

#[then(expr = "the core reports {string} exported with {int} tracks")]
fn exported(world: &mut Calando, name: String, tracks: usize) {
    let last = world.core().seen.iter().rev().find_map(|e| match e {
        Event::PlaylistExported { name, tracks } => Some((name.clone(), *tracks)),
        _ => None,
    });
    assert_eq!(last, Some((name, tracks)));
}

#[then(expr = "the import found {int} of {int} tracks, with {int} web addresses")]
fn import_found(world: &mut Calando, found: usize, of: usize, addresses: usize) {
    let imported = world.imported();
    let now = (imported.found, imported.missing, imported.addresses);
    assert_eq!(now, (found, of - found, addresses));
    let named = world.node(&imported.name).id;
    assert_eq!(named, imported.id);
}

#[then(regex = r#"^track (\d+) of "([^"]*)" is by "([^"]*)" and (\d+) seconds long$"#)]
fn by_and_long(world: &mut Calando, number: usize, name: String, artist: String, seconds: u64) {
    let node = world.node(&name);
    let entry = &entries(&node)[number - 1];
    assert_eq!(entry.artists, [artist]);
    assert_eq!(entry.length, Duration::from_secs(seconds));
}

#[then(expr = "the library holds {int} tracks")]
fn library_holds(world: &mut Calando, count: usize) {
    assert_eq!(world.core().tracks.len(), count);
}

#[when(regex = r#"^"([^"]*)" gets the name (.+)$"#)]
fn gets_name(world: &mut Calando, from: String, to: String) {
    world.rename_to(&from, to.replace('·', " ").into());
}

#[when(expr = "{string} gets a name with a line break")]
fn gets_line_break(world: &mut Calando, from: String) {
    world.rename_to(&from, "Loud\n#2.mp3".into());
}

#[when(expr = "{string} gets a name that is not UTF-8")]
fn gets_old_name(world: &mut Calando, from: String) {
    world.rename_to(&from, OsString::from_vec(b"Caf\xe9 %41.mp3".to_vec()));
}

/// So that an import can find the first track by its path only.
#[when("another track gets the same file name")]
fn same_file_name(world: &mut Calando) {
    let core = world.core();
    let loud = core.tracks[core.number("Loud")].path.clone();
    let other = core.tracks[core.number("Neon Rain")].path.clone();
    let copies = world.in_music_folder("Copies");
    std::fs::create_dir_all(&copies).expect("create folder");
    std::fs::rename(other, copies.join(loud.file_name().expect("a name"))).expect("rename");
    world.core().scan();
}

#[given(expr = "a copy of {string} is in the folder {string}")]
fn copy_in(world: &mut Calando, file: String, folder: String) {
    let folder = world.in_music_folder(&folder);
    std::fs::create_dir_all(&folder).expect("create folder");
    std::fs::copy(world.in_music_folder(&file), folder.join(&file)).expect("copy");
}

#[given(expr = "a real track {string} is in the folder \"Lists\"")]
fn track_outside(world: &mut Calando, file: String) {
    let to = world.in_lists(&file);
    std::fs::copy(world.in_music_folder("03 LOUD.MP3"), to).expect("copy");
}

#[when("the core is restarted on the same music folder with a new database")]
fn restart_new_database(world: &mut Calando) {
    let database = world.database().path;
    world.restart_core_with(|_| std::fs::remove_file(database).expect("delete the database"));
    world.core().scan();
}

#[when("the core is restarted on a copy of the music folder with a new database")]
fn restart_on_copy(world: &mut Calando) {
    let (music, copy) = (world.in_music_folder(""), world.home.path("~/Phone/Music"));
    copy_tree(&music, &copy);
    std::fs::rename(&music, world.home.path("~/Gone")).expect("rename");
    world.music_folder = Some(copy.clone());
    let database = world.database().path;
    world.restart_core_with(|r| {
        std::fs::remove_file(database).expect("delete the database");
        r.folders = vec![copy];
    });
    world.core().scan();
}
