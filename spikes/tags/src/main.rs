use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use chardetng::EncodingDetector;
use encoding_rs::Encoding;
use lofty::file::TaggedFileExt;
use lofty::id3::v2::Frame;
use lofty::prelude::*;
use lofty::tag::{ItemKey, TagType};
use symphonia::core::formats::FormatOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, RawValue, StandardTag};

const AUDIO: [&str; 7] = ["mp3", "flac", "m4a", "ogg", "oga", "opus", "wav"];

fn walk(dir: &Path, seen: &mut HashSet<PathBuf>, out: &mut Vec<PathBuf>) {
    let Ok(real) = fs::canonicalize(dir) else { return };
    if !seen.insert(real) {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        if p.is_dir() {
            walk(&p, seen, out);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
            if AUDIO.contains(&ext.to_ascii_lowercase().as_str()) {
                out.push(p);
            }
        }
    }
}

fn synchsafe(b: &[u8]) -> usize {
    b.iter().fold(0, |acc, &x| (acc << 7) | (x as usize & 0x7f))
}

fn id3v2_latin1(tag: &[u8], out: &mut Vec<Vec<u8>>) {
    let version = tag[3];
    let flags = tag[5];
    let size = synchsafe(&tag[6..10]);
    let end = (10 + size).min(tag.len());
    let mut pos = 10;
    if flags & 0x40 != 0 {
        let ext = if version == 4 {
            synchsafe(&tag[10..14])
        } else {
            4 + u32::from_be_bytes(tag[10..14].try_into().unwrap()) as usize
        };
        pos += ext;
    }
    while pos + 10 <= end {
        let id = &tag[pos..pos + 4];
        if id[0] == 0 {
            break;
        }
        let fsize = if version == 4 {
            synchsafe(&tag[pos + 4..pos + 8])
        } else {
            u32::from_be_bytes(tag[pos + 4..pos + 8].try_into().unwrap()) as usize
        };
        let data = &tag[(pos + 10).min(end)..(pos + 10 + fsize).min(end)];
        if id[0] == b'T' && !data.is_empty() && data[0] == 0 {
            for part in data[1..].split(|&b| b == 0) {
                if part.iter().any(|&b| b > 127) {
                    out.push(part.to_vec());
                }
            }
        }
        pos += 10 + fsize;
    }
}

fn raw_latin1_texts(path: &Path) -> Vec<Vec<u8>> {
    let Ok(bytes) = fs::read(path) else { return vec![] };
    let mut out = Vec::new();
    if bytes.starts_with(b"ID3") && bytes.len() >= 10 {
        id3v2_latin1(&bytes, &mut out);
        return out;
    }
    if bytes.starts_with(b"RIFF") {
        let mut pos = 12;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            let data = &bytes[pos + 8..(pos + 8 + len).min(bytes.len())];
            if (id == b"id3 " || id == b"ID3 ") && data.starts_with(b"ID3") {
                id3v2_latin1(data, &mut out);
                return out;
            }
            pos += 8 + len + (len & 1);
        }
    }
    if bytes.len() >= 128 && &bytes[bytes.len() - 128..bytes.len() - 125] == b"TAG" {
        let t = &bytes[bytes.len() - 128..];
        for field in [&t[3..33], &t[33..63], &t[63..93]] {
            let s: Vec<u8> = field.split(|&b| b == 0).next().unwrap().to_vec();
            let s = s.trim_ascii_end().to_vec();
            if s.iter().any(|&b| b > 127) {
                out.push(s);
            }
        }
    }
    out
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn detect(texts: &[Vec<u8>], tld: Option<&[u8]>) -> &'static Encoding {
    if texts.iter().all(|t| std::str::from_utf8(t).is_ok()) {
        return encoding_rs::UTF_8;
    }
    let mut d = EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    for t in texts {
        d.feed(t, false);
        d.feed(b" ", false);
    }
    d.feed(b"", true);
    d.guess(tld, chardetng::Utf8Detection::Deny)
}

fn trial1(root: &Path, files: &[PathBuf]) -> BTreeMap<PathBuf, &'static Encoding> {
    let mut folders: BTreeMap<PathBuf, Vec<Vec<u8>>> = BTreeMap::new();
    for f in files {
        let texts = raw_latin1_texts(f);
        if !texts.is_empty() {
            folders.entry(f.parent().unwrap().to_path_buf()).or_default().extend(texts);
        }
    }
    println!("== Trial 1: chardetng per folder (pooled old tag text) ==");
    let mut result = BTreeMap::new();
    for (folder, texts) in &folders {
        let enc = detect(texts, None);
        let enc_cz = detect(texts, Some(b"cz"));
        let differs = texts.iter().any(|t| enc.decode_without_bom_handling(t).0 != latin1(t));
        println!(
            "{}  -> {}{}{}",
            folder.strip_prefix(root).unwrap().display(),
            enc.name(),
            if differs { "  [problem row]" } else { "  [same as Latin-1, no row]" },
            if enc_cz != enc { format!("  (with .cz hint: {})", enc_cz.name()) } else { String::new() }
        );
        for t in texts {
            println!("    {:?}", enc.decode_without_bom_handling(t).0);
        }
        result.insert(folder.clone(), enc);
    }
    result
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn json_list(v: &[String]) -> String {
    format!("[{}]", v.iter().map(|s| format!("\"{}\"", esc(s))).collect::<Vec<_>>().join(","))
}

#[derive(Default)]
struct Read {
    title: Vec<String>,
    artist: Vec<String>,
    album: Vec<String>,
    album_artist: Vec<String>,
    track: Vec<String>,
    disc: Vec<String>,
    compilation: Vec<String>,
    seconds: Option<f64>,
    note: Vec<String>,
}

impl Read {
    fn json(&self, path: &str, reader: &str) -> String {
        format!(
            "{{\"path\":\"{}\",\"reader\":\"{}\",\"title\":{},\"artist\":{},\"album\":{},\"album_artist\":{},\"track\":{},\"disc\":{},\"compilation\":{},\"seconds\":{},\"note\":{}}}",
            esc(path),
            reader,
            json_list(&self.title),
            json_list(&self.artist),
            json_list(&self.album),
            json_list(&self.album_artist),
            json_list(&self.track),
            json_list(&self.disc),
            json_list(&self.compilation),
            self.seconds.map(|s| format!("{s:.2}")).unwrap_or("null".into()),
            json_list(&self.note),
        )
    }
}

fn fix(text: &str, latin1_marked: bool, enc: Option<&'static Encoding>) -> String {
    match (latin1_marked, enc) {
        (true, Some(enc)) if text.chars().all(|c| (c as u32) < 256) => {
            let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
            enc.decode_without_bom_handling(&bytes).0.into_owned()
        }
        _ => text.to_string(),
    }
}

fn read_lofty(path: &Path, enc: Option<&'static Encoding>) -> Read {
    let mut r = Read::default();
    let tagged = match lofty::read_from_path(path) {
        Ok(t) => t,
        Err(e) => {
            r.note.push(format!("error: {e}"));
            return r;
        }
    };
    r.seconds = Some(tagged.properties().duration().as_secs_f64());
    let types: Vec<String> = tagged.tags().iter().map(|t| format!("{:?}", t.tag_type())).collect();
    r.note.push(format!("tags: {}", types.join("+")));

    if let Some(file) = lofty::mpeg::MpegFile::read_from(&mut File::open(path).unwrap(), Default::default())
        .ok()
        .filter(|f| f.id3v2().is_some())
        .or(None)
    {
        let id3 = file.id3v2().unwrap();
        for frame in id3 {
            if let Frame::Text(t) = frame {
                let marked = t.encoding == lofty::TextEncoding::Latin1;
                let values: Vec<String> = t.value.split('\0').map(|v| fix(v, marked, enc)).collect();
                let slot = match t.id().as_str() {
                    "TIT2" => &mut r.title,
                    "TPE1" => &mut r.artist,
                    "TALB" => &mut r.album,
                    "TPE2" => &mut r.album_artist,
                    "TRCK" => &mut r.track,
                    "TPOS" => &mut r.disc,
                    "TCMP" => &mut r.compilation,
                    _ => continue,
                };
                slot.extend(values);
            }
        }
        r.note.push("via raw ID3v2 frames".into());
        return r;
    }

    let tag = tagged
        .tag(TagType::Id3v2)
        .or_else(|| tagged.primary_tag())
        .or_else(|| tagged.first_tag());
    let Some(tag) = tag else { return r };
    let latin1_tag = tag.tag_type() == TagType::Id3v1;
    let get = |k: ItemKey| -> Vec<String> { tag.get_strings(k).map(|s| fix(s, latin1_tag, enc)).collect() };
    r.title = get(ItemKey::TrackTitle);
    r.artist = get(ItemKey::TrackArtist);
    r.album = get(ItemKey::AlbumTitle);
    r.album_artist = get(ItemKey::AlbumArtist);
    r.track = get(ItemKey::TrackNumber);
    r.disc = get(ItemKey::DiscNumber);
    r.compilation = get(ItemKey::FlagCompilation);
    r
}

fn read_symphonia(path: &Path, enc: Option<&'static Encoding>) -> Read {
    let mut r = Read::default();
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) => {
            r.note.push(format!("error: {e}"));
            return r;
        }
    };
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = match symphonia::default::get_probe().probe(
        &hint,
        mss,
        FormatOptions::default(),
        MetadataOptions::default(),
    ) {
        Ok(f) => f,
        Err(e) => {
            r.note.push(format!("error: {e}"));
            return r;
        }
    };
    if let Some(track) = format.default_track(symphonia::core::formats::TrackType::Audio) {
        if let (Some(n), Some(tb)) = (track.num_frames, track.time_base) {
            let t = tb.calc_time(symphonia::core::units::Timestamp::new(n as i64));
            r.seconds = t.map(|t| t.as_secs_f64());
        }
    }
    let mut revisions = Vec::new();
    let mut meta = format.metadata();
    while let Some(rev) = meta.pop() {
        revisions.push(rev);
    }
    if let Some(rev) = meta.current() {
        revisions.push(rev.clone());
    }
    r.note.push(format!("revisions: {}", revisions.len()));
    for (i, rev) in revisions.iter().enumerate() {
        let mut tags: Vec<_> = rev.media.tags.iter().collect();
        for t in &rev.per_track {
            tags.extend(t.metadata.tags.iter());
        }
        let first = i == 0;
        let mut this = Read::default();
        for tag in tags {
            let text = |v: &RawValue| -> Vec<String> {
                match v {
                    RawValue::String(s) => vec![fix(s, true, enc)],
                    RawValue::StringList(l) => l.iter().map(|s| fix(s, true, enc)).collect(),
                    other => vec![other.to_string()],
                }
            };
            match &tag.std {
                Some(StandardTag::TrackTitle(_)) => this.title.extend(text(&tag.raw.value)),
                Some(StandardTag::Artist(_)) => this.artist.extend(text(&tag.raw.value)),
                Some(StandardTag::Album(_)) => this.album.extend(text(&tag.raw.value)),
                Some(StandardTag::AlbumArtist(_)) => this.album_artist.extend(text(&tag.raw.value)),
                Some(StandardTag::TrackNumber(_)) => this.track.extend(text(&tag.raw.value)),
                Some(StandardTag::DiscNumber(_)) => this.disc.extend(text(&tag.raw.value)),
                Some(StandardTag::CompilationFlag(_)) => this.compilation.extend(text(&tag.raw.value)),
                _ => {}
            }
        }
        if first || r.title.is_empty() {
            r.note.push(format!("revision {i} used"));
            r.title = this.title;
            r.artist = this.artist;
            r.album = this.album;
            r.album_artist = this.album_artist;
            r.track = this.track;
            r.disc = this.disc;
            r.compilation = this.compilation;
        } else {
            r.note.push(format!("revision {i}: title {:?}", this.title));
        }
    }
    r
}

fn main() {
    let root = PathBuf::from(std::env::args().nth(1).expect("usage: spike-tags <music folder> [json-out]"));
    let mut files = Vec::new();
    walk(&root, &mut HashSet::new(), &mut files);
    let encodings = trial1(&root, &files);

    if let Some(out) = std::env::args().nth(2) {
        let mut lines = Vec::new();
        for f in &files {
            let enc = encodings.get(f.parent().unwrap()).copied();
            let rel = f.strip_prefix(&root).unwrap().to_string_lossy().to_string();
            lines.push(read_lofty(f, enc).json(&rel, "lofty"));
            lines.push(read_symphonia(f, enc).json(&rel, "symphonia"));
        }
        fs::write(&out, lines.join("\n") + "\n").unwrap();
        println!("\nwrote {} reads to {out}", lines.len());
    }
}
