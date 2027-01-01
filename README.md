# Calando

A private, local music player for Linux. It plays the music files on your own PC, and nothing about your listening leaves the machine.

*Calando* is the Italian music term for "getting quieter".

## Status

In development, and usable day to day on Linux. There is no packaged release yet; you build it yourself (see below).

**Works now:**

- Library from the folders you choose, updated as files change
- FLAC, MP3, M4A, Ogg, Opus and WAV, with gapless playback
- Albums, artists and tracks, with search as you type
- Queue, shuffle and repeat
- Playlists in folders, with `.m3u` import and export
- Play history and a Home page with your recent and most played music
- A page that lists problems in your files, such as missing tags or duplicates
- Full keyboard control and screen reader support

**Coming next:** a settings page, themes, shortcuts you can change, an equaliser, a sleep timer, and media keys. Until then, the music folders are set in the config file.

See `roadmap.md` for the whole plan and `docs/` for the design and the decisions behind it.

## Build it

You need a recent stable Rust and some system packages. On Debian:

```
sudo apt install build-essential pkg-config libasound2-dev libopus-dev libpipewire-0.3-dev libclang-dev libfontconfig-dev adwaita-icon-theme
```

Tell Calando where your music is, in `~/.config/calando/config.toml`:

```
music_folders = ["~/Music"]
```

Then build and start it:

```
cargo build --release
./target/release/calando
```

## Goals

- **Private:** no telemetry, no accounts. Online features are off by default and never see what you play.
- **Configurable the Linux way:** plain text settings in `~/.config/calando/`; theme files and key bindings you can change are planned.
- **Copes with messy files:** compilations, multiple artists, missing tags and art.
- **Lean:** low memory and CPU use, also with a large library.

## License

GPL-3.0. See `LICENSE`.
