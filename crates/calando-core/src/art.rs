use std::collections::HashSet;
use std::fs;
use std::io::Cursor;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageReader, Limits};

use crate::scan;

/// Longest side of a thumbnail, in pixels (`docs/design.md` section 16).
pub const THUMBNAIL_SIZE: u32 = 160;
const JPEG_QUALITY: u8 = 85;
/// Art files and decoded images are untrusted: a file claiming a huge size must not take the
/// machine's memory. Real covers are rarely over 3000 px or 10 MB.
const MAX_IMAGE_FILE: u64 = 32 << 20;
const MAX_IMAGE_SIDE: u32 = 6000;
const MAX_DECODE_BYTES: u64 = 128 << 20;

/// The BLAKE3 hash of the bytes, as 64 lowercase hex digits.
pub fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

/// An album's art: the hash of its bytes, and where those bytes are.
#[derive(Debug, Clone, PartialEq)]
pub struct Art {
    pub hash: String,
    pub source: Source,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Embedded(PathBuf),
    Image(PathBuf),
}

pub fn thumbnail_name(hash: &str, size: u32) -> String {
    format!("{hash}-{size}.jpg")
}

/// The image file's bytes, unless it is too big to be album art.
pub fn read_image(path: &Path) -> Option<Vec<u8>> {
    if fs::metadata(path).ok()?.len() > MAX_IMAGE_FILE {
        return None;
    }
    fs::read(path).ok()
}

/// Makes the thumbnail of each art whose file is missing from `folder`, then deletes the
/// thumbnails no art in the list uses, unless `clean` is false. `stopped` is asked before
/// each thumbnail; when it says yes, nothing more is made or deleted. Art that cannot be
/// read or decoded, or whose bytes no longer match its hash, gets no thumbnail; the next scan
/// tries again. Only a folder that cannot be made or written is reported. Gives the hashes of
/// the thumbnails made, sorted, also those made before a write failed.
pub fn make_thumbnails(
    folder: &Path,
    arts: &[Art],
    clean: bool,
    stopped: impl Fn() -> bool + Sync,
) -> (Vec<String>, Result<(), String>) {
    let made = std::sync::Mutex::new(Vec::new());
    let result = write_thumbnails(folder, arts, clean, stopped, &made);
    let mut made = made.into_inner().expect("thumbnails");
    made.sort();
    (made, result)
}

fn write_thumbnails(
    folder: &Path,
    arts: &[Art],
    clean: bool,
    stopped: impl Fn() -> bool + Sync,
    new_thumbnails: &std::sync::Mutex<Vec<String>>,
) -> Result<(), String> {
    let failed = |e: std::io::Error| {
        format!(
            "Could not write album art thumbnails to {}: {e}",
            folder.display()
        )
    };
    fs::create_dir_all(folder).map_err(failed)?;
    let mut in_use = HashSet::new();
    let missing: Vec<(&Art, String)> = arts
        .iter()
        .map(|art| (art, thumbnail_name(&art.hash, THUMBNAIL_SIZE)))
        // The hash comes from the database; one that is not a hash never names a file.
        .filter(|(_, name)| is_thumbnail_name(name))
        .filter(|(_, name)| in_use.insert(name.clone()) && !is_made(&folder.join(name)))
        .collect();
    // Decoding is the slow part (about 5 ms for a 600 px cover); half the cores leave the
    // rest of the machine, and the music, alone.
    let workers = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
    let next = AtomicUsize::new(0);
    let written: Result<(), String> = std::thread::scope(|scope| {
        let work = || -> Result<(), String> {
            loop {
                let Some((art, name)) = missing.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    return Ok(());
                };
                if stopped() {
                    return Ok(());
                }
                // A decoder that panics on a strange file costs that thumbnail, not the scan.
                let made = std::panic::catch_unwind(AssertUnwindSafe(|| thumbnail(art)));
                let Some(jpeg) = made.ok().flatten() else {
                    continue;
                };
                // Written under a temporary name first, so a crash never leaves half a thumbnail;
                // the process id keeps two running copies of Calando apart.
                let part = folder.join(format!("{name}.{}.part", std::process::id()));
                fs::write(&part, jpeg).map_err(failed)?;
                fs::rename(&part, folder.join(name)).map_err(failed)?;
                new_thumbnails
                    .lock()
                    .expect("thumbnails")
                    .push(art.hash.clone());
            }
        };
        let threads: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
        threads.into_iter().try_for_each(|t| {
            t.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    });
    written?;
    if clean && !stopped() {
        delete_unused(folder, &in_use);
    }
    Ok(())
}

/// The art decoded from its original at `size` px on its longer side, RGBA row by row, with
/// its width and height: for big art such as the album page header (docs/design.md section 16).
pub fn read_big(art: &Art, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let pixels = decoded(art)?
        .resize(size, size, FilterType::Triangle)
        .to_rgba8();
    Some((pixels.width(), pixels.height(), pixels.into_raw()))
}

fn thumbnail(art: &Art) -> Option<Vec<u8>> {
    let small = decoded(art)?
        .resize(THUMBNAIL_SIZE, THUMBNAIL_SIZE, FilterType::Triangle)
        .to_rgb8();
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(Cursor::new(&mut jpeg), JPEG_QUALITY)
        .encode_image(&small)
        .ok()?;
    Some(jpeg)
}

fn decoded(art: &Art) -> Option<image::DynamicImage> {
    let bytes = match &art.source {
        Source::Embedded(path) => scan::embedded_art(path)?,
        Source::Image(path) => read_image(path)?,
    };
    // The file changed since the scan hashed it; the next scan makes the right one.
    if hash(&bytes) != art.hash {
        return None;
    }
    decode(&bytes)
}

/// An artist's photo from its file, cut to a square of `size` px, RGBA row by row.
pub fn read_photo(path: &Path, size: u32) -> Option<Vec<u8>> {
    let photo = decode(&read_image(path)?)?;
    let (width, height) = (photo.width(), photo.height());
    // Cut before it is resized: a long thin image grown to `size` wide would fill the memory.
    let side = width.min(height);
    let photo = photo
        .crop_imm((width - side) / 2, (height - side) / 2, side, side)
        .resize_exact(size, size, FilterType::Triangle);
    Some(photo.to_rgba8().into_raw())
}

fn decode(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits);
    reader.decode().ok()
}

/// A thumbnail's pixels, RGBA row by row, with its width and height; `None` when the file is
/// missing or is not a thumbnail of the size made here.
pub fn read_thumbnail(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = fs::read(path).ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(THUMBNAIL_SIZE);
    limits.max_image_height = Some(THUMBNAIL_SIZE);
    let mut reader = ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Jpeg);
    reader.limits(limits);
    let pixels = reader.decode().ok()?.to_rgba8();
    Some((pixels.width(), pixels.height(), pixels.into_raw()))
}

/// An empty file is what a power cut can leave; it is made again.
fn is_made(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.len() > 0)
}

/// Deletes only files named like a thumbnail, and temporary files over an hour old (another
/// running Calando may be writing a newer one), so a cache folder set to the wrong place never
/// loses anything else.
fn delete_unused(folder: &Path, in_use: &HashSet<String>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        let unused = is_thumbnail_name(name) && !in_use.contains(name);
        let stale = is_temporary_name(name)
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > TEMPORARY_FOR));
        if is_file && (unused || stale) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

const TEMPORARY_FOR: std::time::Duration = std::time::Duration::from_secs(3600);

/// `<thumbnail name>.<process id>.part`
fn is_temporary_name(name: &str) -> bool {
    name.strip_suffix(".part")
        .and_then(|n| n.rsplit_once('.'))
        .is_some_and(|(thumbnail, pid)| {
            is_thumbnail_name(thumbnail)
                && !pid.is_empty()
                && pid.bytes().all(|b| b.is_ascii_digit())
        })
}

fn is_thumbnail_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg") else {
        return false;
    };
    let Some((hash, size)) = stem.split_once('-') else {
        return false;
    };
    hash.len() == 64
        && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && !size.is_empty()
        && size.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_art(width: u32, height: u32) -> (Art, PathBuf) {
        let folder = std::env::temp_dir().join(format!(
            "calando-art-test-{}-{width}x{height}",
            std::process::id()
        ));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("cover.png");
        image::RgbImage::new(width, height).save(&path).unwrap();
        let art = Art {
            hash: hash(&fs::read(&path).unwrap()),
            source: Source::Image(path),
        };
        (art, folder)
    }

    #[test]
    fn an_image_wider_than_the_limit_gets_no_thumbnail() {
        let (art, folder) = png_art(MAX_IMAGE_SIDE + 1, 1);
        let made = thumbnail(&art);
        let _ = fs::remove_dir_all(folder);
        assert_eq!(made, None);
    }

    #[test]
    fn an_image_at_the_limit_gets_a_thumbnail() {
        let (art, folder) = png_art(MAX_IMAGE_SIDE, 1);
        let made = thumbnail(&art);
        let _ = fs::remove_dir_all(folder);
        assert!(made.is_some());
    }

    #[test]
    fn only_names_shaped_like_thumbnails_count_as_thumbnails() {
        let hash = "0123456789abcdef".repeat(4);
        assert!(is_thumbnail_name(&format!("{hash}-160.jpg")));
        assert!(is_thumbnail_name(&format!("{hash}-320.jpg")));
        assert!(!is_thumbnail_name(&format!("{hash}-160.jpg.123.part")));
        assert!(is_temporary_name(&format!("{hash}-160.jpg.123.part")));
        assert!(!is_temporary_name(&format!("{hash}-160.jpg.part")));
        assert!(!is_temporary_name("notes.txt.123.part"));
        assert!(!is_thumbnail_name(&format!("{hash}-160.png")));
        assert!(!is_thumbnail_name(&format!("{hash}-.jpg")));
        assert!(!is_thumbnail_name(&format!(
            "{}-160.jpg",
            hash.to_uppercase()
        )));
        assert!(!is_thumbnail_name(&format!("{}-160.jpg", &hash[1..])));
        assert!(!is_thumbnail_name("cover.jpg"));
    }
}
