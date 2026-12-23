use image::{Rgb, RgbImage};

const SIZE: u32 = 600;

fn main() {
    let dir = spike_data::art_dir();
    std::fs::create_dir_all(&dir).expect("create art folder");
    let albums = spike_data::generate();
    let mut made = 0;
    for album in &albums {
        let Some(path) = album.art_path() else { continue };
        if path.exists() {
            continue;
        }
        let seed = album.id as u32;
        let (r, g, b) = ((seed * 67) % 200 + 30, (seed * 131) % 200 + 30, (seed * 197) % 200 + 30);
        let mut noise = seed.wrapping_mul(2654435761) | 1;
        let img = RgbImage::from_fn(SIZE, SIZE, |x, y| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let grain = (noise % 24) as u32;
            let shade = |c: u32, t: u32| ((c * (SIZE + t) / (2 * SIZE)) + grain).min(255) as u8;
            Rgb([shade(r, x), shade(g, y), shade(b, SIZE - x / 2)])
        });
        img.save_with_format(&path, image::ImageFormat::Jpeg).expect("write art");
        made += 1;
    }
    println!(
        "{} albums, {} tracks; made {made} art files in {}",
        albums.len(),
        albums.iter().map(|a| a.tracks.len()).sum::<usize>(),
        dir.display()
    );
}
