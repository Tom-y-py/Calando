//! Volume levelling from ReplayGain tags, and the volume curve.

use std::path::Path;

use lofty::config::ParseOptions;
use lofty::file::TaggedFileExt;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};

use crate::config::Levelling;

/// The factor a file's samples are multiplied by. 1.0 when levelling is off or the file has
/// no ReplayGain value for it.
pub fn level(path: &Path, levelling: Levelling) -> f32 {
    if levelling == Levelling::Off {
        return 1.0;
    }
    read(path).map_or(1.0, |values| factor(values.choose(levelling)))
}

/// The factor for a volume slider position, 0 to 100 percent: the cube, as PipeWire's and
/// PulseAudio's sliders use, so the steps sound even. 100% is exactly 1.
pub fn volume(percent: u8) -> f32 {
    let v = f32::from(percent.min(100)) / 100.0;
    v * v * v
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Values {
    pub track: Option<f32>,
    pub track_peak: Option<f32>,
    pub album: Option<f32>,
    pub album_peak: Option<f32>,
}

impl Values {
    /// A gain in dB with its peak, if known.
    fn choose(&self, levelling: Levelling) -> Option<(f32, Option<f32>)> {
        let track = self.track.map(|g| (g, self.track_peak));
        match levelling {
            Levelling::Off => None,
            Levelling::Track => track,
            Levelling::Album => self
                .album
                .map(|g| (g, self.album_peak.or(self.track_peak)))
                .or(track),
        }
    }

    fn add(&mut self, tag: &Tag) {
        let number = |key| tag.get_string(key).and_then(decibels);
        // Opus: Q7.8 dB against -23 LUFS; ReplayGain's reference level is 5 dB louder.
        let r128 = |key| {
            tag.get_string(key)
                .and_then(|s| s.trim().parse::<i16>().ok())
                .map(|q| f32::from(q) / 256.0 + 5.0)
        };
        self.track = self
            .track
            .or_else(|| number(ItemKey::ReplayGainTrackGain))
            .or_else(|| r128(ItemKey::R128TrackGain));
        self.album = self
            .album
            .or_else(|| number(ItemKey::ReplayGainAlbumGain))
            .or_else(|| r128(ItemKey::R128AlbumGain));
        self.track_peak = self
            .track_peak
            .or_else(|| number(ItemKey::ReplayGainTrackPeak));
        self.album_peak = self
            .album_peak
            .or_else(|| number(ItemKey::ReplayGainAlbumPeak));
    }
}

pub(crate) fn read(path: &Path) -> Option<Values> {
    let file = Probe::open(path)
        .ok()?
        .options(
            ParseOptions::new()
                .read_cover_art(false)
                .read_properties(false),
        )
        .guess_file_type()
        .ok()?
        .read()
        .ok()?;
    let mut values = Values::default();
    for tag in file.tags() {
        values.add(tag);
    }
    Some(values)
}

/// "-6.52 dB", "+1.2 dB" or "0.98".
fn decibels(text: &str) -> Option<f32> {
    let text = text.trim();
    let number = text
        .strip_suffix("dB")
        .or_else(|| text.strip_suffix("db"))
        .or_else(|| text.strip_suffix("DB"))
        .unwrap_or(text);
    number.trim().parse::<f32>().ok().filter(|n| n.is_finite())
}

/// A gain kept low enough that the peak cannot go over full scale. With no peak known, a
/// gain only makes the sound quieter: raising it could clip.
fn factor(chosen: Option<(f32, Option<f32>)>) -> f32 {
    let Some((gain, peak)) = chosen else {
        return 1.0;
    };
    let factor = 10f32.powf(gain / 20.0);
    match peak {
        Some(peak) if peak > 0.0 => factor.min(1.0 / peak),
        _ => factor.min(1.0),
    }
}

/// The output gain in an Opus header ("OpusHead"; Q7.8 dB at bytes 16-17), which libopus
/// leaves to the player and every Opus file's level depends on.
pub fn opus_header(extra: &[u8]) -> f32 {
    match extra {
        [
            b'O',
            b'p',
            b'u',
            b's',
            b'H',
            b'e',
            b'a',
            b'd',
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            _,
            lo,
            hi,
            ..,
        ] => {
            let q = i16::from_le_bytes([*lo, *hi]);
            10f32.powf(f32::from(q) / 256.0 / 20.0)
        }
        _ => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_are_read_with_or_without_the_unit() {
        assert_eq!(decibels("-6.52 dB"), Some(-6.52));
        assert_eq!(decibels("+1.20 dB"), Some(1.2));
        assert_eq!(decibels(" -3 db "), Some(-3.0));
        assert_eq!(decibels("0.988"), Some(0.988));
        assert_eq!(decibels("loud"), None);
        assert_eq!(decibels("NaN"), None);
    }

    #[test]
    fn album_falls_back_to_track_values() {
        let both = Values {
            track: Some(-6.0),
            track_peak: Some(0.5),
            album: Some(-3.0),
            album_peak: Some(0.6),
        };
        assert_eq!(both.choose(Levelling::Album), Some((-3.0, Some(0.6))));
        assert_eq!(both.choose(Levelling::Track), Some((-6.0, Some(0.5))));
        assert_eq!(both.choose(Levelling::Off), None);
        let track_only = Values {
            track: Some(-6.0),
            ..Values::default()
        };
        assert_eq!(track_only.choose(Levelling::Album), Some((-6.0, None)));
        let album_only = Values {
            album: Some(-3.0),
            ..Values::default()
        };
        assert_eq!(album_only.choose(Levelling::Track), None);
        let album_no_peak = Values {
            album: Some(2.0),
            track_peak: Some(0.9),
            ..Values::default()
        };
        assert_eq!(
            album_no_peak.choose(Levelling::Album),
            Some((2.0, Some(0.9)))
        );
    }

    #[test]
    fn the_peak_limits_a_gain_that_would_clip() {
        assert!((factor(Some((-6.0, Some(0.5)))) - 0.501_187).abs() < 1e-5);
        assert_eq!(factor(Some((6.0, Some(0.8)))), 1.25);
        assert_eq!(factor(Some((6.0, None))), 1.0, "no boost without a peak");
        assert!((factor(Some((-6.0, None))) - 0.501_187).abs() < 1e-5);
        assert_eq!(factor(None), 1.0);
    }

    #[test]
    fn opus_r128_gains_are_on_the_replaygain_scale() {
        let mut tag = Tag::new(lofty::tag::TagType::VorbisComments);
        tag.insert_text(ItemKey::R128TrackGain, "-1280".to_string());
        let mut values = Values::default();
        values.add(&tag);
        assert_eq!(values.track, Some(0.0));
    }

    #[test]
    fn the_opus_header_gain_is_read() {
        let mut head = b"OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00".to_vec();
        head.extend_from_slice(&(-1536i16).to_le_bytes());
        head.push(0);
        assert!((opus_header(&head) - 0.501_187).abs() < 1e-5, "-6 dB");
        head[16..18].copy_from_slice(&0i16.to_le_bytes());
        assert_eq!(opus_header(&head), 1.0);
        assert_eq!(opus_header(b"fLaC"), 1.0);
    }

    #[test]
    fn the_volume_curve_is_exact_at_the_ends() {
        assert_eq!(volume(100), 1.0);
        assert_eq!(volume(0), 0.0);
        assert_eq!(volume(50), 0.125);
        assert_eq!(volume(200), 1.0);
    }
}
