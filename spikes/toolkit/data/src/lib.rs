use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const TOTAL_TRACKS: usize = 20_000;

pub struct Track {
    pub disc: u32,
    pub number: u32,
    pub title: String,
    pub artist: String,
    pub seconds: u32,
}

pub struct Album {
    pub id: usize,
    pub title: String,
    pub album_artist: Option<String>,
    pub year: u32,
    pub has_art: bool,
    pub compilation: bool,
    pub tracks: Vec<Track>,
}

impl Album {
    pub fn display_artist(&self) -> &str {
        if self.compilation {
            return "Various artists";
        }
        match &self.album_artist {
            Some(a) => a,
            None => self
                .tracks
                .first()
                .map(|t| t.artist.as_str())
                .filter(|a| !a.is_empty())
                .unwrap_or("Unknown artist"),
        }
    }

    pub fn disc_count(&self) -> u32 {
        self.tracks.iter().map(|t| t.disc).max().unwrap_or(1)
    }

    pub fn mixed_artists(&self) -> bool {
        self.tracks.windows(2).any(|w| w[0].artist != w[1].artist)
    }

    pub fn summary(&self) -> String {
        let total: u32 = self.tracks.iter().map(|t| t.seconds).sum();
        let (h, m) = (total / 3600, (total % 3600) / 60);
        let length = if h > 0 { format!("{h} h {m} min") } else { format!("{m} min") };
        let discs = self.disc_count();
        let n = self.tracks.len();
        if discs > 1 {
            format!("{discs} discs, {n} tracks, {length}")
        } else {
            format!("{n} tracks, {length}")
        }
    }

    pub fn art_path(&self) -> Option<PathBuf> {
        self.has_art.then(|| art_dir().join(format!("{:04}.jpg", self.id)))
    }
}

pub fn time(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn art_dir() -> PathBuf {
    std::env::var_os("SPIKE_ART_DIR").map(PathBuf::from).unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../test-data/toolkit-art")
    })
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo)
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.next() as usize % items.len()]
    }
}

const FIRST: &[&str] = &[
    "Anna", "Marek", "Lena", "Oscar", "Ines", "Tomas", "Nadia", "Felix", "Rosa", "Hugo",
    "Clara", "Viktor", "Mila", "Jonas", "Elena", "Pavel", "Sofia", "Leon", "Ida", "Emil",
];
const LAST: &[&str] = &[
    "Novak", "Berg", "Moreau", "Lind", "Costa", "Weiss", "Horvat", "Bianchi", "Dahl", "Kral",
    "Santos", "Fischer", "Varga", "Holm", "Rossi", "Brandt", "Sato", "Keller", "Ortiz", "Lowe",
];
const BANDS: &[&str] = &[
    "The Quiet Rooms", "Northern Lights", "Paper Boats", "Velvet Static", "Low Tide",
    "Glass Harbour", "The Night Shift", "Copper Wire", "Slow Rivers", "Blue Hour",
];
const WORDS: &[&str] = &[
    "Morning", "Echoes", "Silver", "Distant", "Summer", "Rain", "Neon", "Hollow", "Golden",
    "Fields", "Midnight", "Light", "Shadows", "Ocean", "Winter", "Fire", "Paper", "Stars",
    "Quiet", "Roads", "Velvet", "Dreams", "Glass", "City",
];

fn phrase(rng: &mut Rng, words: usize) -> String {
    (0..words).map(|_| rng.pick(WORDS)).collect::<Vec<_>>().join(" ")
}

fn tracks(rng: &mut Rng, count: u32, artist: &str) -> Vec<Track> {
    (1..=count)
        .map(|number| Track {
            disc: 1,
            number,
            title: {
                let words = rng.range(1, 4) as usize;
                phrase(rng, words)
            },
            artist: artist.to_string(),
            seconds: rng.range(120, 420) as u32,
        })
        .collect()
}

fn messy_albums(rng: &mut Rng) -> Vec<Album> {
    let mut list = Vec::new();
    let mut add = |title: &str, artist: Option<&str>, year, has_art, tracks: Vec<Track>| {
        list.push(Album {
            id: list.len(),
            title: title.to_string(),
            album_artist: artist.map(str::to_string),
            year,
            has_art,
            compilation: false,
            tracks,
        });
    };
    add("夜明けの交差点", Some("青木さくら"), 2004, true, tracks(rng, 10, "青木さくら"));
    add("أغاني الصحراء البعيدة", Some("فرقة النور"), 2011, true, tracks(rng, 9, "فرقة النور"));
    add(
        "The Extraordinarily Long and Winding Title of an Album That Never Seems to End, Volume Two (Deluxe Remastered Anniversary Edition)",
        Some("Glass Harbour"),
        2016,
        true,
        tracks(rng, 12, "Glass Harbour"),
    );
    add("Untitled", None, 0, false, tracks(rng, 7, ""));

    let mut comp = Vec::new();
    let names = [
        "Take a Chance", "Don't Look Back (Forget the Rain)", "Red Balloons", "Neon Avenue",
        "Running Up the Hill", "Electric Dreams", "Summer Nights", "Heart of Glass",
    ];
    for disc in 1..=2 {
        for number in 1..=16 {
            let i = (disc * 16 + number) as usize;
            comp.push(Track {
                disc,
                number,
                title: names[i % names.len()].to_string(),
                artist: format!("{} {}", FIRST[i % FIRST.len()], LAST[(i * 7) % LAST.len()]),
                seconds: rng.range(200, 290) as u32,
            });
        }
    }
    list.push(Album {
        id: 4,
        title: "Best of the 80s".into(),
        album_artist: Some("Various artists".into()),
        year: 1998,
        has_art: true,
        compilation: true,
        tracks: comp,
    });
    list
}

pub fn generate() -> Vec<Album> {
    let mut rng = Rng(0x5EED);
    let mut albums = messy_albums(&mut rng);
    let mut total: usize = albums.iter().map(|a| a.tracks.len()).sum();
    while total < TOTAL_TRACKS {
        let artist = if rng.range(0, 3) == 0 {
            rng.pick(BANDS).to_string()
        } else {
            format!("{} {}", rng.pick(FIRST), rng.pick(LAST))
        };
        let count = (rng.range(8, 17) as usize).min(TOTAL_TRACKS - total) as u32;
        let words = rng.range(1, 4) as usize;
        let title = phrase(&mut rng, words);
        let year = rng.range(1960, 2026) as u32;
        albums.push(Album {
            id: albums.len(),
            title,
            album_artist: Some(artist.clone()),
            year,
            has_art: true,
            compilation: false,
            tracks: tracks(&mut rng, count, &artist),
        });
        total += count as usize;
    }
    albums
}

pub struct Theme {
    values: HashMap<String, String>,
}

impl Theme {
    pub fn load(path: &Path) -> Result<Theme, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read theme {}: {e}", path.display()))?;
        let values = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        Ok(Theme { values })
    }

    pub fn from_env() -> Result<(Theme, PathBuf), String> {
        let path = std::env::var_os("SPIKE_THEME").map(PathBuf::from).unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../themes/dark.theme")
        });
        Ok((Theme::load(&path)?, path))
    }

    pub fn str(&self, key: &str) -> &str {
        self.values
            .get(key)
            .unwrap_or_else(|| panic!("theme value missing: {key}"))
    }

    pub fn num(&self, key: &str) -> i32 {
        self.str(key)
            .parse()
            .unwrap_or_else(|_| panic!("theme value is not a number: {key}"))
    }

    pub fn space(&self, step: usize) -> i32 {
        self.str("space")
            .split_whitespace()
            .nth(step)
            .and_then(|v| v.parse().ok())
            .unwrap_or_else(|| panic!("theme space step missing: {step}"))
    }

    pub fn rgb(&self, key: &str) -> (u8, u8, u8) {
        let hex = self.str(key).trim_start_matches('#');
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).expect("colour as #RRGGBB");
        (byte(0), byte(2), byte(4))
    }
}

pub fn load_thumbnail(path: &Path, size: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::open(path).ok()?;
    let thumb = img.resize_to_fill(size, size, image::imageops::FilterType::Triangle);
    let rgba = thumb.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}
