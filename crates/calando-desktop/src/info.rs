//! What the Album info and Track info dialogs show (docs/design.md section 2). Reading format
//! details opens the files, so callers run these off the window thread.

use calando_core::Track;
use calando_core::control::{self, Album, Details, Entry};

pub struct Info {
    pub heading: String,
    pub fields: Vec<(String, String)>,
    /// Track info only.
    pub path: String,
}

pub fn track(track: &Track) -> Info {
    let mut fields = vec![
        ("Title".to_string(), track.title.clone()),
        ("Artist".to_string(), control::artist_text(track)),
    ];
    if let Some(album) = &track.album {
        fields.push(("Album".to_string(), album.clone()));
    }
    if !track.path.exists() {
        fields.push(("Format".to_string(), "File missing".to_string()));
    } else {
        match control::details(&track.path) {
            Ok(d) => {
                fields.push((
                    "Format".to_string(),
                    control::album_format(std::slice::from_ref(&d)),
                ));
                if let Some(rate) = d.bitrate_kbps {
                    fields.push(("Bitrate".to_string(), kbps(rate)));
                }
                gains(
                    &mut fields,
                    [
                        ("Track gain", &d.track_gain),
                        ("Track peak", &d.track_peak),
                        ("Album gain", &d.album_gain),
                        ("Album peak", &d.album_peak),
                    ],
                );
            }
            Err(_) => fields.push(("Format".to_string(), "Could not be read".to_string())),
        }
    }
    Info {
        heading: "Track info".to_string(),
        fields,
        path: track.path.display().to_string(),
    }
}

/// A playlist's track whose file is gone: what was last known of it.
pub fn missing(entry: &Entry) -> Info {
    Info {
        heading: "Track info".to_string(),
        fields: vec![
            ("Title".to_string(), entry.title.clone()),
            ("Artist".to_string(), entry.artists.join(", ")),
            ("Format".to_string(), "File missing".to_string()),
        ],
        path: entry.path.display().to_string(),
    }
}

pub fn album(album: &Album, tracks: &[Track]) -> Info {
    let mut fields = vec![
        ("Album".to_string(), album.title.clone()),
        ("Artist".to_string(), album.artist.clone()),
    ];
    if let Some(year) = album.year {
        fields.push(("Year".to_string(), year.to_string()));
    }
    fields.push(("Tracks".to_string(), control::totals(album, tracks)));
    let details: Vec<Details> = album
        .tracks
        .iter()
        .filter_map(|&t| control::details(&tracks[t].path).ok())
        .collect();
    if details.is_empty() {
        fields.push(("Format".to_string(), "Could not be read".to_string()));
    } else {
        fields.push(("Format".to_string(), control::album_format(&details)));
        let rates: Vec<u32> = details.iter().filter_map(|d| d.bitrate_kbps).collect();
        if let (Some(&low), Some(&high)) = (rates.iter().min(), rates.iter().max()) {
            let text = match low == high {
                true => kbps(low),
                false => format!("{} to {}", kbps(low), kbps(high)),
            };
            fields.push(("Bitrate".to_string(), text));
        }
        let first =
            |pick: fn(&Details) -> &Option<String>| details.iter().find_map(|d| pick(d).clone());
        gains(
            &mut fields,
            [
                ("Album gain", &first(|d| &d.album_gain)),
                ("Album peak", &first(|d| &d.album_peak)),
            ],
        );
    }
    Info {
        heading: "Album info".to_string(),
        fields,
        path: String::new(),
    }
}

/// ReplayGain values the file has; "None" when it has none of them.
fn gains<const N: usize>(fields: &mut Vec<(String, String)>, values: [(&str, &Option<String>); N]) {
    let mut any = false;
    for (label, value) in values {
        if let Some(value) = value {
            fields.push((label.to_string(), value.clone()));
            any = true;
        }
    }
    if !any {
        fields.push(("ReplayGain".to_string(), "None".to_string()));
    }
}

fn kbps(rate: u32) -> String {
    format!("{} kbps", crate::thousands(rate as usize))
}
