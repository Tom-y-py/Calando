use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::albums::{self, fold_case, trimmed};
use crate::library::path_bytes;
use crate::playlists::{Kind, Node};
use crate::scan::{self, Failed, Track};

/// Rule 11 of the scanner spec: copies of one song may differ this much in length.
const SAME_LENGTH: Duration = Duration::from_secs(2);
const FILE_MISSING: &str = "File missing";
const NO_ART: &str = "No embedded art, no cover or folder image";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Failed,
    Tags,
    Art,
    Duplicates,
    Missing,
}

impl Group {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Group::Failed => "failed",
            Group::Tags => "tags",
            Group::Art => "art",
            Group::Duplicates => "duplicates",
            Group::Missing => "missing",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [
            Group::Failed,
            Group::Tags,
            Group::Art,
            Group::Duplicates,
            Group::Missing,
        ]
        .into_iter()
        .find(|g| g.name() == name)
    }
}

/// What a problem is about.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    File(PathBuf),
    Folder(PathBuf),
    /// `folder` is the folder of the album's first track, for "Open containing folder".
    Album {
        title: String,
        artist: String,
        folder: PathBuf,
    },
    /// Every copy, sorted by path.
    Copies {
        title: String,
        artist: String,
        files: Vec<PathBuf>,
    },
    /// A playlist's file that is gone, with what was last known of it.
    Missing {
        path: PathBuf,
        title: String,
        playlist: i64,
        /// The playlist's name.
        name: String,
        /// The playlist's entries of this file; it can hold a file more than once.
        entries: Vec<i64>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub group: Group,
    pub subject: Subject,
    pub reason: String,
    pub ignored: bool,
}

impl Problem {
    /// The path the list is sorted by.
    pub fn path(&self) -> &Path {
        match &self.subject {
            Subject::File(path) | Subject::Folder(path) | Subject::Missing { path, .. } => path,
            Subject::Album { folder, .. } => folder,
            Subject::Copies { files, .. } => &files[0],
        }
    }

    /// What an ignored problem is matched on: an album by its title and artist as grouping
    /// compares them, not by how they are spelled or where its files are, and a playlist by its id,
    /// which stays when it is renamed.
    pub(crate) fn key(&self) -> Key {
        let mut subject = Vec::new();
        match &self.subject {
            Subject::File(path) => {
                subject.extend(b"file\0");
                subject.extend(path_bytes(path));
            }
            Subject::Folder(path) => {
                subject.extend(b"folder\0");
                subject.extend(path_bytes(path));
            }
            Subject::Album { title, artist, .. } => {
                subject.extend(b"album\0");
                subject.extend(fold_case(title).as_bytes());
                subject.push(0);
                subject.extend(fold_case(artist).as_bytes());
            }
            Subject::Copies { files, .. } => {
                subject.extend(b"copies");
                for file in files {
                    subject.push(0);
                    subject.extend(path_bytes(file));
                }
            }
            Subject::Missing { path, playlist, .. } => {
                subject.extend(format!("missing\0{playlist}\0").as_bytes());
                subject.extend(path_bytes(path));
            }
        }
        Key {
            group: self.group,
            subject,
            reason: self.reason.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub group: Group,
    pub subject: Vec<u8>,
    pub reason: String,
}

/// What the scanner found that the track list cannot show again: these are stored with it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Found {
    pub failed: Vec<Failed>,
    pub failed_folders: Vec<Failed>,
    pub encodings: Vec<scan::Problem>,
}

/// The library's own problems, sorted by group and then by path, none marked as ignored yet.
pub(crate) fn find(tracks: &[Track], found: &Found) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut add = |group, subject, reason: String| {
        problems.push(Problem {
            group,
            subject,
            reason,
            ignored: false,
        })
    };
    for failed in &found.failed {
        add(
            Group::Failed,
            Subject::File(failed.path.clone()),
            failed.reason.clone(),
        );
    }
    for failed in &found.failed_folders {
        add(
            Group::Failed,
            Subject::Folder(failed.path.clone()),
            failed.reason.clone(),
        );
    }
    for problem in &found.encodings {
        add(
            Group::Tags,
            Subject::Folder(problem.folder.clone()),
            problem.reason.clone(),
        );
    }
    for track in tracks {
        if let Some(reason) = missing_tags(track) {
            add(Group::Tags, Subject::File(track.path.clone()), reason);
        }
    }
    for album in albums::group(tracks) {
        let first = &tracks[album.tracks[0]];
        // Rule 8: "Unknown album" groups are not real albums.
        if album.art.is_none() && trimmed(&first.album).is_some() {
            let folder = first.path.parent().unwrap_or(&first.path).to_path_buf();
            add(
                Group::Art,
                Subject::Album {
                    title: album.title,
                    artist: album.artist,
                    folder,
                },
                NO_ART.to_string(),
            );
        }
    }
    for copies in duplicates(tracks) {
        let first = &tracks[copies[0]];
        let reason = format!("{} copies", copies.len());
        let mut files: Vec<PathBuf> = copies.iter().map(|&n| tracks[n].path.clone()).collect();
        files.sort();
        add(
            Group::Duplicates,
            Subject::Copies {
                title: first.title.clone(),
                artist: albums::artist_text(first),
                files,
            },
            reason,
        );
    }
    problems.sort_by(|a, b| (a.group, a.path()).cmp(&(b.group, b.path())));
    problems
}

/// The files that playlists hold and that are gone, sorted by path: one problem for each file
/// and playlist.
pub(crate) fn missing(nodes: &[Node]) -> Vec<Problem> {
    let mut problems = Vec::new();
    for node in nodes {
        let Kind::Playlist(entries) = &node.kind else {
            continue;
        };
        let mut gone: BTreeMap<&Path, (&str, Vec<i64>)> = BTreeMap::new();
        for entry in entries.iter().filter(|e| e.missing) {
            let (_, ids) = gone.entry(&entry.path).or_insert((&entry.title, vec![]));
            ids.push(entry.id);
        }
        problems.extend(gone.into_iter().map(|(path, (title, entries))| Problem {
            group: Group::Missing,
            subject: Subject::Missing {
                path: path.to_path_buf(),
                title: title.to_string(),
                playlist: node.id,
                name: node.name.clone(),
                entries,
            },
            reason: FILE_MISSING.to_string(),
            ignored: false,
        }));
    }
    problems.sort_by(|a, b| a.path().cmp(b.path()));
    problems
}

pub(crate) fn mark_ignored(problems: &mut [Problem], ignored: &HashSet<Key>) {
    for problem in problems {
        problem.ignored = ignored.contains(&problem.key());
    }
}

/// Rule 8: one reason naming the missing tags in the order title, artist, album.
fn missing_tags(track: &Track) -> Option<String> {
    let missing: Vec<&str> = [
        (!track.has_title, "title"),
        (track.artists.iter().all(|a| a.trim().is_empty()), "artist"),
        (trimmed(&track.album).is_none(), "album"),
    ]
    .into_iter()
    .filter_map(|(missing, name)| missing.then_some(name))
    .collect();
    match missing.as_slice() {
        [] => None,
        [one] => Some(format!("No {one}")),
        [rest @ .., last] => Some(format!("No {} or {last}", rest.join(", "))),
    }
}

/// Rule 11: tracks with the same artist and title, case and end spaces ignored, whose lengths
/// are within 2 s of the shortest copy. Each group has two or more tracks. A track without a
/// title or artist tag is left out: a file name such as "01" says nothing about the song.
fn duplicates(tracks: &[Track]) -> Vec<Vec<usize>> {
    let mut by_song: HashMap<(String, String), Vec<usize>> = HashMap::new();
    let tagged = tracks
        .iter()
        .enumerate()
        .filter(|(_, t)| t.has_title && !t.artists.is_empty());
    for (number, track) in tagged {
        let song = (
            fold_case(&albums::artist_text(track)),
            fold_case(&track.title),
        );
        by_song.entry(song).or_default().push(number);
    }
    let mut groups = Vec::new();
    for mut song in by_song.into_values().filter(|s| s.len() > 1) {
        song.sort_by(|&a, &b| {
            (tracks[a].length, &tracks[a].path).cmp(&(tracks[b].length, &tracks[b].path))
        });
        let mut group: Vec<usize> = Vec::new();
        for number in song {
            let fits = group
                .first()
                .is_some_and(|&f| tracks[number].length - tracks[f].length <= SAME_LENGTH);
            if !fits {
                groups.push(std::mem::take(&mut group));
            }
            group.push(number);
        }
        groups.push(group);
    }
    groups.retain(|g| g.len() > 1);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(path: &str, title: Option<&str>, artists: &[&str], seconds: u64) -> Track {
        Track {
            path: PathBuf::from(path),
            title: title.map(str::to_string).unwrap_or_else(|| {
                Path::new(path)
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into()
            }),
            has_title: title.is_some(),
            artists: artists.iter().map(|a| a.to_string()).collect(),
            album: Some("Album".to_string()),
            album_artist: None,
            number: None,
            disc: None,
            compilation: false,
            length: Duration::from_secs(seconds),
            stamp: None,
            embedded_art: None,
            folder_art: None,
            ..Track::default()
        }
    }

    #[test]
    fn an_artist_tag_of_only_spaces_counts_as_missing() {
        assert_eq!(
            missing_tags(&track("/m/a.mp3", Some("Song"), &[" "], 4)),
            Some("No artist".to_string())
        );
    }

    #[test]
    fn files_without_title_or_artist_tags_are_never_duplicates() {
        let tracks = [
            track("/m/A/01.mp3", None, &[], 180),
            track("/m/B/01.mp3", None, &[], 180),
            track("/m/C/x.mp3", None, &["Kito"], 180),
            track("/m/D/x.mp3", None, &["Kito"], 180),
            track("/m/E/y.mp3", Some("Song"), &[], 180),
            track("/m/F/y.mp3", Some("Song"), &[], 180),
        ];
        assert!(duplicates(&tracks).is_empty());
    }

    #[test]
    fn copies_are_duplicates_up_to_2_s_longer_than_the_shortest() {
        let tracks = [
            track("/m/a.mp3", Some("Song"), &["Kito"], 100),
            track("/m/b.mp3", Some(" song "), &["KITO"], 102),
            track("/m/c.mp3", Some("Song"), &["Kito"], 103),
            track("/m/d.mp3", Some("Song"), &["Kito"], 104),
        ];
        assert_eq!(duplicates(&tracks).len(), 2);
        let mut groups = duplicates(&tracks);
        groups.sort();
        assert_eq!(groups, [vec![0, 1], vec![2, 3]]);
    }
}
