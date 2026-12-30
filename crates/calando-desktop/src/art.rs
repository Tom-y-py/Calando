//! Album art thumbnails in memory (docs/design.md section 16): decoded from the disk cache on
//! a thread of their own, kept within a fixed budget, the one shown longest ago dropped first.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

use calando_core::control;
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Memory for thumbnails: about 160 at 160 px.
pub const BUDGET: usize = 16 << 20;

pub type Pixels = SharedPixelBuffer<Rgba8Pixel>;

pub enum Loaded {
    Pixels(Pixels),
    /// No thumbnail file yet: the scan has not made it.
    Missing,
    /// The file is there but is not a thumbnail.
    Broken,
}

#[derive(Default)]
struct Wanted {
    hashes: VecDeque<String>,
    quit: bool,
}

/// Decodes thumbnails in the order wished; a new wish list replaces the old one, so art for
/// cards that went off screen before it loaded is skipped.
pub struct Loader {
    wanted: Arc<(Mutex<Wanted>, Condvar)>,
}

impl Loader {
    /// Decodes the thumbnails in the disk cache.
    pub fn thumbnails(art_cache: PathBuf, done: impl Fn(String, Loaded) + Send + 'static) -> Self {
        let read = move |hash: &str| match control::read_thumbnail(&art_cache, hash) {
            Some((w, h, rgba)) => Loaded::Pixels(Pixels::clone_from_slice(&rgba, w, h)),
            None if control::thumbnail_file(&art_cache, hash).exists() => Loaded::Broken,
            None => Loaded::Missing,
        };
        Loader::start(read, done)
    }

    pub fn start(
        mut read: impl FnMut(&str) -> Loaded + Send + 'static,
        done: impl Fn(String, Loaded) + Send + 'static,
    ) -> Self {
        let wanted = Arc::new((Mutex::new(Wanted::default()), Condvar::new()));
        let shared = wanted.clone();
        std::thread::spawn(move || {
            let (lock, wake) = &*shared;
            loop {
                let hash = {
                    let mut w = lock.lock().expect("art wishes");
                    while w.hashes.is_empty() && !w.quit {
                        w = wake.wait(w).expect("art wishes");
                    }
                    if w.quit {
                        return;
                    }
                    w.hashes.pop_front().expect("a wish")
                };
                let loaded = read(&hash);
                done(hash, loaded);
            }
        });
        Loader { wanted }
    }

    pub fn want(&self, hashes: Vec<String>) {
        let (lock, wake) = &*self.wanted;
        lock.lock().expect("art wishes").hashes = hashes.into();
        wake.notify_one();
    }

    /// Asks for one before every other wish, without dropping them.
    pub fn want_first(&self, hash: String) {
        let (lock, wake) = &*self.wanted;
        lock.lock().expect("art wishes").hashes.push_front(hash);
        wake.notify_one();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        let (lock, wake) = &*self.wanted;
        lock.lock().expect("art wishes").quit = true;
        wake.notify_one();
    }
}

struct Entry {
    image: Image,
    bytes: usize,
    shown: u64,
}

/// Counts for the memory measurement of step 4.5.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub loaded: usize,
    pub dropped: usize,
    pub peak_bytes: usize,
}

#[derive(Default)]
pub struct Cache {
    images: HashMap<String, Entry>,
    bytes: usize,
    clock: u64,
    pub stats: Stats,
}

impl Cache {
    pub fn get(&self, hash: &str) -> Option<Image> {
        self.images.get(hash).map(|e| e.image.clone())
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.images.contains_key(hash)
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// These are on screen now.
    pub fn touch<'a>(&mut self, hashes: impl IntoIterator<Item = &'a str>) {
        self.clock += 1;
        for hash in hashes {
            if let Some(entry) = self.images.get_mut(hash) {
                entry.shown = self.clock;
            }
        }
    }

    /// Keeps the new thumbnail, then drops the ones shown longest ago until the budget holds;
    /// gives the image and the hashes dropped. One loaded for a row near the screen counts as
    /// never shown, so it goes before any on screen.
    pub fn insert(
        &mut self,
        hash: String,
        pixels: Pixels,
        on_screen: bool,
    ) -> (Image, Vec<String>) {
        let bytes = pixels.as_bytes().len();
        let image = Image::from_rgba8(pixels);
        self.clock += 1;
        if let Some(old) = self.images.insert(
            hash.clone(),
            Entry {
                image: image.clone(),
                bytes,
                shown: if on_screen { self.clock } else { 0 },
            },
        ) {
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        self.stats.loaded += 1;
        let mut dropped = Vec::new();
        while self.bytes > BUDGET {
            let Some(oldest) = self
                .images
                .iter()
                .filter(|(h, _)| **h != hash)
                .min_by_key(|(_, e)| e.shown)
                .map(|(h, _)| h.clone())
            else {
                break;
            };
            let entry = self.images.remove(&oldest).expect("present");
            self.bytes -= entry.bytes;
            self.stats.dropped += 1;
            dropped.push(oldest);
        }
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.bytes);
        (image, dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(side: u32) -> Pixels {
        Pixels::new(side, side)
    }

    #[test]
    fn the_one_shown_longest_ago_goes_first() {
        let mut cache = Cache::default();
        let per = 160 * 160 * 4;
        let fits = BUDGET / per;
        for n in 0..fits {
            cache.insert(format!("h{n}"), pixels(160), true);
        }
        cache.touch(["h0"]);
        let (_, dropped) = cache.insert("new".into(), pixels(160), true);
        assert_eq!(dropped, vec!["h1".to_string()]);
        assert!(cache.contains("h0") && cache.contains("new"));
        assert!(cache.bytes() <= BUDGET);
        assert_eq!(cache.stats.dropped, 1);
    }

    #[test]
    fn a_thumbnail_bigger_than_the_budget_stays_alone() {
        let mut cache = Cache::default();
        cache.insert("small".into(), pixels(16), true);
        let (_, dropped) = cache.insert("huge".into(), pixels(2100), true);
        assert_eq!(dropped, vec!["small".to_string()]);
        assert!(cache.contains("huge"));
    }

    #[test]
    fn art_near_the_screen_goes_before_art_on_it() {
        let mut cache = Cache::default();
        let per = 160 * 160 * 4;
        for n in 0..BUDGET / per - 1 {
            cache.insert(format!("on{n}"), pixels(160), true);
        }
        cache.insert("near".into(), pixels(160), false);
        let (_, dropped) = cache.insert("on-last".into(), pixels(160), true);
        assert_eq!(dropped, vec!["near".to_string()]);
    }
}
