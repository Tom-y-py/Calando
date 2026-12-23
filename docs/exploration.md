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
| Platforms | Linux first; Windows maybe in a second version, macOS after that | Decided 2026-12-22. Being able to run on other systems is a scored criterion in both spikes, so where choices are otherwise close, the cross-platform one wins. Linux-only parts (MPRIS, PipeWire details, inotify) are kept in small, separate places. No Windows or macOS builds yet. Why not all three now: it roughly triples packaging and testing, and only Linux can be tested by hand. Windows comes before macOS because macOS needs a paid developer account to avoid security warnings. |
| Structure | A shared core with thin front-ends | The core does the library, queue and playback. The desktop and terminal front-ends only show things and send commands, so the terminal version costs only interface work. It also leaves room for a server later. |
| Process model | One app now, ready to become a background service later | A service adds a protocol, startup handling, a local socket to secure and harder packaging, for gains MPRIS mostly covers. Rule: front-ends talk to the core only through commands (play, next) and events (track changed, scan progress), never its internals. A socket can then be put in front of the same commands later without a rewrite. |
| Language | Rust | The strict compiler catches whole classes of bugs before the app runs. That suits a project where the owner directs and tests behaviour instead of reading code. It builds into one program that is easy to share, and its terminal tools (ratatui) are excellent. |
| Desktop toolkit | Open, decided by a spike | Candidates: GTK via gtk4-rs (plain GTK, **without** libadwaita, which limits theming), iced, Slint. The main tests are how well users can theme it and how much memory it uses. |
| Player core | Calando's own core, not mpd | mpd is a whole separate player with its own library and queue. Calando's main features (messy-file handling, album art order, problems view, play history, ratings, mixes) would fight its database or duplicate it, and it would bring back the background service we postponed. |
| Audio engine | Symphonia, with cpal for output (decided 2026-12-22 by spike) | It passed every hard rule; GStreamer failed MP3 gapless (its decoders ignore the LAME gapless info), and MP3 is most of the owner's collection. Half the memory (6 vs 13 MB), one self-contained program, fits Windows later. Cost: Calando writes its own resampling between tracks of different rates, volume, ReplayGain, EQ, and AAC gapless if needed. The owner confirmed by ear: no dropouts, and headphone unplug/plug did not stop playback. Details: `docs/engine-spike.md`. |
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
4. **Design in two passes.**
   - Pass 1, before the toolkit spike: rough layout of the main screens plus a colour, font and spacing list. The spike then rebuilds one screen from it, so toolkits are judged on how close they get to the wanted look. It can run in parallel with the engine spike.
   - Pass 2, after the toolkit and theme format are chosen: the detailed design, within what the toolkit and theme file allow. It comes before the build plan, which needs the final screen list.
   - Both passes cover messy-data states (missing art, long or non-Latin names, compilations, empty library, scan progress, failed files) and keyboard use (visible focus, shortcut hints).
   - Pass 1 was done in the CLI instead of Claude Design (2026-12-22): text wireframes and a plain colour table, so no toolkit gets an edge. HTML/CSS mockups would have favoured GTK, which styles widgets with a CSS subset. Result: `docs/design.md`.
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

## Audio engine: paper check and criteria

Decided 2026-12-22 (Phase 2, step 3). Sources: Symphonia's README on GitHub (master branch; latest release 0.6.1) and the GStreamer packages installed on the owner's machine.

**What the paper check found**

- Symphonia: FLAC, MP3, Vorbis and WAV are rated excellent and gapless. Opus is not in Symphonia; the add-on `symphonia-adapter-libopus` plugs in libopus (the standard C library), gapless unknown. AAC (basic AAC only, no HE-AAC) and ALAC decode, but the MP4 container reader is not gapless, so `.m4a` files are not gapless on paper. Resampling, volume, ReplayGain, EQ and crossfade would be Calando's own code: more work, full control.
- GStreamer: the installed plugin sets should cover all seven formats including HE-AAC (not yet confirmed: `gstreamer1.0-tools` is not installed), with gapless, EQ, ReplayGain and resampling built in. Crossfade is harder (two pipelines and a mixer). Memory use and packaging weight are unknown, and bundling it for Windows is heavy.
- The owner's collection is mostly MP3, but broad format support is wanted.

**Bit-perfect**

Pass/fail test: Calando does not change the sound. With volume at 100% and EQ and ReplayGain off, samples go to PipeWire untouched; PipeWire's own resampling is the system's job. True bit-perfect (PipeWire switching its rate per file, through `default.clock.allowed-rates`) becomes an optional setup guide later. Why: it is mostly a PipeWire setting, not app code, and any EQ, ReplayGain or volume change alters samples anyway. The bit-identical check uses 48 kHz files, so PipeWire does not resample them.

**Pass/fail criteria for the engine spike**

Hard rules (fail one and the engine is out):

1. Plays all test sounds in FLAC, MP3, AAC, Vorbis, Opus, ALAC and WAV.
2. Unchanged output: 48 kHz FLAC and WAV, 16-bit and 24-bit, recorded from PipeWire, match the source exactly.
3. Gapless for the FLAC and MP3 gapless albums: no break at track boundaries.
4. Plays through PipeWire and keeps playing when output switches to headphones and back.
5. Seeking works in every format: a seek to 1:00 lands within 0.1 s, including variable-bitrate MP3, with no crash near the end of a file.

Scored (compared between the two):

6. Gapless for Vorbis, Opus, AAC and ALAC.
7. Memory (PSS) while playing a FLAC file.
8. CPU while playing.
9. How much of Calando's own code is needed (output, resampling, ReplayGain, EQ), and how hard crossfade would be later.
10. Packaging impact on Linux.
11. Effort to run on Windows later (then macOS).

The toolkit spike gets the same criterion 11.

**Test sounds**

Built with `python3 tools/make-test-sounds.py` into `test-data/sounds/` (about 200 MB, not in git; takes about 25 seconds). The script checks its own output and prints PASS/FAIL: lossless files match their source exactly, the FLAC, WAV and ALAC gapless tracks rejoin into the exact original, and MP3, Vorbis and Opus tracks decode to the exact length (Opus within one sample, from converting 44.1 kHz to its fixed 48 kHz). `manifest.json` lists every file with its expected length and track boundaries.

AAC gapless info lives in the MP4 edit list (it skips the 1024 priming samples and ends at the exact sample). ffmpeg's own decoder ignores the end of that list, so the script reads the list directly. Real iTunes files may carry the same information in an `iTunSMPB` tag instead; if an engine fails AAC gapless, check which of the two it reads before blaming it. HE-AAC test files could not be made (ffmpeg's built-in encoder doesn't support it).

## Toolkit: paper check and criteria

Decided 2026-12-23 (Phase 2, step 6). Candidates: GTK via gtk4-rs (without libadwaita), iced, Slint. Checked on the owner's machine: the session is X11 (Xfce); a Japanese font (Droid Sans Fallback) and Arabic fonts (DejaVu Sans) are installed; Python's AT-SPI library (`gi.repository.Atspi`) works, so test scripts use it directly and dogtail is not needed.

**Paper check, before any code**

- AT-SPI support. GTK4 has it built in; Slint has it through AccessKit (a cross-platform accessibility library). iced has lacked it in official releases. If the current iced release still has no AT-SPI support, iced fails hard rule 1 on paper and is not built (decided by the owner).
- License fits GPL-3.0: gtk4-rs MIT, GTK LGPL, iced MIT, Slint has a GPL-3.0 option. Confirm against current terms.
- Lists of 20,000 items: GTK has a grid that reuses widgets while scrolling; Slint's ListView creates only visible rows but a grid must be built from rows; iced may need its own code.
- Right-to-left text: GTK uses Pango, iced uses cosmic-text, Slint unknown. Tested in the spike either way.

**Paper check results** (2026-12-23, from the projects' GitHub pages and docs)

- **iced: out on paper (hard rule 1).** Latest release 0.14.0 (2025-12-07); no release mentions accessibility. The accessibility issue (#552) is still open; the last maintainer comment (June 2024) said "planned for the release after the next one". Forks with AT-SPI exist (plushie-iced, kora-desktop/iced) but depending on a fork for a core rule is a maintenance risk, so they were not considered.
- **GTK (gtk4-rs 0.11.5):** AT-SPI built in. GridView and ListView create widgets only for visible items and expose grid/list roles. Text through Pango handles right to left fully. Needs `libgtk-4-dev` on the build machine (not installed yet).
- **Slint (1.19.1, 2026-11-24):** The winit backend exposes AT-SPI through AccessKit (seen in its source); how well it works is tested in the spike. Right-to-left paragraphs are detected, but cutting them with "..." was broken until a fix merged 2026-10-29, probably in 1.19.0. Mirrored right-to-left layouts are not supported (issue #2294, open), which Calando does not need yet. ListView creates only visible rows; the album grid is built as a list of rows. Needs `libfontconfig-dev` on the build machine (not installed yet).
- **Licences:** gtk4-rs MIT, GTK LGPL, Slint `GPL-3.0-only OR` its own licences. All fit Calando's GPL-3.0.
- **Result:** the spike builds GTK and Slint.

**Pass/fail criteria for the toolkit spike**

Hard rules (fail one and the toolkit is out):

1. AT-SPI: a Python script finds by role and name and operates an album card (opens it), Back, a track row (starts it), Play/Pause, and reads the bottom-bar track title. The script prints PASS/FAIL per step.
2. Text: the Japanese name shows real characters, the Arabic name runs right to left, the very long title is cut with "..." and AT-SPI still reads the full title. Checked by screenshot and by the script.
3. Theme from a file: every section 11 value the screen uses (`docs/design.md`) is loaded from an outside file at startup. Dark to light by editing the file and restarting, no rebuild. Why: core rule 2.
4. Memory: PSS at most 80 MB with 20,000 tracks loaded, after scrolling the whole grid. Measured as in "Testing and measuring", 60 s, peak and steady. Leaves 20 MB for the engine (6 MB measured) and the core inside rule 4.
5. Keyboard: arrows move through the grid and track list, Tab moves within a region, Enter opens or plays, focus always visible. Checked by hand. Why: core rule 3.
6. License fits GPL-3.0.

Scored (compared between them):

7. Closeness to section 11: colours, font sizes, spacing, corner radii, 2 px focus outline 2 px away, tabular figures, two-line cut on cards. Checklist per item plus screenshots side by side.
8. How far a user theme can go without code: colours only, plus fonts and spacing, or full styling (GTK CSS).
9. Memory: lower PSS wins. Ideal about 40 MB for the UI, so the whole app stays near rule 4's ideal of about 50 MB.
10. CPU: window idle with the seek bar ticking (target under 2% of one core), and while scrolling fast.
11. Effort to run on Windows later (then macOS). Same criterion as the engine spike.
12. Startup time to first frame (measured); scrolling smoothness through 20,000 items (judged by the owner).
13. AT-SPI quality beyond passing: sensible roles and names, selected and playing states exposed.
14. Code: line count and how much custom widget code was needed (grid, ellipsis, seek bar).
15. Packaging on Linux: dependencies, program size, whether a GPU driver is needed.
16. Project health: release pace, breaking changes, docs.

Each toolkit is measured with its default renderer and its leanest one (GTK and Slint can draw in software as well as on the GPU; GPU drivers can add memory), and judged on the one Calando would ship.

**The spike screen**

- Window at 1280 x 800 in the `docs/design.md` layout: static sidebar, top bar (search not working), no side panel.
- Library album grid with the sort dropdown (need not sort), Albums tab only.
- Album detail for a 2-disc compilation: disc headers, artist column, playing track marked, Play / Shuffle / Add to queue, Back returns to the same scroll position.
- Bottom bar: art, title and artist cut with "...", transport buttons, seek bar ticking once a second, volume.
- Data: 20,000 tracks (about 1,700 albums) generated in code. Art as generated image files at 600 px like real embedded art, scaled to 160 px only when a card comes on screen. The first screen shows a Japanese name, an Arabic name, a very long title, an album with no art and a compilation.
- Playback is faked (seek bar only), so toolkits are compared alone; the engine's 6 MB is added on paper. Once a toolkit wins, the real engine is plugged into its spike for one combined memory check, to confirm the two add up as expected (they share some libraries, so the total may be lower).
- Two theme files, dark and light, in one throwaway format for all spikes. GTK also loads real CSS for criterion 8.

Left out: search, other tabs, side panel, menus, dialogs, narrow window, scanning.

## Open questions for planning

The Phase 2 checklist in `roadmap.md` is now the list of open items. Still open from the original list: the desktop toolkit (spike after design pass 1), the config and theme file format, and renaming the project folder (the owner does it after planning).
