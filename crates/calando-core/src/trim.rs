//! Encoder priming and padding in MP4 files (AAC), which Symphonia leaves in: the
//! `iTunSMPB` tag or the edit list says which part of the decoded sound is the track.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::formats::FormatReader;
use symphonia::core::meta::RawValue;
use symphonia::core::units::Timestamp;

/// The part of a file's decoded frames that is its sound, at the file's own sample rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trim {
    /// Frames to drop at the start.
    pub start: u64,
    /// Frames to keep after those; `None` keeps everything to the end.
    pub length: Option<u64>,
}

impl Trim {
    /// The first frame after the sound.
    pub fn end(&self) -> u64 {
        self.length
            .map_or(u64::MAX, |l| self.start.saturating_add(l))
    }
}

/// A moov box larger than this is not read: real ones are a few megabytes at most.
const MAX_MOOV: u64 = 64 << 20;

/// The trim of an MP4 file's track, or none for other formats. The edit list comes first when
/// it counts in whole frames: the muxer wrote it, while a tag may have been copied from another
/// file. Then the iTunSMPB tag, exact in frames, then an edit list in coarser units. A value
/// that would leave no sound, or drop more than a second at either end, is ignored: a wrong
/// tag must never silence a file.
pub fn read(path: &Path, format: &mut dyn FormatReader, track_id: u32, rate: u32) -> Trim {
    if format.format_info().short_name != "isomp4" {
        return Trim::default();
    }
    // Symphonia counts the track's length in its own time units.
    let total = format
        .tracks()
        .iter()
        .find(|t| t.id == track_id)
        .and_then(|t| {
            let span = Timestamp::new(i64::try_from(t.num_frames?).ok()?);
            let seconds = t.time_base?.calc_time_saturating(span).as_secs_f64();
            Some((seconds * f64::from(rate)).round() as u64)
        });
    let usable = |trim: &Trim| sensible(trim, total, rate);
    let edit_list = read_moov(path)
        .and_then(|moov| from_moov(&moov, track_id, rate))
        .filter(|(trim, _)| usable(trim));
    if let Some((trim, true)) = edit_list {
        return trim;
    }
    itunsmpb(format)
        .and_then(|text| from_itunsmpb(&text, total))
        .filter(usable)
        .or(edit_list.map(|(trim, _)| trim))
        .unwrap_or_default()
}

/// Real priming and padding are a few thousand frames; more than a second is a broken value.
/// An end past the track's last frame is fine: decoding stops there anyway.
fn sensible(trim: &Trim, total: Option<u64>, rate: u32) -> bool {
    let second = u64::from(rate);
    trim.length != Some(0)
        && trim.start <= second
        && total.is_none_or(|total| trim.start < total && total - trim.end().min(total) <= second)
}

fn itunsmpb(format: &mut dyn FormatReader) -> Option<String> {
    let mut metadata = format.metadata();
    let revision = metadata.skip_to_latest()?;
    let tags = revision.media.tags.iter().chain(
        revision
            .per_track
            .iter()
            .flat_map(|t| t.metadata.tags.iter()),
    );
    for tag in tags {
        if tag
            .raw
            .key
            .eq_ignore_ascii_case("com.apple.iTunes:iTunSMPB")
            && let RawValue::String(text) = &tag.raw.value
        {
            return Some(text.to_string());
        }
    }
    None
}

/// " 00000000 00000840 000001CA 00000000003F31F6 ...": delay, padding and the length of
/// the sound, in hexadecimal frames. A length of 0 means it was not written; then it is
/// what the track holds less the delay and padding.
pub fn from_itunsmpb(text: &str, total: Option<u64>) -> Option<Trim> {
    let fields: Vec<&str> = text.split_whitespace().collect();
    if fields.len() < 4 {
        return None;
    }
    let hex = |s: &str| u64::from_str_radix(s, 16).ok();
    let (delay, padding, length) = (hex(fields[1])?, hex(fields[2])?, hex(fields[3])?);
    let length = match length {
        0 => total?.checked_sub(delay)?.checked_sub(padding)?,
        n => n,
    };
    Some(Trim {
        start: delay,
        length: Some(length),
    })
}

/// Reads the top-level moov box, wherever it sits in the file.
fn read_moov(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let file_len = file.metadata().ok()?.len();
    let mut at = 0u64;
    while at + 8 <= file_len {
        file.seek(SeekFrom::Start(at)).ok()?;
        let mut head = [0u8; 16];
        file.read_exact(&mut head[..8]).ok()?;
        let mut size = u64::from(u32::from_be_bytes(head[..4].try_into().ok()?));
        let mut header = 8;
        if size == 1 {
            file.read_exact(&mut head[8..]).ok()?;
            size = u64::from_be_bytes(head[8..].try_into().ok()?);
            header = 16;
        } else if size == 0 {
            size = file_len - at;
        }
        if size < header {
            return None;
        }
        if &head[4..8] == b"moov" {
            let body = size - header;
            if body > MAX_MOOV || at + size > file_len {
                return None;
            }
            let mut moov = vec![0u8; body as usize];
            file.read_exact(&mut moov).ok()?;
            return Some(moov);
        }
        at = at.checked_add(size)?;
    }
    None
}

/// The boxes directly inside `data`, as (type, body).
fn boxes(data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let head = data.get(at..at + 8)?;
        let mut size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        let mut header = 8;
        if size == 1 {
            size = usize::try_from(u64::from_be_bytes(
                data.get(at + 8..at + 16)?.try_into().ok()?,
            ))
            .ok()?;
            header = 16;
        } else if size == 0 {
            size = data.len() - at;
        }
        let end = at.checked_add(size)?;
        let body = data.get(at.checked_add(header)?..end)?;
        let kind = &head[4..8];
        at = end;
        Some((kind, body))
    })
}

fn child<'a>(data: &'a [u8], kind: &[u8]) -> Option<&'a [u8]> {
    boxes(data).find(|(k, _)| *k == kind).map(|(_, body)| body)
}

fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn be_u64(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// The timescale of an mvhd or mdhd box.
fn timescale(full_box: &[u8]) -> Option<u64> {
    let at = if *full_box.first()? == 1 { 20 } else { 12 };
    Some(u64::from(be_u32(full_box, at)?)).filter(|&t| t > 0)
}

fn track_id(tkhd: &[u8]) -> Option<u32> {
    be_u32(tkhd, if *tkhd.first()? == 1 { 20 } else { 12 })
}

/// (segment duration, media time) of each entry; a media time of -1 is an empty edit.
fn edits(elst: &[u8]) -> Option<Vec<(u64, i64)>> {
    let version = *elst.first()?;
    let count = be_u32(elst, 4)? as usize;
    let size = if version == 1 { 20 } else { 12 };
    if elst.len() < count.checked_mul(size)?.checked_add(8)? {
        return None;
    }
    Some(
        (0..count)
            .filter_map(|i| {
                let at = 8 + i * size;
                if version == 1 {
                    Some((be_u64(elst, at)?, be_u64(elst, at + 8)? as i64))
                } else {
                    Some((
                        u64::from(be_u32(elst, at)?),
                        i64::from(be_u32(elst, at + 4)? as i32),
                    ))
                }
            })
            .collect(),
    )
}

/// The trim from the edit list of the track with `track_id`, and whether its units are whole
/// frames, so nothing was rounded. Only the common case counts: one edit that plays the
/// media, maybe after empty ones (silence before it, ignored here).
pub fn from_moov(moov: &[u8], track_id: u32, rate: u32) -> Option<(Trim, bool)> {
    let movie_scale = timescale(child(moov, b"mvhd")?)?;
    let trak = boxes(moov)
        .filter(|(k, _)| *k == b"trak")
        .map(|(_, body)| body)
        .find(|trak| child(trak, b"tkhd").and_then(self::track_id) == Some(track_id))?;
    let media_scale = timescale(child(child(trak, b"mdia")?, b"mdhd")?)?;
    let list = edits(child(child(trak, b"edts")?, b"elst")?)?;
    let mut playing = list.iter().filter(|(_, media_time)| *media_time != -1);
    let &(duration, media_time) = playing.next()?;
    if playing.next().is_some() || media_time < 0 {
        return None;
    }
    let to_frames = |value: u64, scale: u64, extra: u64| -> Option<u64> {
        let frames = u128::from(value) * u128::from(rate) + u128::from(extra);
        u64::try_from(frames / u128::from(scale)).ok()
    };
    let trim = Trim {
        start: to_frames(media_time as u64, media_scale, media_scale / 2)?,
        // Rounded up: in coarse units a few frames of padding may play, but no sound is cut.
        // A duration of 0 means the edit lasts as long as the media.
        length: match duration {
            0 => None,
            d => Some(to_frames(d, movie_scale, movie_scale - 1)?),
        },
    };
    let exact = u64::from(rate) % movie_scale == 0 && u64::from(rate) % media_scale == 0;
    Some((trim, exact))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    /// An mvhd or mdhd body, version 0, with the timescale where both keep it.
    fn header(scale: u32) -> Vec<u8> {
        let mut body = vec![0u8; 12];
        body.extend_from_slice(&scale.to_be_bytes());
        body.extend_from_slice(&[0u8; 8]);
        body
    }

    fn tkhd(id: u32) -> Vec<u8> {
        let mut body = vec![0u8; 12];
        body.extend_from_slice(&id.to_be_bytes());
        body.extend_from_slice(&[0u8; 8]);
        mp4_box(b"tkhd", &body)
    }

    fn elst_v0(entries: &[(u32, i32)]) -> Vec<u8> {
        let mut body = vec![0u8; 4];
        body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (duration, media_time) in entries {
            body.extend_from_slice(&duration.to_be_bytes());
            body.extend_from_slice(&media_time.to_be_bytes());
            body.extend_from_slice(&[0, 1, 0, 0]);
        }
        mp4_box(b"elst", &body)
    }

    fn elst_v1(entries: &[(u64, i64)]) -> Vec<u8> {
        let mut body = vec![1u8, 0, 0, 0];
        body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for (duration, media_time) in entries {
            body.extend_from_slice(&duration.to_be_bytes());
            body.extend_from_slice(&media_time.to_be_bytes());
            body.extend_from_slice(&[0, 1, 0, 0]);
        }
        mp4_box(b"elst", &body)
    }

    fn trak(id: u32, media_scale: u32, elst: Option<Vec<u8>>) -> Vec<u8> {
        let mut body = tkhd(id);
        if let Some(elst) = elst {
            body.extend(mp4_box(b"edts", &elst));
        }
        body.extend(mp4_box(b"mdia", &mp4_box(b"mdhd", &header(media_scale))));
        mp4_box(b"trak", &body)
    }

    fn moov_body(movie_scale: u32, traks: &[Vec<u8>]) -> Vec<u8> {
        let mut body = mp4_box(b"mvhd", &header(movie_scale));
        for trak in traks {
            body.extend_from_slice(trak);
        }
        body
    }

    #[test]
    fn itunsmpb_gives_delay_and_length() {
        let text = " 00000000 00000840 000001CA 00000000003F31F6 00000000 00000000";
        assert_eq!(
            from_itunsmpb(text, None),
            Some(Trim {
                start: 0x840,
                length: Some(0x3F31F6)
            })
        );
    }

    #[test]
    fn itunsmpb_without_length_uses_the_padding() {
        let text = " 00000000 00000400 00000100 0000000000000000";
        assert_eq!(
            from_itunsmpb(text, Some(10_000)),
            Some(Trim {
                start: 0x400,
                length: Some(10_000 - 0x400 - 0x100)
            })
        );
        assert_eq!(from_itunsmpb(text, None), None);
        assert_eq!(from_itunsmpb(text, Some(100)), None);
    }

    #[test]
    fn broken_itunsmpb_is_ignored() {
        assert_eq!(from_itunsmpb("", None), None);
        assert_eq!(from_itunsmpb(" 00000000 00000840 000001CA", None), None);
        assert_eq!(
            from_itunsmpb(" 00000000 zz 000001CA 00000000003F31F6", None),
            None
        );
    }

    #[test]
    fn edit_list_skips_the_priming_and_ends_the_sound() {
        let moov = moov_body(
            44100,
            &[trak(1, 44100, Some(elst_v0(&[(1_323_001, 1024)])))],
        );
        assert_eq!(
            from_moov(&moov, 1, 44100),
            Some((
                Trim {
                    start: 1024,
                    length: Some(1_323_001)
                },
                true
            ))
        );
    }

    #[test]
    fn edit_list_values_are_converted_to_the_sample_rate() {
        // Movie time in 1/600 s, media time at half the rate (HE-AAC's core rate).
        let moov = moov_body(600, &[trak(1, 22050, Some(elst_v0(&[(600, 1056)])))]);
        assert_eq!(
            from_moov(&moov, 1, 44100),
            Some((
                Trim {
                    start: 2112,
                    length: Some(44100)
                },
                false
            ))
        );
    }

    #[test]
    fn a_coarse_edit_list_length_is_rounded_up() {
        // 1001 ms at 44.1 kHz is 44144.1 frames.
        let moov = moov_body(1000, &[trak(1, 44100, Some(elst_v0(&[(1001, 0)])))]);
        assert_eq!(
            from_moov(&moov, 1, 44100),
            Some((
                Trim {
                    start: 0,
                    length: Some(44145)
                },
                false
            ))
        );
    }

    #[test]
    fn version_1_edit_list_and_empty_edits_before_it() {
        let elst = elst_v1(&[(500, -1), (88_200, 2112)]);
        let moov = moov_body(44100, &[trak(1, 44100, Some(elst))]);
        assert_eq!(
            from_moov(&moov, 1, 44100),
            Some((
                Trim {
                    start: 2112,
                    length: Some(88_200)
                },
                true
            ))
        );
    }

    #[test]
    fn duration_0_keeps_everything_after_the_start() {
        let moov = moov_body(44100, &[trak(1, 44100, Some(elst_v0(&[(0, 1024)])))]);
        assert_eq!(
            from_moov(&moov, 1, 44100),
            Some((
                Trim {
                    start: 1024,
                    length: None
                },
                true
            ))
        );
    }

    #[test]
    fn unusual_edit_lists_are_ignored() {
        let two = elst_v0(&[(1000, 1024), (1000, 5000)]);
        assert_eq!(
            from_moov(&moov_body(44100, &[trak(1, 44100, Some(two))]), 1, 44100),
            None
        );
        assert_eq!(
            from_moov(&moov_body(44100, &[trak(1, 44100, None)]), 1, 44100),
            None
        );
        let mut short = elst_v0(&[(1000, 1024)]);
        short.truncate(short.len() - 4);
        assert_eq!(
            from_moov(&moov_body(44100, &[trak(1, 44100, Some(short))]), 1, 44100),
            None
        );
        assert_eq!(from_moov(&[1, 2, 3], 1, 44100), None);
    }

    #[test]
    fn the_track_is_found_by_its_id() {
        let traks = [
            trak(1, 44100, Some(elst_v0(&[(5000, 0)]))),
            trak(2, 44100, Some(elst_v0(&[(7000, 1024)]))),
        ];
        let moov = moov_body(44100, &traks);
        assert_eq!(
            from_moov(&moov, 2, 44100),
            Some((
                Trim {
                    start: 1024,
                    length: Some(7000)
                },
                true
            ))
        );
        assert_eq!(from_moov(&moov, 3, 44100), None);
    }

    #[test]
    fn values_that_would_cut_the_sound_are_not_used() {
        let ok = Trim {
            start: 1024,
            length: Some(5000),
        };
        assert!(sensible(&ok, Some(10_000), 44100));
        assert!(sensible(&ok, None, 44100));
        assert!(!sensible(
            &Trim {
                start: 1024,
                length: Some(0)
            },
            None,
            44100
        ));
        assert!(!sensible(
            &Trim {
                start: 44101,
                length: None
            },
            None,
            44100
        ));
        assert!(!sensible(
            &Trim {
                start: 2000,
                length: None
            },
            Some(2000),
            44100
        ));
    }

    #[test]
    fn a_length_far_short_of_the_track_is_not_used() {
        assert!(sensible(
            &Trim {
                start: 1024,
                length: None
            },
            Some(2000),
            44100
        ));
        // A tag copied from a 10 s track onto a 4 minute one.
        let copied = Trim {
            start: 2112,
            length: Some(441_000),
        };
        assert!(!sensible(&copied, Some(240 * 44100), 44100));
        // Rounding in a coarse edit list may end a few frames past the track.
        assert!(sensible(
            &Trim {
                start: 1024,
                length: Some(9000)
            },
            Some(10_000),
            44100
        ));
    }

    #[test]
    fn moov_is_found_after_mdat_and_past_a_64_bit_box() {
        let dir = std::env::temp_dir().join(format!("calando-trim-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("track.m4a");
        let moov = moov_body(44100, &[trak(1, 44100, Some(elst_v0(&[(9, 1024)])))]);
        let mut file = mp4_box(b"ftyp", b"M4A \0\0\0\0");
        let mdat = vec![7u8; 100];
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(b"mdat");
        file.extend_from_slice(&(16 + mdat.len() as u64).to_be_bytes());
        file.extend_from_slice(&mdat);
        file.extend(mp4_box(b"moov", &moov));
        std::fs::write(&path, &file).unwrap();
        let read = read_moov(&path);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(read, Some(moov));
    }
}
