use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Seek};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use lofty::TextEncoding;
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::id3::v2::{Frame, Id3v2Tag};
use lofty::iff::wav::WavFile;
use lofty::mpeg::MpegFile;
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};

const AUDIO_EXTENSIONS: [&str; 7] = ["mp3", "flac", "m4a", "ogg", "oga", "opus", "wav"];
/// Rule 10 of the scanner spec: cover.* is used before folder.*, names compared ignoring case.
const IMAGE_NAMES: [&str; 2] = ["cover", "folder"];
const IMAGE_EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    /// Whether the title came from a tag; without one it is the file name.
    pub has_title: bool,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub number: Option<u32>,
    pub disc: Option<u32>,
    pub compilation: bool,
    pub length: Duration,
    /// The file as it was when its tags were read; none for tracks stored before Calando
    /// kept it, or when the file's details could not be read.
    pub stamp: Option<Stamp>,
    /// The hash (`art::hash`) of the file's embedded picture: its front cover, else its first picture.
    pub embedded_art: Option<String>,
    /// The cover or folder image in the track's folder.
    pub folder_art: Option<FolderArt>,
    /// Spec rule 15: the year the date tag starts with.
    pub year: Option<u32>,
    /// Spec rule 16.
    pub genres: Vec<String>,
    /// Spec rule 14: the sort tags, used in place of the names when sorting.
    pub album_artist_sort: Option<String>,
    pub artist_sort: Option<String>,
    /// The release type tag, in lower case, several values joined with "; ": "ep; live".
    pub release_type: Option<String>,
    /// When a scan first saw the file, in milliseconds since 1970; kept when the file is
    /// retagged or moved. None until the database has stored the track.
    pub first_seen_ms: Option<i64>,
}

/// An image file next to the audio files, as it was when it was hashed.
#[derive(Debug, Clone, PartialEq)]
pub struct FolderArt {
    pub path: PathBuf,
    pub stamp: Option<Stamp>,
    pub hash: String,
}

/// A file whose modification time and size match its stamp is taken as unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    pub modified_ns: i64,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub folder: PathBuf,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Library {
    pub tracks: Vec<Track>,
    pub failed: Vec<Failed>,
    /// Folders that could not be opened. They are not counted in the progress, which counts files.
    pub failed_folders: Vec<Failed>,
    pub problems: Vec<Problem>,
}

/// How far a scan has got: audio files read so far, of all found, and how many failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
}

/// Finds the audio files first, so progress can be shown as "done of total", then reads them.
/// `progress` is called once before the first file and after each file.
#[cfg(any(test, feature = "test-internals"))]
pub fn scan(music_folders: &[PathBuf], mut progress: impl FnMut(Progress)) -> Library {
    let keep_going = |p| {
        progress(p);
        true
    };
    rescan(music_folders, &[], &[], Duration::MAX, keep_going, |_| {})
        .expect("a scan that is never stopped finishes")
}

/// As `scan`, reusing the `known` tracks of folders whose files are all unchanged. The text
/// encoding is judged per folder, so any new, changed or removed file makes its whole folder
/// be read again. A file that fails is retried on its own each time: it gives the encoding
/// guess nothing. A folder that is not read again keeps its `known_problems`. `progress`
/// returning false stops the scan, which then gives nothing.
/// `partial` gets the list so far, unchanged known tracks of later folders included, after
/// the first folder that was read, then at most every `partial_every`.
pub fn rescan(
    music_folders: &[PathBuf],
    known: &[Track],
    known_problems: &[Problem],
    partial_every: Duration,
    mut progress: impl FnMut(Progress) -> bool,
    mut partial: impl FnMut(Vec<Track>),
) -> Option<Library> {
    let mut folders = Vec::new();
    let mut scanned = HashSet::new();
    let mut failed_folders = Vec::new();
    for folder in music_folders {
        find_audio(folder, &mut scanned, &mut folders, &mut failed_folders);
    }
    let known_paths: HashMap<&Path, &Track> = known.iter().map(|t| (t.path.as_path(), t)).collect();
    let mut known_in_folder: HashMap<&Path, usize> = HashMap::new();
    for track in known {
        if let Some(folder) = track.path.parent() {
            *known_in_folder.entry(folder).or_default() += 1;
        }
    }
    // Known tracks still on disk, per folder, to stand in for folders not reached yet.
    let waiting: Vec<Vec<&Track>> = folders
        .iter()
        .map(|(_, paths, _)| {
            paths
                .iter()
                .filter_map(|p| known_paths.get(p.as_path()).copied())
                .collect()
        })
        .collect();

    let total = folders.iter().map(|(_, files, _)| files.len()).sum();
    let mut library = Library {
        failed_folders,
        ..Library::default()
    };
    let mut done = 0;
    let mut last_partial: Option<Instant> = None;
    if !progress(Progress {
        done,
        total,
        failed: 0,
    }) {
        return None;
    }
    for (index, (folder, paths, image)) in folders.into_iter().enumerate() {
        let stamps: Vec<Option<Stamp>> = paths.iter().map(|p| stamp(p)).collect();
        let folder_art = if paths.is_empty() {
            None
        } else {
            let known_art = waiting[index].iter().find_map(|t| t.folder_art.as_ref());
            image.and_then(|image| folder_art(image, known_art))
        };
        let removed =
            known_in_folder.get(folder.as_path()).copied().unwrap_or(0) > waiting[index].len();
        let mut reread = removed;
        // New files are read first: one that reads makes the folder be read again, one that
        // fails does not. Each is counted in the progress as soon as it is read.
        let mut first_reads = Vec::new();
        for (path, stamp) in paths.iter().zip(&stamps) {
            match known_paths.get(path.as_path()) {
                Some(track) => {
                    reread |= track.stamp.is_none() || track.stamp != *stamp;
                    first_reads.push(None);
                }
                None => {
                    let read = read_file(path, *stamp);
                    reread |= read.is_ok();
                    first_reads.push(Some(read.map_err(|reason| {
                        library.failed.push(Failed {
                            path: path.clone(),
                            reason,
                        })
                    })));
                    done += 1;
                    if !progress(Progress {
                        done,
                        total,
                        failed: library.failed.len(),
                    }) {
                        return None;
                    }
                }
            }
        }
        let mut files = Vec::new();
        for ((path, first_read), stamp) in paths.into_iter().zip(first_reads).zip(stamps) {
            match first_read {
                Some(Ok(file)) => {
                    files.push(file);
                    continue;
                }
                Some(Err(())) => continue,
                None => {}
            }
            match (reread, known_paths.get(path.as_path())) {
                (false, Some(track)) => library.tracks.push(Track {
                    folder_art: folder_art.clone(),
                    ..(*track).clone()
                }),
                _ => match read_file(&path, stamp) {
                    Ok(file) => files.push(file),
                    Err(reason) => library.failed.push(Failed { path, reason }),
                },
            }
            done += 1;
            if !progress(Progress {
                done,
                total,
                failed: library.failed.len(),
            }) {
                return None;
            }
        }
        if !reread {
            library.problems.extend(
                known_problems
                    .iter()
                    .filter(|p| p.folder == folder)
                    .cloned(),
            );
        }
        if reread {
            finish_folder(&folder, files, folder_art, &mut library);
            if last_partial.is_none_or(|t| t.elapsed() >= partial_every) {
                last_partial = Some(Instant::now());
                let mut list = library.tracks.clone();
                list.extend(waiting[index + 1..].iter().flatten().map(|t| (*t).clone()));
                partial(list);
            }
        }
    }
    Some(library)
}

/// The image's hash, taken from what is known when the file has the same path and stamp.
fn folder_art(path: PathBuf, known: Option<&FolderArt>) -> Option<FolderArt> {
    let stamp = stamp(&path);
    if let Some(known) = known.filter(|k| k.path == path && stamp.is_some() && k.stamp == stamp) {
        return Some(known.clone());
    }
    let bytes = crate::art::read_image(&path)?;
    Some(FolderArt {
        path,
        stamp,
        hash: crate::art::hash(&bytes),
    })
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(Stamp {
        modified_ns: i64::try_from(modified.as_nanos()).ok()?,
        size: metadata.len(),
    })
}

/// Each folder with its audio files and its cover or folder image, in scan order: a folder's
/// files, then its subfolders.
fn find_audio(
    folder: &Path,
    scanned: &mut HashSet<PathBuf>,
    found: &mut Vec<(PathBuf, Vec<PathBuf>, Option<PathBuf>)>,
    failed: &mut Vec<Failed>,
) {
    let mut fail = |e: io::Error| {
        failed.push(Failed {
            path: folder.to_path_buf(),
            reason: folder_reason(&e),
        })
    };
    // Links are followed, so the same real folder can be reached twice, or in a loop.
    let real = match fs::canonicalize(folder) {
        Ok(real) => real,
        Err(e) => return fail(e),
    };
    if !scanned.insert(real) {
        return;
    }
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) => return fail(e),
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| !is_hidden(path))
        .collect();
    paths.sort();

    let mut files = Vec::new();
    let mut subfolders = Vec::new();
    let mut images: Vec<(usize, PathBuf)> = Vec::new();
    for path in paths {
        if path.is_dir() {
            subfolders.push(path);
        } else if is_audio(&path) {
            files.push(path);
        } else if let Some(rank) = image_rank(&path) {
            images.push((rank, path));
        }
    }
    let image = images
        .into_iter()
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, path)| path);
    found.push((folder.to_path_buf(), files, image));
    for subfolder in subfolders {
        find_audio(&subfolder, scanned, found, failed);
    }
}

fn folder_reason(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::PermissionDenied => "No permission to open the folder".to_string(),
        io::ErrorKind::NotFound => "Folder not found".to_string(),
        _ => format!("Could not open the folder ({e})"),
    }
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// 0 for cover.*, 1 for folder.*; none for any other file.
fn image_rank(path: &Path) -> Option<usize> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !IMAGE_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    IMAGE_NAMES.iter().position(|name| *name == stem)
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// Tag text as stored. Text marked Latin-1 keeps its bytes, because old taggers wrote other
/// encodings under that mark; the folder's encoding is decided once all its files are read.
#[derive(Debug)]
enum Text {
    Unicode(String),
    Latin1(Vec<u8>),
}

impl Text {
    fn from_lofty(value: &str, encoding: TextEncoding) -> Self {
        // lofty turns each Latin-1 byte into the character with the same number.
        if encoding == TextEncoding::Latin1 && value.chars().all(|c| (c as u32) < 256) {
            Text::Latin1(value.chars().map(|c| c as u8).collect())
        } else {
            Text::Unicode(value.to_string())
        }
    }

    fn old_bytes(&self) -> Option<&[u8]> {
        match self {
            Text::Latin1(bytes) if bytes.iter().any(|&b| b > 127) => Some(bytes),
            _ => None,
        }
    }

    fn decode(&self, encoding: &'static Encoding) -> String {
        match self {
            Text::Unicode(text) => text.clone(),
            Text::Latin1(bytes) => encoding.decode_without_bom_handling(bytes).0.into_owned(),
        }
    }
}

#[derive(Debug, Default)]
struct Tags {
    title: Option<Text>,
    artists: Vec<Text>,
    album: Option<Text>,
    album_artist: Option<Text>,
    number: Option<u32>,
    disc: Option<u32>,
    compilation: bool,
    picture: Option<Vec<u8>>,
    year: Option<u32>,
    genres: Vec<Text>,
    album_artist_sort: Option<Text>,
    artist_sort: Option<Text>,
    release_type: Option<String>,
}

#[derive(Debug)]
struct FileRead {
    path: PathBuf,
    tags: Tags,
    length: Duration,
    stamp: Option<Stamp>,
    embedded_art: Option<String>,
}

impl FileRead {
    fn texts(&self) -> impl Iterator<Item = &Text> {
        self.tags
            .title
            .iter()
            .chain(&self.tags.artists)
            .chain(&self.tags.album)
            .chain(&self.tags.album_artist)
            .chain(&self.tags.genres)
            .chain(&self.tags.album_artist_sort)
            .chain(&self.tags.artist_sort)
    }
}

fn read_file(path: &Path, stamp: Option<Stamp>) -> Result<FileRead, String> {
    // A broken picture must not lose the track: lofty fails the whole tag over one bad frame.
    let (mut tags, length) = read_tags(path, true).or_else(|_| read_tags(path, false))?;
    let embedded_art = tags.picture.take().map(|bytes| crate::art::hash(&bytes));
    Ok(FileRead {
        path: path.to_path_buf(),
        tags,
        length,
        stamp,
        embedded_art,
    })
}

/// The bytes of the picture a scan hashed for this file, read again to make a thumbnail.
pub fn embedded_art(path: &Path) -> Option<Vec<u8>> {
    read_tags(path, true).ok()?.0.picture
}

fn read_tags(path: &Path, with_pictures: bool) -> Result<(Tags, Duration), String> {
    let file = File::open(path).map_err(|e| match e.kind() {
        io::ErrorKind::PermissionDenied => "No permission to read the file".to_string(),
        _ => format!("Could not open the file: {e}"),
    })?;
    if file.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("File is empty".to_string());
    }
    let invalid = |_| "Not a valid audio file".to_string();
    let options = ParseOptions::new().read_cover_art(with_pictures);
    let probe = Probe::new(BufReader::new(file))
        .options(options)
        .guess_file_type()
        .map_err(|e| format!("Could not read the file: {e}"))?;

    let (tags, length) = match probe.file_type() {
        Some(FileType::Mpeg) => {
            let mut reader = probe.into_inner();
            reader
                .rewind()
                .map_err(|e| format!("Could not read the file: {e}"))?;
            let mpeg = MpegFile::read_from(&mut reader, options).map_err(invalid)?;
            let length = mpeg.properties().duration();
            let tags = if let Some(id3v2) = mpeg.id3v2() {
                id3v2_tags(id3v2)
            } else if let Some(id3v1) = mpeg.id3v1() {
                let latin1 = |s: &Option<String>| {
                    s.as_deref()
                        .map(|s| Text::from_lofty(s, TextEncoding::Latin1))
                };
                Tags {
                    title: latin1(&id3v1.title),
                    artists: latin1(&id3v1.artist).into_iter().collect(),
                    album: latin1(&id3v1.album),
                    number: id3v1.track(),
                    ..Tags::default()
                }
            } else {
                generic_tags(&TaggedFile::from(mpeg))
            };
            (tags, length)
        }
        Some(FileType::Wav) => {
            let mut reader = probe.into_inner();
            reader
                .rewind()
                .map_err(|e| format!("Could not read the file: {e}"))?;
            let wav = WavFile::read_from(&mut reader, options).map_err(invalid)?;
            let length = wav.properties().duration();
            let tags = match wav.id3v2() {
                Some(id3v2) => id3v2_tags(id3v2),
                None => generic_tags(&TaggedFile::from(wav)),
            };
            (tags, length)
        }
        Some(_) => {
            let tagged = probe.read().map_err(invalid)?;
            (generic_tags(&tagged), tagged.properties().duration())
        }
        None => return Err("Not a valid audio file".to_string()),
    };
    Ok((tags, length))
}

/// The front cover, else the first picture; only JPEG and PNG count, as for image files, so a
/// picture Calando cannot show never hides a cover.jpg.
fn chosen_picture<'a>(pictures: impl Iterator<Item = &'a Picture> + Clone) -> Option<Vec<u8>> {
    let mut all = pictures.filter(|p| is_jpeg_or_png(p.data()));
    all.clone()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| all.next())
        .map(|p| p.data().to_vec())
}

fn is_jpeg_or_png(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8, 0xFF]) || data.starts_with(b"\x89PNG\r\n\x1a\n")
}

fn id3v2_tags(tag: &Id3v2Tag) -> Tags {
    let mut tags = Tags {
        picture: chosen_picture(tag.into_iter().filter_map(|frame| match frame {
            Frame::Picture(frame) => Some(frame.picture.as_ref()),
            _ => None,
        })),
        ..Tags::default()
    };
    for frame in tag {
        if let Frame::UserText(frame) = frame
            && frame
                .description
                .eq_ignore_ascii_case("MusicBrainz Album Type")
        {
            tags.release_type = release_type(frame.content.split('\0'));
        }
        // lofty reads TDRC, and a v2.3 TYER it upgrades, as a timestamp; "0000" gives year 0.
        if let Frame::Timestamp(frame) = frame
            && frame.id().as_str() == "TDRC"
            && frame.timestamp.year != 0
        {
            tags.year = tags.year.or(Some(u32::from(frame.timestamp.year)));
        }
        let Frame::Text(frame) = frame else { continue };
        // ID3v2.4 separates several values with a zero byte.
        let mut values = frame
            .value
            .split('\0')
            .filter(|v| !v.is_empty())
            .map(|v| Text::from_lofty(v, frame.encoding));
        match frame.id().as_str() {
            "TIT2" => tags.title = values.next(),
            "TPE1" => tags.artists = values.collect(),
            "TALB" => tags.album = values.next(),
            "TPE2" => tags.album_artist = values.next(),
            "TRCK" => tags.number = leading_number(&frame.value),
            "TPOS" => tags.disc = leading_number(&frame.value),
            "TCMP" => tags.compilation = is_flag(&frame.value),
            "TDRC" | "TYER" => tags.year = tags.year.or_else(|| year(&frame.value)),
            // lofty turns ID3v1 genre numbers such as "(17)" into names.
            "TCON" => {
                let mut genres: Vec<&str> = tag.genres().into_iter().flatten().collect();
                genres.retain(|v| !v.is_empty());
                genres.dedup();
                tags.genres = genres
                    .into_iter()
                    .map(|v| Text::from_lofty(v, frame.encoding))
                    .collect();
            }
            "TSO2" => tags.album_artist_sort = values.next(),
            "TSOP" => tags.artist_sort = values.next(),
            _ => {}
        }
    }
    tags
}

/// Taggers write a set flag as "1" or "true", sometimes with a trailing zero byte.
fn is_flag(value: &str) -> bool {
    let value = value.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    value == "1" || value.eq_ignore_ascii_case("true")
}

/// Picard writes several types as several values, other taggers as one text.
fn release_type<'a>(values: impl Iterator<Item = &'a str>) -> Option<String> {
    let types: Vec<String> = values
        .flat_map(|value| value.split([';', '/']))
        .map(|kind| kind.trim().to_lowercase())
        .filter(|kind| !kind.is_empty())
        .collect();
    (!types.is_empty()).then(|| types.join("; "))
}

/// Spec rule 15: "1995" and "2003-05-12" give a year; "0000" and other text do not.
fn year(value: &str) -> Option<u32> {
    let digits = value.trim().get(..4)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || digits == "0000" {
        return None;
    }
    digits.parse().ok()
}

/// "3" and "3/10" both mean 3.
fn leading_number(value: &str) -> Option<u32> {
    value.split('/').next().and_then(|n| n.trim().parse().ok())
}

fn generic_tags(file: &TaggedFile) -> Tags {
    let picture = chosen_picture(file.tags().iter().flat_map(|tag| tag.pictures()));
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Tags {
            picture,
            ..Tags::default()
        };
    };
    let unicode = |s: &str| Text::Unicode(s.to_string());
    Tags {
        title: tag
            .title()
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(unicode),
        artists: tag
            .get_strings(ItemKey::TrackArtist)
            .filter(|s| !s.is_empty())
            .map(unicode)
            .collect(),
        album: tag
            .album()
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(unicode),
        album_artist: tag
            .get_string(ItemKey::AlbumArtist)
            .filter(|s| !s.is_empty())
            .map(unicode),
        number: tag.track(),
        disc: tag.disk(),
        compilation: tag
            .get_string(ItemKey::FlagCompilation)
            .is_some_and(is_flag),
        picture,
        year: tag
            .get_string(ItemKey::RecordingDate)
            .or_else(|| tag.get_string(ItemKey::Year))
            .and_then(year),
        genres: tag
            .get_strings(ItemKey::Genre)
            .filter(|s| !s.is_empty())
            .map(unicode)
            .collect(),
        album_artist_sort: tag
            .get_string(ItemKey::AlbumArtistSortOrder)
            .filter(|s| !s.is_empty())
            .map(unicode),
        artist_sort: tag
            .get_string(ItemKey::TrackArtistSortOrder)
            .filter(|s| !s.is_empty())
            .map(unicode),
        release_type: release_type(tag.get_strings(ItemKey::MusicBrainzReleaseType)),
    }
}

/// Rule 12 of the scanner spec: the old tag text of one folder is judged together, so an album
/// is never read in two encodings.
fn finish_folder(
    folder: &Path,
    files: Vec<FileRead>,
    folder_art: Option<FolderArt>,
    library: &mut Library,
) {
    let old: Vec<&[u8]> = files
        .iter()
        .flat_map(FileRead::texts)
        .filter_map(Text::old_bytes)
        .collect();
    let encoding = folder_encoding(&old);
    if old
        .iter()
        .any(|bytes| encoding.decode_without_bom_handling(bytes).0 != latin1(bytes))
    {
        library.problems.push(Problem {
            folder: folder.to_path_buf(),
            reason: format!("Old text encoding, read as {}", encoding_name(encoding)),
        });
    }

    for file in files {
        let tagged = (file.tags.title.as_ref())
            .map(|title| title.decode(encoding))
            .filter(|title| !title.trim().is_empty());
        let has_title = tagged.is_some();
        let title = tagged.unwrap_or_else(|| {
            file.path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        library.tracks.push(Track {
            title,
            has_title,
            artists: file
                .tags
                .artists
                .iter()
                .map(|a| a.decode(encoding))
                .collect(),
            album: file.tags.album.as_ref().map(|a| a.decode(encoding)),
            album_artist: file.tags.album_artist.as_ref().map(|a| a.decode(encoding)),
            number: file.tags.number,
            disc: file.tags.disc,
            compilation: file.tags.compilation,
            length: file.length,
            stamp: file.stamp,
            embedded_art: file.embedded_art,
            folder_art: folder_art.clone(),
            year: file.tags.year,
            genres: file
                .tags
                .genres
                .iter()
                .map(|g| g.decode(encoding))
                .collect(),
            album_artist_sort: file
                .tags
                .album_artist_sort
                .as_ref()
                .map(|s| s.decode(encoding)),
            artist_sort: file.tags.artist_sort.as_ref().map(|s| s.decode(encoding)),
            release_type: file.tags.release_type,
            first_seen_ms: None,
            path: file.path,
        });
    }
}

fn folder_encoding(old: &[&[u8]]) -> &'static Encoding {
    if old.is_empty() {
        return encoding_rs::WINDOWS_1252;
    }
    if old.iter().all(|bytes| std::str::from_utf8(bytes).is_ok()) {
        return encoding_rs::UTF_8;
    }
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    for bytes in old {
        detector.feed(bytes, false);
        detector.feed(b" ", false);
    }
    detector.feed(b"", true);
    // No country hint: one taken from the system language misreads other languages' albums.
    detector.guess(None, Utf8Detection::Deny)
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn encoding_name(encoding: &'static Encoding) -> String {
    let name = encoding.name();
    let region = match name {
        "UTF-8" => return name.to_string(),
        "windows-1250" | "ISO-8859-2" => "Central European",
        "windows-1251" | "ISO-8859-5" | "KOI8-U" | "IBM866" | "x-mac-cyrillic" => "Cyrillic",
        "windows-1252" => "Western European",
        "windows-1253" | "ISO-8859-7" => "Greek",
        "windows-1254" => "Turkish",
        "windows-1255" | "ISO-8859-8" => "Hebrew",
        "windows-1256" | "ISO-8859-6" => "Arabic",
        "windows-1257" | "ISO-8859-4" | "ISO-8859-13" => "Baltic",
        "windows-1258" => "Vietnamese",
        "windows-874" => "Thai",
        "Shift_JIS" | "EUC-JP" => "Japanese",
        "EUC-KR" => "Korean",
        "Big5" => "Traditional Chinese",
        "GBK" => "Simplified Chinese",
        _ => return name.to_string(),
    };
    let label = match name.strip_prefix("windows-") {
        Some(number) => format!("Windows-{number}"),
        None => name.to_string(),
    };
    format!("{region} ({label})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{FrameId, TextInformationFrame};
    use lofty::tag::TagExt;

    #[test]
    fn a_picture_that_is_not_jpeg_or_png_is_passed_over() {
        let webp = Picture::unchecked(b"RIFF\0\0\0\0WEBPVP8 ".to_vec())
            .pic_type(PictureType::CoverFront)
            .build();
        let jpeg = Picture::unchecked(vec![0xFF, 0xD8, 0xFF, 0xE0])
            .pic_type(PictureType::Other)
            .build();
        assert_eq!(chosen_picture([&webp].into_iter()), None);
        assert_eq!(
            chosen_picture([&webp, &jpeg].into_iter()),
            Some(vec![0xFF, 0xD8, 0xFF, 0xE0])
        );
    }

    /// An ID3v2.3 frame: id, size, no flags, data.
    fn id3v23_frame(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut frame = id.to_vec();
        frame.extend((data.len() as u32).to_be_bytes());
        frame.extend([0, 0]);
        frame.extend(data);
        frame
    }

    #[test]
    fn a_broken_picture_frame_keeps_the_rest_of_the_tags() {
        let (folder, copy) = copy_of("Tape Hiss/Neon Rain/01 Neon Rain.mp3", "broken-picture");
        let file = fs::read(&copy).unwrap();
        assert_eq!(&file[..3], b"ID3");
        let old_size = file[6..10]
            .iter()
            .fold(0usize, |size, &b| (size << 7) | usize::from(b));
        let audio = &file[10 + old_size..];
        // A picture frame whose MIME type never ends: lofty cannot parse it.
        let mut frames = id3v23_frame(b"TIT2", b"\0Kept Title");
        frames.extend(id3v23_frame(b"APIC", b"\0image/jpeg"));
        let size = frames.len();
        let mut tagged = b"ID3\x03\0\0".to_vec();
        tagged.extend([21, 14, 7, 0].map(|shift| ((size >> shift) & 0x7F) as u8));
        tagged.extend(frames);
        tagged.extend(audio);
        fs::write(&copy, tagged).unwrap();

        let read = read_file(&copy, None);
        let _ = fs::remove_dir_all(folder);
        let read = read.expect("the file is still read");
        assert_eq!(
            read.tags.title.unwrap().decode(encoding_rs::UTF_8),
            "Kept Title"
        );
        assert_eq!(read.embedded_art, None);
    }

    #[test]
    fn a_folder_not_read_again_keeps_its_known_problems_and_only_those() {
        let (folder, _) = copy_of("Tape Hiss/Neon Rain/01 Neon Rain.mp3", "known-problems");
        let first = scan(std::slice::from_ref(&folder), |_| {});
        let known = [
            Problem {
                folder: folder.clone(),
                reason: "kept".to_string(),
            },
            Problem {
                folder: folder.join("elsewhere"),
                reason: "dropped".to_string(),
            },
        ];
        let again = rescan(
            std::slice::from_ref(&folder),
            &first.tracks,
            &known,
            Duration::MAX,
            |_| true,
            |_| {},
        )
        .unwrap();
        assert_eq!(again.problems, known[..1]);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_music_folder_that_is_gone_is_a_failed_folder_not_found() {
        let gone = std::env::temp_dir().join(format!("calando-gone-{}", std::process::id()));
        let library = scan(std::slice::from_ref(&gone), |_| {});
        assert_eq!(
            library.failed_folders,
            [Failed {
                path: gone,
                reason: "Folder not found".to_string(),
            }]
        );
        assert!(library.failed.is_empty());
    }

    /// Copies a messy-library file into a fresh folder of its own.
    fn copy_of(file: &str, name: &str) -> (PathBuf, PathBuf) {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-data/messy")
            .join(file);
        assert!(
            source.is_file(),
            "run python3 tools/make-test-library.py --messy"
        );
        let folder = std::env::temp_dir().join(format!("calando-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let copy = folder.join(source.file_name().unwrap());
        fs::copy(&source, &copy).unwrap();
        (folder, copy)
    }

    #[test]
    fn progress_comes_after_each_new_file_is_read_not_after_the_folder() {
        let (folder, _) = copy_of("Tape Hiss/Neon Rain/01 Neon Rain.mp3", "progress");
        let messy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data/messy");
        for file in ["02 Static Bloom.mp3", "03 LOUD.MP3"] {
            fs::copy(
                messy.join("Tape Hiss/Neon Rain").join(file),
                folder.join(file),
            )
            .unwrap();
        }
        let last = folder.join("03 LOUD.MP3");
        // A file deleted once the first is counted fails only if it had not been read yet.
        let library = rescan(
            std::slice::from_ref(&folder),
            &[],
            &[],
            Duration::MAX,
            |p| {
                if p.done == 1 {
                    fs::remove_file(&last).unwrap();
                }
                true
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(library.tracks.len(), 2);
        assert_eq!(library.failed.len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_mp3_disc_number_and_compilation_flag_are_read() {
        let (folder, copy) = copy_of("Tape Hiss/Neon Rain/01 Neon Rain.mp3", "tpos");
        let mut reader = BufReader::new(File::open(&copy).unwrap());
        let mpeg = MpegFile::read_from(&mut reader, ParseOptions::new()).unwrap();
        let mut tag = mpeg.id3v2().unwrap().clone();
        for (id, value) in [("TPOS", "2/2"), ("TCMP", "1")] {
            tag.insert(Frame::Text(TextInformationFrame::new(
                FrameId::Valid(id.into()),
                TextEncoding::UTF8,
                value.to_string(),
            )));
        }
        tag.save_to_path(&copy, WriteOptions::default()).unwrap();

        let library = scan(std::slice::from_ref(&folder), |_| {});
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(library.tracks[0].disc, Some(2));
        assert!(library.tracks[0].compilation);
    }

    #[test]
    fn a_flag_counts_as_set_when_written_as_1_or_true() {
        for value in ["1", "true", "TRUE", " 1\0"] {
            assert!(is_flag(value), "{value:?}");
        }
        for value in ["0", "false", "", "yes"] {
            assert!(!is_flag(value), "{value:?}");
        }
    }

    #[test]
    fn an_album_artist_in_an_old_encoding_is_read_with_its_folders_encoding() {
        let (folder, copy) = copy_of("Old/Zabi Hlasy/01 Prilis.mp3", "tpe2");

        let mut reader = BufReader::new(File::open(&copy).unwrap());
        let mpeg = MpegFile::read_from(&mut reader, ParseOptions::new()).unwrap();
        let mut tag = mpeg.id3v2().unwrap().clone();
        // The title's bytes: "Žabí Hlasy" reads the same in Windows-1250 and -1252, "Příliš" not.
        let Some(Frame::Text(title)) = tag.get(&FrameId::Valid("TIT2".into())).cloned() else {
            panic!("the file has a TIT2 frame");
        };
        assert_eq!(title.encoding, TextEncoding::Latin1);
        tag.insert(Frame::Text(TextInformationFrame::new(
            FrameId::Valid("TPE2".into()),
            TextEncoding::Latin1,
            title.value.clone(),
        )));
        tag.save_to_path(&copy, WriteOptions::default()).unwrap();

        let library = scan(std::slice::from_ref(&folder), |_| {});
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(
            library.tracks[0].album_artist.as_deref(),
            Some("Příliš žluťoučký kůň")
        );
    }
}
