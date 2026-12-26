//! The technical details Track info and Album info show, read from the file when asked.

use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::probe::Probe;

use crate::gain;

#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    /// "FLAC", "MP3", "AAC", "ALAC", "Vorbis", "Opus", "WAV".
    pub format: String,
    pub sample_rate: Option<u32>,
    /// Only lossless formats have one.
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u32>,
    /// ReplayGain values as text: "-6.52 dB", "0.98".
    pub track_gain: Option<String>,
    pub track_peak: Option<String>,
    pub album_gain: Option<String>,
    pub album_peak: Option<String>,
}

pub fn read(path: &Path) -> Result<Details, String> {
    let file = Probe::open(path)
        .map_err(|e| format!("Could not open {}: {e}", path.display()))?
        .options(ParseOptions::new().read_cover_art(false))
        .guess_file_type()
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?
        .read()
        .map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let properties = file.properties();
    let bit_depth = properties.bit_depth();
    let format = match file.file_type() {
        FileType::Mpeg => "MP3".to_string(),
        FileType::Flac => "FLAC".to_string(),
        // lofty gives MP4 files a bit depth only for lossless audio, which in .m4a is ALAC.
        FileType::Mp4 if bit_depth.is_some() => "ALAC".to_string(),
        FileType::Mp4 => "AAC".to_string(),
        FileType::Vorbis => "Vorbis".to_string(),
        FileType::Opus => "Opus".to_string(),
        FileType::Wav => "WAV".to_string(),
        other => format!("{other:?}"),
    };
    let gains = gain::read(path).unwrap_or_default();
    let decibels = |v: Option<f32>| v.map(|v| format!("{v} dB"));
    let plain = |v: Option<f32>| v.map(|v| v.to_string());
    Ok(Details {
        format,
        sample_rate: properties.sample_rate(),
        bit_depth,
        bitrate_kbps: properties.audio_bitrate(),
        track_gain: decibels(gains.track),
        track_peak: plain(gains.track_peak),
        album_gain: decibels(gains.album),
        album_peak: plain(gains.album_peak),
    })
}

/// One line for an album: "FLAC 24-bit / 44.1 kHz", "MP3 / 44.1 kHz", or "Mixed formats".
/// Tracks of one format at different rates or depths give the format alone.
pub fn album_format(tracks: &[Details]) -> String {
    let Some(first) = tracks.first() else {
        return String::new();
    };
    if tracks.iter().any(|t| t.format != first.format) {
        return "Mixed formats".to_string();
    }
    let same = tracks
        .iter()
        .all(|t| t.sample_rate == first.sample_rate && t.bit_depth == first.bit_depth);
    match (same, first.sample_rate) {
        (true, Some(rate)) => {
            let depth = first
                .bit_depth
                .map(|d| format!(" {d}-bit"))
                .unwrap_or_default();
            format!("{}{depth} / {} kHz", first.format, f64::from(rate) / 1000.0)
        }
        _ => first.format.clone(),
    }
}
