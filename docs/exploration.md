# Calando: exploration summary

Status: exploration finished 2026-12-21. Input for the planning phase.

## What it is

Calando is a local music player for Linux that replaces Spotify. It plays music files stored on your own PC, and nothing about your listening leaves the machine. Think "Spotify, but the Linux way": private, configurable, extendable.

The name *calando* is the Italian music term for "getting quieter". It replaced the first name, Sotto, on 2026-12-22 (see "Name").

## Why

- Privacy. Spotify tracks listening data. Calando keeps everything local.
- Built to the owner's own needs and preferences, not an off-the-shelf player.
- Released as free software on GitHub, in case others like it.

## Core rules

1. **Nothing leaves your PC unless you switch it on.** No telemetry and no crash reports. Online features, such as fetching lyrics or album art, are off by default and clearly labelled. An online feature may reveal what you own (for example artist names), never what you play or when: requests go out in batches or when you ask, results are saved locally, and no accounts are needed.
2. **Configurable the Linux way.** Settings live in plain text files under `~/.config/calando/`. Looks can be changed with theme files. Key bindings can be changed.
3. **Keyboard and mouse both work.** Every action works with the mouse and has a key shortcut you can change.
4. **Lean.** Low memory and CPU use, also with a large library. A feature that makes Calando heavy needs a strong reason. Memory target while playing, with a 20,000-track library: at most 100 MB, ideally about 50 MB. Checked in the toolkit spike and kept as a test afterwards.

## Decisions and why

| Decision | Choice | Why |
|---|---|---|
| App shape | Desktop app first, terminal version later | Desktop and terminal are more comfortable than a browser, and a local app needs no server security. |
| Structure | A shared core with thin front-ends | The core does the library, queue and playback. The desktop and terminal front-ends only show things and send commands, so the terminal version costs only interface work. It also leaves room for a server later. |
| Process model | One app now, ready to become a background service later | A service adds a protocol, startup handling, a local socket to secure and harder packaging, for gains MPRIS mostly covers. Rule: front-ends talk to the core only through commands (play, next) and events (track changed, scan progress), never its internals. A socket can then be put in front of the same commands later without a rewrite. |
| Language | Rust | The strict compiler catches whole classes of bugs before the app runs. That suits a project where the owner directs and tests behaviour instead of reading code. It builds into one program that is easy to share, and its terminal tools (ratatui) are excellent. |
| Desktop toolkit | Open, decided by a spike | Candidates: GTK via gtk4-rs (plain GTK, **without** libadwaita, which limits theming), iced, Slint. The main tests are how well users can theme it and how much memory it uses. |
| Player core | Calando's own core, not mpd | mpd is a whole separate player with its own library and queue. Calando's main features (messy-file handling, album art order, problems view, play history, ratings, mixes) would fight its database or duplicate it, and it would bring back the background service we postponed. |
| Audio engine | Open, decided in planning | Candidates: GStreamer (gstreamer-rs) or Symphonia with a Rust audio output. It must play lossless files unchanged and play gapless. |
| Library | Watched folders, set in the config | The app picks up new files automatically through inotify, the Linux kernel feature that reports file changes. A manual rescan button is the backup. |
| Tags | Read only, at first | A tag editor is a big project of its own. Messy files are cleaned with an existing tool such as MusicBrainz Picard. |
| Main design problem | Messy files | It is the top complaint about every competitor (see `docs/competitors.md`), and the owner's own files are untidy. Album artist, compilations and multiple artists are handled from the start. |
| Album art | Embedded art first, then `cover.jpg` / `folder.jpg` in the album folder | Stale art caches are the cause of wrong or missing art in other players. Any cache must update when the file changes. |
| Library scanning | Audio files only, rescan only changed files, never freeze the window | Slow or stuck scans on big libraries are a common complaint. Progress is shown and files that fail are named. |
| Ratings, likes, play counts | Stored in Calando's own database, not in the files | Keeps the tags-read-only rule. A simple export makes sure this data is never lost. |
| Similar-song playback | Tag-based first, local audio analysis later | Spotify relies on data from millions of users. Matching on artist, genre and year tags is simple and private. Local audio analysis (for example Essentia) is an experiment for later. Online services are excluded because they break the privacy rule. |
| Desktop integration | MPRIS | MPRIS gives media keys, the Xfce panel controls and `playerctl` support. No tray icon and no track-change notifications for now. |
| License | GPL-3.0 | Anyone may use and change Calando, but shared changes must stay open. Nobody can ship a closed fork that quietly adds tracking. GTK, GStreamer and Symphonia are compatible. |
| Supply chain | cargo-audit, cargo-deny | They check crates for known vulnerabilities and incompatible licenses. Crates are also checked so that none sends data anywhere. |

## Scope

**First version**
- Library from watched folders, with an album view
- Search
- Home screen: recently played, recently added, most played
- Artist page: discography and top tracks from local play counts
- Queue, shuffle, playlists, playlist folders
- Play history, stored only locally (feeds the home screen and later stats)
- Equalizer and sleep timer
- Good playback quality: lossless and compressed files, gapless
- Volume levelling from ReplayGain tags
- A read-only "library problems" view: missing album, artist or art, duplicates
- Settings files plus a simple colour and font theme file
- MPRIS (media keys, panel controls)
- Key shortcuts you can change

**Later**
- Terminal version (ratatui)
- Liked songs, lyrics (local files first), crossfade
- Listening stats, stored only locally
- Local mixes in the style of Daily Mix and Discover Weekly, built from tags and play history, using only music you own
- Artist photos and bios: a local `artist.jpg` first, then Wikipedia/Wikidata when switched on
- New releases from artists you own: a weekly MusicBrainz check, when switched on
- Online lyrics: LRCLIB, fetched for the whole library in one batch, never per song as it plays
- Playlist sharing as a file you send yourself; songs matched by artist and title or MusicBrainz ID
- Advanced search syntax (for example `artist=Bach year<1990`); plain typing still works
- Smart playlists: saved searches that fill themselves
- CUE sheet support, if the owner's files turn out to have whole-album rips
- "Play one song, then keep going with similar ones", based on tags
- Podcasts and audiobooks
- Full layout theming

**Someday**
- Local audio analysis for better similar-song playback
- Plugins for community extensions
- Streaming to a phone and outside the home, through the owner's headless server. Preferred route: run Navidrome there and use existing phone apps, instead of building a streaming server
- Import of Spotify playlists and liked songs, for people switching over
- Social features (friend activity, shared playlists) peer-to-peer with end-to-end encryption, no central server

**Out of scope**
- A built-in tag editor (for now)
- Any online service that sees listening data
- Canvas videos, AI DJ
- Social features through the owner's server: the owner would broker all friends' traffic

## Name

Decided 2026-12-22: **Calando** ("getting quieter"). The first name, Sotto, was taken: `sotto` on crates.io (Rust's package registry) is a Linux speech-to-text tool, and two Linux apps on GitHub use it. They probably install a `sotto` command and config folder too, which would clash on the same machine. Calando was checked on crates.io (free), GitHub (about 25 small repos, no music software) and Debian (no package). Not checked: trademarks, Flathub, domains. Runners-up: Sordino, Larghetto, Niente.

## Phase 2 order

Decided 2026-12-22. The checklist is in `roadmap.md`.

1. **Name check, LICENSE, README, folder rename** come first. The name ends up in crate names, the repo and `~/.config/calando/`, so a clash would change every later step. The folder is easiest to rename before there is code.
2. **How we test and measure**, on paper. The spikes are tests, so the method comes first. Memory is measured as PSS (from `/proc/<pid>/smaps_rollup`), which counts shared libraries fairly. Desktop behaviour tests drive the app through the accessibility tree (AT-SPI), so "a test tool can drive it" is a toolkit criterion.
3. **Audio engine on paper, then the spike.** Open questions (Opus support in Symphonia, bit-perfect output) are answered before any code. The engine comes before the toolkit because it is the most basic choice and the hardest to undo, its pass/fail is objective, its memory use shows what is left for the window, and it affects packaging.
4. **Design in two passes, with Claude Design.**
   - Pass 1, before the toolkit spike: rough layout of the main screens plus a colour, font and spacing list. The spike then rebuilds one screen from it, so toolkits are judged on how close they get to the wanted look. It can run in parallel with the engine spike.
   - Pass 2, after the toolkit and theme format are chosen: the detailed design, within what the toolkit and theme file allow. It comes before the build plan, which needs the final screen list.
   - Both passes cover messy-data states (missing art, long or non-Latin names, compilations, empty library, scan progress, failed files) and keyboard use (visible focus, shortcut hints).
   - Caveat: if Claude Design exports HTML/CSS, that favours GTK, which styles widgets with a CSS subset. Keep that bias in mind when comparing toolkits.
5. **Config and theme format** after the toolkit, because the theme format depends on it (GTK uses CSS; iced and Slint need a mapped file). The colour and font list from design pass 1 is the starting point.
6. **Install method** after the engine and toolkit, because it depends on their dependencies.
7. **Build plan** last. Its first step builds the fake messy library and the scanner tests before scanner code. The spikes don't scan files, so the messy library isn't needed in Phase 2.

## Testing and measuring

Decided 2026-12-22 (Phase 2, step 2).

**Four kinds of test**

1. **Core tests** (`cargo test`): library, tags, queue and playlists against generated test files. Test names read like sentences, so results are readable without reading code.
2. **Behaviour scenarios** (Given/When/Then files, run with the `cucumber` crate, used for tests only and not shipped in the app). Scenarios are written together in the chat before a feature is built, approved by the owner, and then run as they are. Why: what the owner approves is exactly what runs. With plain Rust tests, approved English would be translated into code that the owner can't check without reading it. Steps stay concrete (numbers, names) so a sentence can't promise more than its check does. Small internal details stay plain Rust tests.
3. **Desktop UI tests** through the accessibility tree (AT-SPI, for example with dogtail). A toolkit that a test tool can't drive is out of the toolkit spike (hard rule). Why: otherwise UI behaviour can only be checked by hand, and screen readers get support as a side effect. They run locally at first; CI later.
4. **Audio checks, measured:** play a file, record what reaches PipeWire with `pw-record`, and compare it sample by sample with the source. Matching samples prove unchanged playback; a gap or click shows as a break at the track boundary. What needs ears or hands (unplugging headphones, media keys) goes on a short manual checklist.

**Measuring**

- Memory: PSS from `/proc/<pid>/smaps_rollup`, sampled every second for 60 seconds while playing; peak and steady values. Targets: rule 4 (at most 100 MB, ideally about 50 MB).
- CPU: under 2% of one core while playing with the window idle.
- Scan, rescan and startup times: measured from Phase 3, targets set then.
- Results go into `docs/measurements.md` with date and commit, so a step that makes Calando heavier shows up.

**Test files**

Generated by a script, never real music (it can't go in a public repo, and generated files are fully known). The generated files are kept out of git. Made with ffmpeg and Python's mutagen tag library, both already installed.

- Test sounds: the same signal in FLAC, MP3, AAC, Vorbis, Opus, ALAC and WAV; lossless also in 16-bit/44.1 kHz and 24-bit/96 kHz.
- Gapless album: one continuous tone split into 4 tracks at awkward points.
- Big library: 20,000 tiny tagged files, for memory and scan tests.
- Messy library: missing tags, tags in old encodings, a compilation, multiple artists, non-Latin names, embedded art and `cover.jpg` that disagree, a duplicate, a broken file, an empty file, non-audio files mixed in. Built at the start of Phase 3; the spikes don't need it.

## Open questions for planning

1. Desktop toolkit: run a spike that builds the same tiny window (an album list and a play button) in two or three toolkits, and compare looks, feel and how easily users can theme it.
2. Audio engine: GStreamer or Symphonia. Check gapless playback and how hard crossfade would be later.
3. Config and theme file format (TOML is the usual Rust choice).
4. Rename the project folder, and move the Claude Code memory notes to match.
