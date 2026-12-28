use std::collections::HashMap;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::library::{path_bytes, path_from_bytes};
use crate::playlists::Entry;
use crate::scan::Track;

// An imported file is untrusted (docs/build-plan.md step 5.5): these keep a huge one out.
const MAX_BYTES: u64 = 10 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;
/// The longest path Linux takes; a longer line names no file.
const MAX_PATH: usize = 4096;
const MAX_NAME: usize = 500;

/// What a playlist file lists.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct List {
    pub entries: Vec<Listed>,
    /// Web addresses, which are skipped.
    pub addresses: usize,
}

/// One entry. Its paths are only ever compared with the library's: no file is opened because
/// a list names it.
#[derive(Debug, PartialEq)]
pub(crate) struct Listed {
    pub path: PathBuf,
    /// The line read as a Windows path, if it can be one.
    pub windows: Option<PathBuf>,
    /// From the info line; the file name when it has none.
    pub title: String,
    pub artist: Option<String>,
    pub length: Duration,
}

pub(crate) fn read(file: &Path) -> Result<List, String> {
    // Looked at before it is opened: opening a named pipe waits for a writer.
    let found = std::fs::metadata(file).map_err(|e| e.to_string())?;
    if !found.is_file() {
        return Err("it is not a file".to_string());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("it is larger than 10 MB".to_string());
    }
    parse(&bytes, file.parent().unwrap_or(Path::new("/")))
}

fn parse(bytes: &[u8], folder: &Path) -> Result<List, String> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(text).into(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(bytes).0,
    };
    if text.contains('\0') {
        return Err("it is not a playlist".to_string());
    }
    let mut list = List::default();
    let mut info = None;
    for line in text.split(['\r', '\n']) {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            info = Some(rest);
        } else if !line.trim().is_empty() && !line.starts_with('#') {
            match located(line, folder) {
                Some((path, _)) if path_bytes(&path).len() > MAX_PATH => {
                    return Err("it is not a playlist".to_string());
                }
                Some((path, windows)) => {
                    let listed = listed(path, windows, info.unwrap_or_default());
                    list.entries.push(listed);
                }
                None => list.addresses += 1,
            }
            info = None;
            if list.entries.len() > MAX_ENTRIES {
                return Err("it has more than 100,000 tracks".to_string());
            }
        }
    }
    Ok(list)
}

/// The path a line names, and the one it names on Windows. None for a web address.
fn located(line: &str, folder: &Path) -> Option<(PathBuf, Option<PathBuf>)> {
    if let Some((scheme, rest)) = line.split_once("://")
        && !scheme.is_empty()
        && (scheme.bytes()).all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    {
        if !scheme.eq_ignore_ascii_case("file") {
            return None;
        }
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        return Some((plain(&folder.join(path_from_bytes(decoded(path)))), None));
    }
    let windows = match line.as_bytes() {
        // "C:\Music": no folder here, so the path stays as it is, for a later export too.
        [drive, b':', b'\\' | b'/', ..] if drive.is_ascii_alphabetic() => {
            Some(PathBuf::from(line.replace('\\', "/")))
        }
        [b'/', ..] => None,
        _ if line.contains('\\') => Some(plain(&folder.join(line.replace('\\', "/")))),
        _ => None,
    };
    Some((plain(&folder.join(line)), windows))
}

/// "%20" back into the byte it stands for.
fn decoded(address: &str) -> Vec<u8> {
    let bytes = address.as_bytes();
    let digit = |i: usize| bytes.get(i).and_then(|&b| (b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], digit(i + 1), digit(i + 2)) {
            // A path holds no NUL byte.
            (b'%', Some(high), Some(low)) if high + low > 0 => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

/// The path without "." and "..", by its text alone.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// Reads "215,Nobody - Not here" for the row of an entry that matches nothing.
fn listed(path: PathBuf, windows: Option<PathBuf>, info: &str) -> Listed {
    let (seconds, name) = info.split_once(',').unwrap_or((info, ""));
    let digits = seconds.split(|c: char| !c.is_ascii_digit()).next();
    let length = digits.and_then(|d| d.parse::<u32>().ok()).unwrap_or(0);
    // Some programs put key="value" pairs, which can hold commas, before the name's comma.
    let name = match seconds.contains('"') {
        true => info.rsplit_once("\",").map_or("", |(_, name)| name),
        false => name,
    };
    let short = |text: &str| text.trim().chars().take(MAX_NAME).collect::<String>();
    let (artist, title) = match name.split_once(" - ") {
        Some((artist, title)) if !artist.trim().is_empty() => (Some(short(artist)), short(title)),
        _ => (None, short(name)),
    };
    let title = match title.is_empty() {
        true => {
            let stem = windows.as_ref().unwrap_or(&path).file_stem();
            short(&stem.unwrap_or_default().to_string_lossy())
        }
        false => title,
    };
    Listed {
        path,
        windows,
        title,
        artist,
        length: Duration::from_secs(length.into()),
    }
}

impl Listed {
    pub fn paths(&self) -> impl Iterator<Item = &PathBuf> {
        [Some(&self.path), self.windows.as_ref()]
            .into_iter()
            .flatten()
    }

    /// The path to keep when it stands for no file known.
    pub fn best_path(&self) -> &Path {
        self.windows.as_ref().unwrap_or(&self.path)
    }

    /// The first of its paths that `known` knows.
    pub fn at_path<T>(&self, known: impl FnMut(&PathBuf) -> Option<T>) -> Option<T> {
        self.paths().find_map(known)
    }
}

/// The library's tracks by file name, for names only one track has.
pub(crate) struct ByName<'a>(HashMap<&'a OsStr, Option<usize>>);

impl<'a> ByName<'a> {
    pub fn new(list: &'a [Track]) -> Self {
        let mut names = HashMap::new();
        for (n, track) in list.iter().enumerate() {
            if let Some(name) = track.path.file_name() {
                (names.entry(name))
                    .and_modify(|only| *only = None)
                    .or_insert(Some(n));
            }
        }
        Self(names)
    }

    pub fn track(&self, entry: &Listed) -> Option<usize> {
        entry.at_path(|path| self.0.get(path.file_name()?).copied().flatten())
    }
}

/// A playlist as extended M3U in UTF-8. Saved inside a music folder, it names that folder's
/// files relative to itself, so that the folder can be copied with its playlists.
pub(crate) fn text(entries: &[Entry], file: &Path, music_folders: &[PathBuf]) -> String {
    let folder = file.parent().unwrap_or(Path::new("/"));
    let home = (music_folders.iter())
        .filter(|music| folder.starts_with(music))
        .max_by_key(|music| music.components().count());
    let mut text = "#EXTM3U\n".to_string();
    for entry in entries {
        let artists = entry.artists.join(", ");
        let name = match artists.as_str() {
            "" => entry.title.clone(),
            artists => format!("{artists} - {}", entry.title),
        };
        let seconds = entry.length.as_secs_f64().round();
        let name = name.replace(['\r', '\n'], " ");
        let path = match home {
            Some(home) if entry.path.starts_with(home) => relative(&entry.path, folder),
            _ => entry.path.clone(),
        };
        let path = match path.to_str() {
            // Backslashes would be read as a Windows path.
            Some(line) if line.contains(['\r', '\n', '\\']) => address(&entry.path),
            // A comment otherwise.
            Some(line) if line.starts_with('#') => format!("./{line}"),
            Some(line) => line.to_string(),
            None => address(&entry.path),
        };
        text += &format!("#EXTINF:{seconds},{name}\n{path}\n");
    }
    text
}

fn relative(path: &Path, folder: &Path) -> PathBuf {
    let shared = (path.components().zip(folder.components()))
        .take_while(|(a, b)| a == b)
        .count();
    let up = folder
        .components()
        .skip(shared)
        .map(|_| Component::ParentDir);
    up.chain(path.components().skip(shared)).collect()
}

/// "file:///..." for a name that a line of text cannot hold as it is.
fn address(path: &Path) -> String {
    let mut out = "file://".to_string();
    for &byte in path_bytes(path) {
        match byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            true => out.push(byte as char),
            false => out += &format!("%{byte:02X}"),
        }
    }
    out
}
