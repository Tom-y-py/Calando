# Calando: build plan for the first version

Phase 2, step 10. Structure approved by the owner on 2026-12-25: a thin version first, then depth; detailed steps for milestones 0-2 only, the later milestones get their goal and "done when" now and their steps when we reach them.

Inputs: `roadmap.md` (Phase 3 list), `docs/exploration.md` (scope, testing and measuring), `docs/design.md`, `docs/config-format.md`, `docs/install.md`, `docs/engine-spike.md`, `docs/toolkit-spike.md`, `docs/measurements.md`.

## How every step works

1. **Scenarios first.** The Given/When/Then scenarios for the step are written together in the chat and approved by the owner before any code. They then run as they are, with the `cucumber` crate. Small internal details are plain Rust tests with sentence-like names.
2. **Build** until the step's tests pass.
3. **Measure** when the step says so. Results go into `docs/measurements.md` with date and commit.
4. **Hand check** when the step says so (things that need ears, hands or a real screen reader).
5. **One commit** per step. A step that turns out too big is split before it is built, not halfway.

Each step below has:

- **Goal:** what the owner can do or see when it is done.
- **Scenarios cover:** what the approved scenarios must check. The exact sentences are written in the step.
- **Done when:** the tests and measurements that must pass.
- **Not in this step:** what is left out, so a step does not quietly grow.

Each milestone ends with a measurement row, the owner's hand check where listed, and a tick in `roadmap.md`.

**New libraries** are listed per milestone. Each is approved by the owner before it is added, with one line on what it does and why it is needed. Already chosen: Symphonia and cpal (audio), Slint (window), `toml`, `toml_edit` and `serde` (config). `cargo-deny` and `cargo-audit` check every new library for known vulnerabilities, licences that clash with GPL-3.0, and unknown sources.

## Rules that hold in every step

From the earlier Phase 2 steps; listed here so no step forgets them.

- Front-ends talk to the core only through commands (play, next) and events (track changed, scan progress), never its internals (`docs/exploration.md`, "Process model").
- Music folders are only read, never written. No network code in version one.
- Config folder from `XDG_CONFIG_HOME`, falling back to `~/.config`; the same rule for the cache (`XDG_CACHE_HOME`) and data (`XDG_DATA_HOME`) folders. Never a hard-coded path.
- Linux-only parts (MPRIS, PipeWire details, inotify) stay in small, separate places, so Windows later replaces only those.
- Test files are generated, never real music, and stay out of git (`test-data/`).
- Memory targets (core rule 4): at most 100 MB while playing with a 20,000-track library, ideally about 50 MB. CPU under 2% of one core while playing with the window idle.

## Milestones

| # | Milestone | Roadmap item it covers |
|---|---|---|
| 0 | Groundwork: project layout, checks, test libraries | (preparation) |
| 1 | Thin version: scan one folder, list tracks, play one | first slice of all items |
| 2 | Library in depth | Core: library from watched folders, tags, database |
| 3 | Playback in depth | Playback: lossless and compressed files, gapless |
| 4 | Main screens | Album view, search, queue |
| 5 | The other screens | Shuffle, playlists, plus home, artist page, history, problems view |
| 6 | Settings, theme file, shortcuts, EQ, sleep timer | Settings, theme file, key shortcuts you can change |
| 7 | MPRIS | MPRIS (media keys, panel controls) |
| 8 | Local install and wrap-up | (finishing Phase 3) |

## Milestone 0: Groundwork

**Goal:** an empty but real project with all checks running, and the test libraries the scanner will be built against. `docs/exploration.md` asks for the messy library and the scanner tests before any scanner code.

**New libraries:** `cucumber` (runs the Given/When/Then scenarios; used only by tests, not shipped in the app). Tools, not libraries: `cargo-deny`, `cargo-audit`.

### Step 0.1: Project layout and checks

- **Goal:** `cargo build` makes a `calando` program that prints its version. One command runs every check.
- **Layout:** a Cargo workspace (one repository holding several Rust packages) at the repository root with two packages: `calando-core` (library, queue, playback; no window code) and `calando-desktop` (the Slint window; builds the `calando` program). Why two: the compiler then refuses any desktop code that reaches into core internals, which enforces the commands-and-events rule instead of trusting it. The spikes stay in `spikes/` as reference and are not part of the workspace.
- **Checks:** `tools/check.sh` runs `cargo fmt --check`, `cargo clippy` (Rust's linter, which flags likely mistakes), `cargo test`, `cargo deny check` and `cargo audit`, and prints one PASS/FAIL line each.
- **Decision in this step:** where the Cargo download cache lives. The spikes keep it inside the project (`CARGO_HOME=.cargo-home`, git-ignored) because the sandbox cannot write `~/.cargo`. The alternative is allowing `~/.cargo/registry` in the sandbox settings, which the owner would do. Decided 2026-12-25: inside the project, `.cargo-home/` at the root; `tools/check.sh` uses it unless `CARGO_HOME` is already set. `cargo-deny` and `cargo-audit` are installed there too (`cargo install --locked`), not globally.
- **Done when:** `tools/check.sh` passes on the empty project.
- **Not in this step:** any Calando feature.

### Step 0.2: Test harness

- **Goal:** the three kinds of automated test can run, each with one trivial example.
- **What:** `cucumber` set up in `calando-core` with one scenario ("When I ask Calando for its version, Then it answers 0.1.0"). The AT-SPI helpers from `tools/toolkit-check.py` copied into a shared `tools/atspi.py` (find by role and name, press, read text, turn the desktop accessibility flag on and off again). The audio check helpers from `tools/engine-check.py` (temporary silent PipeWire sink, `pw-record`, sample compare) moved into a shared `tools/audio.py`.
- **Done when:** the version scenario passes through `tools/check.sh`; `tools/atspi.py` and `tools/audio.py` import cleanly. The UI and audio helpers get their first real use in milestone 1.
- **Not in this step:** UI or audio tests that check real behaviour.

### Step 0.3: Messy library

- **Goal:** a generated library with every kind of mess, plus a file saying what the scanner must conclude about it. The owner approves that file; it is the scanner's specification.
- **What:** `tools/make-test-library.py --messy` writes `test-data/messy/` from `crates/calando-core/tests/messy-library.toml`. Cases (from `docs/exploration.md`, "Test files"): missing tags; tags in old encodings (ID3v1 in Latin-1 and Windows-1250, ID3v2.3 in UTF-16); a compilation; multiple artists on one track; a missing album artist; Japanese, Cyrillic and Arabic names; embedded art and `cover.jpg` that disagree; an album with only `folder.jpg`; an album with no art; a duplicate (the same song on its own album and on a compilation); a two-disc album; a broken file; an empty file; non-audio files mixed in (text, image, playlist); one file per format (FLAC, MP3, AAC, Vorbis, Opus, ALAC, WAV). Made with ffmpeg and mutagen, as the test sounds are.
- **`messy-library.toml`** (the scanner's specification; in git, unlike `test-data/`) lists the scanner rules, then per case the files to generate and the albums and artists the scanner should show, the names it should display, and the problems it should report (failed, tags, art, duplicates).
- **Done when:** the script checks its own output and prints PASS/FAIL (files exist, tags read back as written), and the owner has approved the case list and `messy-library.toml`.
- **Done 2026-12-25:** 19 cases, 31 albums, 60 playable tracks (62 since step 1.2 added MP3 and MP4 tracks with two artist values, approved by the owner); all rules approved, including the compilation guess (rule 6) and automatic detection of old tag encodings with no setting (rule 12).
- **Not in this step:** scanner code.

### Step 0.4: Big library

- **Goal:** 20,000 small tagged files in about 1,700 albums, for memory and scan tests.
- **What:** `tools/make-test-library.py --big` writes `test-data/big/`. A few seconds of silence per file (made once per format, then copied and retagged, so generating stays fast), mostly MP3 like the owner's collection, some FLAC; realistic spread of artists and album sizes; art on most albums as 600 px JPEGs, embedded or as `cover.jpg`.
- **Done when:** the script runs, checks its output, and reports time taken and size on disk (expected well under 1 GB).
- **Done 2026-12-25:** 20,000 tracks, 1,718 albums, 334 album artists, 86 compilations, 171 two-disc albums, 258 FLAC albums; art embedded in 716 albums, `cover.jpg` in 754, none in 248, every image different. Built in about 10 s, the same on every run (fixed seed); counts in `test-data/big/summary.json`. Size 1.4 GB, over the 1 GB estimate: embedded covers average 125 KB, realistic for real files, and are stored again in every track of their album. Kept that way so scan tests pay the real cost of reading embedded art.
- **Not in this step:** messy cases (step 0.3 covers them).

## Milestone 1: Thin version

**Goal:** scan one folder, show a plain track list, play the track you pick. Ugly on purpose: the point is something the owner can click and test, and proof that the core and the window work through commands and events only. Some of its code is replaced in milestones 2-4.

**New libraries:** Symphonia, cpal, Slint, `toml`, `serde` (all chosen in Phase 2); a tag reader (chosen in step 1.2).

### Step 1.1: Reading the config

- **Goal:** Calando finds its config folder and reads the music folders from `config.toml`; it starts with built-in defaults when the file is missing.
- **Scenarios cover:** no config file (defaults, no error); `XDG_CONFIG_HOME` set (that folder is used); a folder listed in `music_folders`; a bad value (warning, default used, still starts); a syntax error (warning with line and column, all defaults); an unknown setting name (warning).
- **Done when:** scenarios pass. Warnings go to error output as `file:line:column: message` (`docs/design.md` section 15); the status strip and settings page come in milestone 6.
- **Not in this step:** writing the config, themes, `[keys]`.
- **Done 2026-12-25:** 15 approved scenarios in `crates/calando-core/tests/features/config.feature`, all passing. Decided with the owner: setting names `theme` and `volume_levelling` (with `music_folders`, `[keys]`, `[eq]`); no music folders by default until the first start screen (milestone 6); a missing folder stays in the config but is skipped with a warning; `music_folders` written as plain text instead of a list is a bad value like any other (warning, no folders), keeping one rule for every setting. `toml` is used with its parsing part only; `serde` is not needed yet.

### Step 1.2: Scanner, first cut

- **Goal:** the core walks the music folders and builds an in-memory track list: title, artist, album, track number, length, file path. Failed files are listed by name.
- **Decision in this step:** the tag reader. Candidates: Symphonia's own metadata reader (no new library) and `lofty` (a library made for reading tags). Both are run on the messy library's encoding cases; the one that reads them correctly wins. Why it matters: wrong characters in names are a top complaint about other players.
- **Encoding detector first:** before the scanner depends on it, `chardetng` (Firefox's detector for old text with no stated encoding; approved 2026-12-25) is tried on the old-encodings case, pooling each folder's old tag text as rule 12 says. Every folder must come out right, the short single-track Czech folder included. If it fails some, the results go to the owner before anything else is built.
- **Scenarios cover:** only audio files are picked up; the broken and empty files are listed as failed with a reason; a file with no tags shows its file name as the title; the old-encoding names read correctly, with one "Old text encoding, read as ..." problem per folder where the text differs from Latin-1; non-Latin names come through unchanged.
- **Done when:** scenarios pass on `test-data/messy/`.
- **Not in this step:** database, album grouping rules, art, watching for changes, keeping the window responsive during long scans.
- **Done 2026-12-25:** trials in `docs/tag-reader-trial.md`: chardetng read all six old-encoding folders right, with no country hint (a Czech hint misread French and Spanish); lofty read 63/63 files right, Symphonia 58/63 (it loses old tag bytes and reads no tags from WAV). Owner chose lofty; `chardetng` and `encoding_rs` added with it. 11 scenarios in `crates/calando-core/tests/features/scan.feature`, all passing. `calando` scans its music folders and prints the count, failed files and encoding problems; the big library (20,000 tracks) scans in 0.5 s with a warm disk cache (first real timing in step 2.3).

### Step 1.3: Playback in the core

- **Goal:** the core plays a file: play, pause, resume, stop, seek, position updates. The engine code moves from `spikes/engine/` into `calando-core` and is cleaned up.
- **Scenarios cover:** play starts sound within 0.5 s; pause and resume continue from the same position; a seek to 1:00 lands within 0.1 s; the end of a file reports "finished".
- **Audio check:** a 48 kHz FLAC, 16 and 24 bit, recorded from PipeWire, matches the source sample for sample (as in the engine spike).
- **Done when:** scenarios and the audio check pass.
- **Not in this step:** gapless, queue, resampling between tracks of different rates, volume, ReplayGain (milestone 3).
- **Done 2026-12-25:** `crates/calando-core/src/player.rs`, the Symphonia engine from the spike cut down to one file at a time. New libraries approved by the owner: `rtrb` (passes sound to the output thread without locks); Opus (`symphonia-adapter-libopus`) left for milestone 3, so Opus files give a playback error until then. 6 scenarios in `playback.feature` (the error scenario added with the owner's OK), tagged `@audio`: `tools/check.sh` skips them and `python3 tools/audio-check.py` runs them outside the sandbox, with the recorded checks. Results: 16- and 24-bit 48 kHz FLAC sample-exact; a seek to 1:00 lands at 60.000 s, after 11 ms of silence while the buffer refills (matters for gapless in milestone 3, not for seeking). Pause keeps the output running with silence, so a seek while paused still works; CPU while paused is checked in step 1.5.

### Step 1.4: Commands and events

- **Goal:** the core runs on its own threads. A front-end sends commands (scan, play this track, pause, next, seek) and receives events (scan progress, track list changed, track changed, position, playback error). Nothing else crosses between them.
- **Why now:** this is the boundary a terminal version, and later a socket, will reuse. Getting it right before the window exists is cheaper than untangling it afterwards.
- **Scenarios cover:** "When I send Play for track 3, Then a Track changed event names track 3"; position events arrive about once a second while playing and stop while paused; a scan sends progress events and a final count; a command for a track that does not exist gives an error event, not a crash.
- **Done when:** scenarios pass, driving the core only through commands and events.
- **Not in this step:** a socket or second process (`docs/exploration.md`: one app now).
- **Done 2026-12-25:** `crates/calando-core/src/control.rs`: commands Scan, Play, Pause, Resume, Next, Seek; events Scan progress ("done of total, failed", for the design's status strip), Scan finished, Track list changed, Track changed, Playing, Paused, Stopped, Position (once a second, none while paused), Error. The core runs on its own thread and a scan on another, so commands work during a scan. Tracks are named by their number in the latest list until database ids come in milestone 2. Decided with the owner: at the end of a track the next one in the list starts, after the last one playback stops, and Next on the last track does nothing; the track list arrives once, at the end of a scan (filling in during the first scan belongs to step 2.3). The boundary is now enforced: `player` and `scan` are private to the core, the tests reach them through the `test-internals` feature, and `tools/check.sh` has a "boundary" check that builds core and desktop without it. 9 scenarios in `commands.feature` (7 of them `@audio`, run by `tools/audio-check.py`), all passing. Known gaps: a decode error in the middle of a file is reported but leaves the core saying Playing; the guard against events from an earlier play (play numbers) has no scenario, because the race it covers cannot be triggered on demand.

### Step 1.5: Thin window

- **Goal:** a Slint window (software renderer) with the track list (title, artist, album), the playing track's title, Play/Pause, Next, and a seek bar. Next plays the next track in the list; there is no queue yet.
- **UI check** (AT-SPI): find a track row by name and start it; read the playing title; Play/Pause; Next changes the title.
- **Measure:** memory and CPU with the big library while playing, with `tools/toolkit-measure.py` adapted. This is the first baseline of the real app; it replaces the spike numbers and shows whether the spike's unexplained rise from 75 to 82 MB carries over.
- **Hand check:** the owner points Calando at a copy of their real music folder (or the folder itself; it is only read) and plays a few tracks.
- **Done when:** UI check passes, measurement recorded, hand check done.
- **Not in this step:** the real layout, album view, art, theme file.
- **Done 2026-12-25:** `crates/calando-desktop/src/main.rs` and `ui.slint`: Slint 1.19.1 with only the software renderer, using Slint's ready-made list, button and slider. The window shows the playing title, the track list (title, artist, album; each row a button so AT-SPI can operate it), Play/Pause, Next, a seek bar with the time, and one status line (scan progress, the count, the last error, or "No music folders in config.toml"; added with the owner's OK). A thread waits on the core's events and hands each to the window with `upgrade_in_event_loop`, so nothing wakes up without an event. The track list is read straight from the core's list, not copied. Play with nothing playing starts the first track; a seek is sent when the slider is let go (mouse, keys or screen reader). `deny.toml` now allows BSL-1.0 (owner's OK), for two Windows-only libraries Slint's clipboard support pulls in. UI check `python3 tools/ui-check.py` (agreed with the owner in place of cucumber scenarios): 7/7 pass on `test-data/sounds/gapless/flac`; it failed as it should with Next broken on purpose. Measured with `tools/toolkit-measure.py --app calando` (`docs/measurements.md`, "The real app"): 31 MB and 2.35-2.40% CPU playing with 20,004 tracks, about 1.5% CPU paused (pause feeds silence to a running output; milestone 3). Hand check: done by the owner on the messy test library; **the check on real music is still open**, because the owner has no music on this machine yet. It is done when there is some.

## Milestone 2: Library in depth

**Goal:** the library is right on messy files, survives a restart, follows file changes by itself, and never freezes the window.

**New libraries:** `rusqlite` (SQLite database; its bundled option builds SQLite in, so nothing extra is needed on the system), `notify` (wraps inotify, the kernel feature that reports file changes), `image` (decodes and shrinks album art), a hash library for art file names (choice in step 2.5). Each approved when its step starts.

### Step 2.1: Database

- **Goal:** the library is stored in a SQLite database, so a restart shows it at once without scanning again.
- **Decision in this step:** where the database lives. Proposal: `XDG_DATA_HOME/calando/library.db` (normally `~/.local/share/calando/`). Why there and not in the cache folder: it holds play counts, playlists and ignored problems, which must not be lost when a cache is cleared.
- **Scenarios cover:** after a scan and a restart the same tracks show with no scan; the database records a schema version, and a newer Calando upgrades an older database without losing data; a missing database file is built by the first scan without a message (it is the normal first start); a file that cannot be used (unreadable, or from a newer Calando) is renamed, never deleted, reported in error output, and rebuilt by the next scan.
- **Done when:** scenarios pass.
- **Not in this step:** playlists, play history, app state (later milestones add their tables).
- **Done 2026-12-25:** `crates/calando-core/src/library.rs` with `rusqlite` (bundled SQLite, approved for milestone 2). The database is `XDG_DATA_HOME/calando/library.db` (fallback `~/.local/share/calando/`); tables `tracks` (file name stored as raw bytes, so names that are not UTF-8 survive; length in nanoseconds) and `track_artists`; schema version in SQLite's `user_version`, upgraded one step per transaction. The core sends the stored list at start; a scan saves the whole list on the scan thread in one transaction. A file that is not a database, or comes from a newer Calando, is renamed to `library.db.set-aside-<seconds>` and reported; other problems (a lock held by another copy for over 5 s, a full disk, a failed upgrade) are reported and the file left alone. A scan that cannot open a music folder (missing or unmounted) does not save, so an unplugged drive never wipes the stored library. When a scan changes the list, the playing track is found again by its file and keeps playing under its new number. Way of working (agreed with the owner): scenarios and code approved by reviewer agents instead of the owner. 11 scenarios in `library.feature` (one `@audio`) and 5 unit tests, all passing; breaking the save, the upgrades, the folder guard and the track remapping each made scenarios fail. Known gaps for later steps: the window still scans on every start, so the stored list shows at once and is then replaced (step 2.3 makes that rescan cheap); track ids are renumbered on every save, so tables for play counts and playlists must not point at them until step 2.3 keeps ids stable.

### Step 2.2: Grouping rules for messy files

- **Goal:** albums and artists come out as `messy-library.toml` says.
- **Scenarios cover:** album artist used when present, then track artist, then "Unknown artist"; compilations show "Various artists" and each track keeps its own artist; multiple artists on one track; tracks of one album in different folders, and different albums with the same name by different artists, kept apart; disc numbers; sort by artist ignores a leading "The" (to be confirmed with the owner in the step).
- **Done when:** the scanner's result on `test-data/messy/` matches `messy-library.toml` for every grouping case.
- **Not in this step:** problems (step 2.6), art (step 2.5).
- **Done 2026-12-25:** the scanner reads album artist, disc number and the compilation flag (`1` or `true`), stored by database schema step 2. `crates/calando-core/src/albums.rs` groups tracks into albums and sorts album artists (rules 4-9 and 14); it is a plain function, not yet used by the window (album view in milestone 4). `grouping.feature` reads the expected albums straight from `messy-library.toml`: all 17 cases with albums, the multi-artist listings, the totals and `artist_order` pass, matched exactly. 9 unit tests cover rule 6 cases no spec case reaches, the Latin sort beyond the accent table, and the MP3 readers for album artist (old encoding), disc and flag. Reviewed by reviewer agents (the scenario review noted that the scanner fields were written before the scenarios were approved). Breaking case folding, the "The" rule, the flag, disc-folder compilations, the Latin check and each MP3 reader made a test fail. Chosen without a spec case, **confirmed by the owner 2026-12-25:** (A) the Artists list holds album artists only, as `artist_order` shows; (B) "3 or more artists" counts each value of a multi-artist tag; (C) a track without a number goes after all numbered tracks, whatever its disc. Also chosen: the compilation flag on one track makes the album in that folder a compilation for tracks without their own album artist, and a compilation found in one disc folder (CD1) takes in the same album title in sibling folders (CD2). Known: two compilations with the same title in unrelated folders join into one album, as rule 5 says; real music may show whether that needs a rule.

### Step 2.3: Fast rescans that never freeze the window

- **Goal:** a rescan reads only new or changed files; the library fills in while a scan runs, so the first albums can be played after a few seconds.
- **Scenarios cover:** a rescan with nothing changed reads no tags (files compared by modification time and size); a changed file is read again; a removed file leaves the library, but its play counts and playlist entries stay in the database and come back if the file returns (`docs/design.md` section 13); scan progress events while it runs; a scan can be stopped when Calando quits.
- **Note from step 2.2:** tracks stored before schema version 2 have no album artist, disc or compilation flag. The modification time and size columns this step adds start empty for every stored track, so the first rescan reads all tags again; keep it that way.
- **Measure:** full scan and rescan of the big library, startup with the big library already in the database. `docs/exploration.md` set these targets to be decided in Phase 3: the owner sets them here from the first numbers.
- **Done when:** scenarios pass, times measured, targets written into `docs/measurements.md`.
- **Not in this step:** watching for changes (step 2.4).
- **Done (2026-12-25):** `rescan.feature`, 12 scenarios, plus a unit test that progress and the stop check come after every file read. A scan also saves when the last save failed, even with nothing changed on disk. Schema version 3 adds modification time, size and list position; a track keeps its row and id while its path stays, and a gone file's row stays with no position. Any new, changed or removed file makes its whole folder be read again (the encoding guess is per folder); a failed file is retried on its own. Lists while scanning: after the first folder read, then at most once a second (`PARTIAL_EVERY`, not tested: timing), and at the end if something changed or a list was already sent during the scan (a folder is only read again when something in it changed, so in practice that is the same, except for a file whose details cannot be read: its folder is read on every scan). Quitting stops a scan; a stopped scan saves nothing. Times and targets are in `docs/measurements.md`; the owner confirmed the targets on 2026-12-25 and noted the 12 s cold full scan could be made faster later, with no rush. Known gaps: the rule that a removed file re-reads its folder has no scenario (only observable with an old-encoding folder; breaking it passed all tests); folder-level problems such as "Old text encoding" are only found for folders read in that scan, until problems are stored in step 2.6; gone rows are never cleaned up.

### Step 2.4: Watching folders

- **Goal:** new, changed, removed and renamed files show up by themselves, without a rescan. A manual rescan command stays as backup.
- **Scenarios cover:** a file copied in appears within 2 s; a retagged file updates; a deleted file disappears; a renamed or moved file keeps its play count; a whole album folder copied in at once is picked up after the copy finishes, not half-read; a folder added to or removed from `music_folders` (after a restart, as for all config changes).
- **Done when:** scenarios pass. The inotify watch limit (the kernel caps how many folders one user can watch) is checked against the big library and handled with a clear warning if hit.
- **Not in this step:** live config reload.
- **Done (2026-12-25):** `watch.feature`, 16 scenarios, plus one in `rescan.feature`: a scan thread that panics (a tag library on a strange file) is reported and no longer blocks later scans; `notify` 9 (inotify; its CC0-1.0 licence allowed in `deny.toml` by the owner, 2026-12-25), recursive, reads not watched at all (`EventKindMask::CORE`). A change starts the 2.3 rescan once the folders are quiet for 500 ms; watcher scans send the same events as a Scan sent by hand. A Scan asked for during a scan, by hand or by the watcher, now runs once after it, however often it was asked (the old "A scan is already running" error is gone). A moved file keeps its database id when its row and the new path are each other's only match on modification time, size and length. Watch limit: 2,396 folders for the big library against 124,838 allowed on this machine; when the limit is hit, an error gives the sysctl command for the owner to run, tested through a test-internals hook (the real limit cannot be reached in a test without changing system settings). Other features' scenarios run with watching off. Matching moved files reads the gone rows once into memory: moving all 20,000 tracks of a test database to new paths saved in 0.19 s, every id kept (a one-off timing, not a kept test). Known gaps: a watch-limit error that arrives during a burst of changes is reported, but no test covers it (the real limit cannot be reached in a test); a music folder that is unmounted while Calando runs loses its watch until a restart (the next scan marks its tracks gone; their ids come back with the folder); a steady stream of writes, such as a long download into a music folder, holds back rescans until it pauses; a linked folder outside the music folders is scanned but its changes are seen only if the link target is watched.

### Step 2.5: Album art and thumbnail cache

- **Goal:** each album has the right art, and 160 px thumbnails are cached on disk as `docs/design.md` section 16 describes.
- **Scenarios cover:** embedded art wins over `cover.jpg`, then `folder.jpg`; an album with no art is marked so; thumbnails are named after a hash of the art bytes plus the size, so changed art always gives a new file; albums with identical art share one file; thumbnails no album uses are deleted after a scan; deleting the cache folder by hand is safe (it is rebuilt).
- **Done when:** scenarios pass; thumbnails are made in the background, never on the thread that answers commands.
- **Not in this step:** showing art in the window, the in-memory budget (milestone 4).
- **Done (2026-12-25):** `crates/calando-core/src/art.rs`; libraries `image` (JPEG and PNG only) and `blake3` (CC0-1.0 or Apache-2.0), chosen as the hash library. SHA-256 (`sha2`) was tried first: this CPU has no SHA instructions, and hashing alone took about 3 s of the big library's full scan. Each track stores the hash of its embedded picture (front cover, else the first; JPEG or PNG only, so a picture Calando cannot show never hides a cover.jpg) and the path, stamp and hash of its folder's cover.* or folder.* image. Database schema version 4 adds the columns and clears the stamps of stored tracks, so the first scan after the upgrade reads every file again. A folder image is noticed by its own stamp, even when no audio file changed. `albums::group` picks each album's art by rule 10. Thumbnails: on the scan thread, after the save and before Scan finished, on half the cores, 160 px JPEGs named `<hash>-160.jpg` in `XDG_CACHE_HOME/calando/art` (fallback `~/.cache/calando/art`); then unused files named like thumbnails are deleted, and Calando's own temporary files once over an hour old; nothing is deleted when a music folder cannot be opened. Untrusted images: files over 32 MB are skipped, decoding is limited to 6000 px a side and 128 MB, a decoder panic costs only that thumbnail, and a file whose picture frame lofty cannot parse is read again without pictures instead of failing. `art.feature`, 22 scenarios (one holds the scan before thumbnails and checks that a command is still answered), and unit tests for the rule 10 order beyond the spec's cases, the size limit, the name guard, WebP pictures and a broken picture frame. Reviewed by reviewer agents and `/code-review`. Breaking the cleanup, the stamp clearing, the folder image stamp, the art order, the name guard, the unreachable-folder guard, the thumbnail size, the size limit and the picture fallback each made a test fail. Full scan of the big library 2.8-3.0 s warm, rescan 0.16 s (`docs/measurements.md`). Confirmed by the owner 2026-12-25: Scan finished keeps waiting for the thumbnails until milestone 4 adds an event for thumbnails being ready; the schema number changes in the existing tests; the rule 10 order beyond the spec's cases stays in unit tests. Known gaps: Scan finished waits for the thumbnails (on a first scan of a large real library, several seconds after progress reaches the end); art that cannot be decoded gets no thumbnail and no message until step 2.6 lists art problems; a file moved while Calando is closed, just before the first scan after the upgrade, gets a new id (nothing hangs off ids yet); art that changes between the scan's hash and the thumbnail waits for the next scan; a picture over 16 MB in M4A not checked (in MP3 it reads).

### Step 2.6: Problems data

- **Goal:** the core knows the library's problems and sends an event when they change. The screen comes in milestone 5.
- **Decision in this step:** what counts as a duplicate (`docs/design.md` section 9 left it to the scanner). Proposal: same artist and title, and lengths within 2 s. Why: it catches the same song on an album and a compilation without reading audio; matching the audio itself is slower and can come later.
- **Scenarios cover:** the groups Failed, Tags and Art, and Duplicates, each matching `messy-library.toml`; a music folder or subfolder that cannot be opened is listed under Failed with its reason (agreed 2026-12-25; the step 1.2 scanner skips it without a word, so a new messy-library case comes with this step); Ignore hides one problem for good and is stored in the database; fixing a file (retagging it) makes its problem disappear without a rescan. The Missing group (playlist entries whose file is gone) comes with playlists in milestone 5.
- **Done when:** scenarios pass. The thin window still works on the new core. The owner runs it against their real library and reports what looks wrong; that becomes new messy-library cases if needed.
- **Not in this step:** the problems screen.
- **Done (2026-12-25):** `crates/calando-core/src/problems.rs`; `problems.feature`, 23 scenarios (outlines counted per row), plus unit tests for rule details. The core sends `ProblemsChanged` with the whole list (sorted by group, then path) at start when there are problems, after a scan when they changed, and after Ignore or Stop ignoring. Failed files, failed folders and old-encoding problems are stored with the tracks (database schema version 5, which also stores whether a title came from a tag and clears stamps so the next scan reads every file again); Tags, Art and Duplicates are worked out from the tracks. A folder that is not read again keeps its stored encoding problem (closes the step 2.3 gap). A folder that cannot be opened is listed under Failed but not counted in the scan's failed numbers (files only), so the window's status line still says "3 failed" for the messy library. Ignore is matched on group, subject (file, folder, album title and artist case-folded, or the set of copy paths) and reason, so a new reason or a new copy shows again; the list still carries ignored problems, marked, for "Show ignored"; Stop ignoring was added because the design has it. An ignore whose save fails is reported and not shown. New messy-library case: "Misc/Locked Folder" without read permission (generator `kind = "folder"`). Reviewed by reviewer agents and `/code-review`. Breaking the encoding carry-over, the reason in the ignore key, the 2 s window, storing ignores, saving when only failed files changed, storing the title flag, the Unknown album rule, the duplicate exclusion and keeping ignore marks across a rescan each made a test fail. Times in `docs/measurements.md`: problems known 0.093 s after start, rescan 0.20 s (was 0.16). Thin window check passes. Approved by the owner 2026-12-25: the wording for two missing tags ("No artist or album"), leaving tracks without a title or artist tag out of duplicates, and the step's other choices. Known gaps: art that cannot be decoded still gets no problem (from step 2.5); until the first scan after the schema upgrade, untitled files and failed files are missing from the problems; the owner's run against their real library is open (no music on this machine yet).

### Step 2.7: Split the scenario steps (housekeeping)

- **Goal:** `crates/calando-core/tests/scenarios.rs` (about 2,900 lines after step 2.5) is split into one file of step code per area (config, scan, playback, commands, library, grouping, rescan, watch, art, problems) plus a shared file for the test world and helpers, so a step's work reads only the part it touches. Added 2026-12-25 at the owner's request, after Bash output and whole-file reads filled a quarter of a session's context.
- **Done when:** the same scenarios pass with the same counts (`tools/scenarios.sh` summary before and after), no feature file and no step text changes, `tools/check.sh` passes.
- **Not in this step:** changing what any step checks.
- **Done (2026-12-25):** `crates/calando-core/tests/scenarios/`: `main.rs` (runs cucumber), `world.rs` (the test world and shared helpers), and one file per area, plus `version.rs` for the version feature. Code moved unchanged; only `pub(crate)` and `use` lines were added where another file needs an item. Summary before and after: 138 scenarios, 772 steps, all passed; 210 step attributes in both. `tools/check.sh` passes, run outside the sandbox because a sandboxed command reset `test-data/messy/Misc/Locked Folder` from mode 0300 to 0755 (sandbox issue reported to the owner). Reviewed by a reviewer agent and `/code-review`: no findings; `Restart` stays in `library.rs`, where it was.

## Milestone 3: Playback in depth

**Goal:** playback is right for every format and situation: gapless, a real queue, any sample rate, volume and ReplayGain, and errors that never stop the music silently.

**Covers:** gapless across all formats; the queue in the core (add, remove, move, play next; saved in the database with the playing position, so it survives a restart); repeat modes; Previous restarts the track after 3 s; resampling when tracks change sample rate or channel count; volume and mute; ReplayGain Off, Track or Album (Album falls back to track values); a broken or deleted file is skipped with a message; a lost audio device pauses playback, which resumes when a device comes back. The three known gaps in the spike engine code (`docs/engine-spike.md`) are fixed.

**Open questions answered here:**

- CPU over the 2% target (2.2-2.7% in the combined check). Likely fix: cpal's native PipeWire mode, which moves the 44.1 to 48 kHz conversion out of Calando. It needs extra build packages; the owner installs them.
- AAC gapless: Symphonia leaves gaps in `.m4a` files. Decide with the owner whether `.m4a` matters in their collection before writing the fix (read the MP4 edit list or the `iTunSMPB` tag ourselves).

**New libraries (expected):** a resampler such as `rubato`. Approved in the step.

**Done when:** audio checks pass for every format in `test-data/sounds/` (gapless boundaries, sample-exact output at 100% volume with ReplayGain off, both sample rates); CPU while playing is under 2%, or the owner accepts the measured number with its reason; the owner's hand check with real headphones (unplug and plug, switch output, no dropouts at track changes).

Steps approved by the owner 2026-12-25, with `rubato` and `symphonia-adapter-libopus`. The milestone 2 review loop (reviewer agents, report afterwards) carries on. The owner has no `.m4a` files but wants broad format support, so step 3.6 stays.

Confirmed by the owner 2026-12-26: the step 3.1 Previous and repeat choices; the step 3.3 multichannel downmix scaled so it never clips; the step 3.4 choices (cube volume curve, start at 100% not muted, no boost without a peak tag, volume saved with the queue, Opus header gain applied) and its test change to "The first start reports nothing". Also confirmed 2026-12-26: the step 3.5 test change (the broken-file scenario wants the `Unplayable` event instead of `Error`, and "finished").

### Step 3.1: Queue in the core

- **Goal:** the core owns the queue as in `docs/design.md` section 6: "Next in queue" (added by hand, plays first) and "Next from" (the rest of what was started, with its name). Auto-advance, Next and Previous follow the queue instead of the track list.
- **Scenarios cover:** playing a track from a list fills "Next from" with the rest of that list; Add to queue puts tracks in "Next in queue", which play before "Next from"; remove, move up and down, Clear (empties only the hand-added part), jump to a queued track; repeat Off, All and One; Previous restarts the current track after 3 s and goes back before that; Next at the end with repeat off does nothing; the queue, the current track and its position come back after a restart; a Queue changed event carries the whole queue after each change.
- **Done when:** scenarios pass; the thin window still plays and Next works.
- **Not in this step:** shuffle and history (milestone 5); gapless (3.2).
- **Done (2026-12-25):** `crates/calando-core/src/queue.rs` (the rules) and the core wiring in `control.rs`; `queue.feature`, 37 scenarios: most check the queue rules with made-up track names and run in the sandbox, 6 drive the core, and 5 (`@audio`) play real sound. New commands Previous, Add to queue, Remove from queue, Move in queue, Clear queue, Jump to, Set repeat; new event Queue changed (the whole queue as track numbers, "Next from" with its name). Play from the track list names its "Next from" "Tracks". The queue is stored by file path in database schema version 6 (tests that name the schema version moved from 5 to 6, and the test-only schema from 6 to 7); the track lists are written only when they change, because "Next from" can hold the whole library. Position is stored on Pause, on every track change and queue edit, and at quit; after a restart the track comes back paused and Resume continues where it was. Choices not spelled out in the design: Previous before 3 s on the first list track restarts it (with repeat All it goes to the last); Previous from a hand-added track goes back to the list track and puts the hand-added one back at the front of "Next in queue"; Previous after the end of the queue plays the last list track again; repeat One repeats at the end of a track but Next goes on; a scan that cannot open a music folder leaves the queue as it is and does not store it. Reviewed by reviewer agents (scenarios and diff) and `/code-review`; they caught the position being stored as 0 when resuming after a restart, a save error repeated on every track change, slow track lookups with a big library, queued tracks lost while a music folder is missing, and a test that would pass with a broken Previous. Breaking the queue loading and the missing-folder rule each made a scenario fail. Thin window check passes. Known gaps: a queue save waits while a scan writes the database (at most the scan's save time); with repeat All, a track deleted while it plays comes back on the next round and stops playback until step 3.5 skips missing files; a crash while playing restores the position of the last pause or track change; no test closes the real window and checks the stored position (the code stops the core when the window closes).

### Step 3.2: Gapless

- **Goal:** the player keeps one output open and starts decoding the next queued track before the current one ends, so there is no gap or click between tracks. Opus files play (`symphonia-adapter-libopus`). Two spike gaps are fixed: a seek past the end reports "finished", and a seek just after the decoder moved on lands in the track that is playing.
- **Audio check:** every boundary in `test-data/sounds/gapless` (FLAC, MP3 CBR and VBR, Vorbis, Opus, ALAC, WAV) recorded from PipeWire, without gaps, as in the engine spike. AAC is checked in 3.6.
- **Done when:** scenarios and the audio check pass.
- **Done (2026-12-25):** `player.rs` takes the next file (`set_next`, the queue's `peek`) and, when the current file is fully decoded, goes on with it in the same output if the sample rate and channel count match; the output reaching the boundary sends `Advanced`, and the core moves the queue on. A different rate or channel count, or a next file that cannot be opened, ends the play as before (`Finished`, then a new play: a gap until step 3.3). A seek past the end counts as the end (Symphonia's out-of-range error; every format checked), so the next file follows. A seek while the decoder is already in the next file opens the playing file again, and the next file waits its turn unless the queue changed it since. Opus plays through `symphonia-adapter-libopus` linked to the system libopus (`libopus-dev`, already installed here; the Flatpak runtime has libopus). Audio check: 21 of 21 boundaries without a gap (shift 0 samples, 1 for Opus as agreed in the spike), in three repeated runs plus 63 in a loop; one early run failed once at one WAV boundary with a correct recording, cause not found, and the check now prints the player's exit code and events when a boundary fails. Scenarios: a seek past the end reports "finished", an Opus file plays, a seek just after the player went on stays in the playing track. Removing the reopen made that scenario fail. Reviewed by a reviewer agent and `/code-review`; they caught a short next track (under about 3 s) ending with a gap, a removed next file coming back after a seek, a position race at the boundary, a failed seek after the reopen playing the files out of order, leftover seek trimming cutting the next file's start, and the stated file length (an estimate in some formats) making a track's last seconds unreachable; all fixed. Known gaps: no recorded check for a next track shorter than the buffer; a queue change made in the last second or so before a boundary plays the old next file for a moment before the new one starts.

### Step 3.3: Sample rates and channels

- **Goal:** a track with a different sample rate or channel count than the one before plays on (the third spike gap), resampled with `rubato` where needed; mono plays on both speakers. The CPU question is settled here: measure cpal's native PipeWire mode against our own resampling and keep the cheaper one that passes the checks.
- **Audio check:** the 44.1, 48 and 96 kHz masters in one queue play through without stopping; at the device's own rate the output is sample-exact.
- **Done when:** checks pass; CPU while playing is measured in `docs/measurements.md` and is under 2%, or the owner accepts the number with its reason.
- **Done (2026-12-25):** the audio output now opens once per play at the device's own rate (cpal's default output config; PipeWire here runs at 48 kHz only) and always in stereo. `crates/calando-core/src/convert.rs` converts each file to it: mono goes to both sides unchanged, stereo passes through, more channels are mixed down (left channels left, right ones right, centre and others to both at -3 dB, LFE left out, scaled so it cannot clip, which makes 5.1 about 8.6 dB quieter than stereo), and other rates are resampled with `rubato` 5 (its FFT resampler). Files with the same rate and channels go on in the same converter, so a 44.1 kHz gapless album is resampled as one stream; at a change the old converter's held-back end is played out first. Audio check: new recording of 44.1 kHz, 96 kHz, mono 48 kHz and 48 kHz files in one play (each starts exactly where the one before ended, the 48 kHz ones sample for sample, mono on both sides) and of a mono file alone; all 21 gapless boundaries still pass, now resampled in Calando. Scenarios: the position counts in the file's own time (44.1, 96 kHz, mono), a seek in a resampled file, a file with another rate or channel count follows without "finished". Removing the end-of-file flush made the rate recording fail (480 samples lost). Reviewed by reviewer agents (scenarios and diff); they caught the next track's start being counted about 55 ms early when the resampler goes on across tracks, a stale converter after a failed reopen, no guard for a rate of 0, a 2 s position test that could not catch a wrong rate, and the mono path missing from the recorded chain; `/code-review` caught unpositioned extra channels being dropped (now on both sides) and header rates large enough to make the resampler huge (over 768 kHz is now refused as unplayable); all fixed. Odd rates such as 44,101 Hz work (10 s converts in 17 ms) but start 0.5 s late, the resampler's delay. CPU (`docs/measurements.md`): resampling in Calando costs what PipeWire's conversion did (2.49-2.56% playing against 2.48% before); cpal's native PipeWire output, now on (feature `pipewire`, ALSA when PipeWire is not running), brings it to 1.88-1.91% playing and 0.5% paused. It needs `libpipewire-0.3-dev` and `libclang-dev` to build (the owner installed them) and brings in the PipeWire bindings; their build-time crate `target-lexicon` (Apache-2.0 WITH LLVM-exception) is allowed in `deny.toml` for that crate alone, as the owner chose. All audio and UI checks pass on the PipeWire output. Whether the Flatpak SDK has what that build needs is listed in `docs/install.md` for the first public release. Known gaps: no check can tell a resampler kept across tracks from one restarted at each boundary (the difference is under 1 ms and smaller than the gap between rubato and the reference resampler); a seek that interrupts the end-of-file flush and then fails leaves the end a few milliseconds early (the packet path already had this); the output is always opened in stereo, which PipeWire and PulseAudio accept on any device but a raw ALSA device with only 1 or 6 channels may refuse.

### Step 3.4: Volume, mute, ReplayGain

- **Goal:** volume and mute (stored in the database, `docs/config-format.md`); volume levelling Off, Track or Album from `config.toml`, Album by default and falling back to track values.
- **Audio check:** at 100% volume with levelling off the output is sample-exact; a track with a ReplayGain tag plays at the expected level, within 0.1 dB.
- **Done when:** scenarios and the audio check pass.
- **Done (2026-12-25):** `config.toml`'s `volume_levelling` is read ("off", "track" or "album", lowercase; anything else gives a warning and Album). New commands Set volume (percent; over 100 counts as 100) and Set mute; new event Volume changed, sent at every start and after each change. Volume and mute are stored in database schema version 7 (tests naming the schema moved from 6 to 7, the test-only schema from 7 to 8), saved with the queue (pause, track change, queue edit, quit) rather than at every change, since a dragged slider sends many and a save can wait seconds while a scan writes. `crates/calando-core/src/gain.rs` reads ReplayGain tags (and Opus R128 tags, +5 dB onto the ReplayGain scale) with lofty when the player opens a file; Album falls back to track values, and to the track peak. The decoder multiplies each file's sound by its gain, switching exactly at the boundary when a gapless track goes on in the same resampler; the output multiplies by the volume, faded over one output block so a change does not click. Choices: the volume curve is the cube of the percent, as PipeWire's and PulseAudio's sliders (50% is -18.06 dB; 100% is exactly 1); a new library starts at 100%, not muted; untagged files are unchanged; a gain is limited by the file's peak so it cannot clip, and with no peak known a gain only lowers the sound; the Opus header's output gain is now applied to every Opus file (libopus leaves it to the player; it was ignored before). Levelling is read at the core's start; changing it live comes with the settings page. Audio check: 8 level recordings within 0.1 dB (album and track on FLAC, album on MP3 with ID3 tags, album falling back to track, a +6 dB gain held to +1.94 dB by its peak, Opus R128, volume 50%, and 50% with album gain), a tagged file with levelling off and untagged files with album on arrive sample for sample, and mute silences the sound until unmute. Scenarios: `volume.feature` (5) and config (7). Making Album use the track gain made two level recordings fail. Test change: "The first start reports nothing" now allows the Volume changed event at start (`no event but Volume changed arrives within 1 s`); every other event still fails it. Reviewed by reviewer agents (scenarios and diff) and `/code-review`; they caught a scenario that passed from the start event alone, no recording of mute, a positive gain with no peak able to clip, the Opus header gain ignored, a volume save at every change blocking the core during a scan, and the volume written while the core must not write the database; all fixed. Known gaps: no test drives levelling or volume through the core itself (the recordings use the example player; the scenarios check events), so removing the core's two calls into the player would not fail a test; a crash loses a volume change made since the last pause or track change; a file whose tags lofty cannot read plays unlevelled without a message.

### Step 3.5: Errors and devices

- **Goal:** a file that cannot be played (deleted while queued, broken halfway) is skipped, and an error event names it for the status strip; playback never stops silently. A lost audio device pauses playback, which resumes when a device comes back.
- **Done when:** scenarios pass; the owner's hand check with real headphones: unplug and plug, switch output, no dropouts at track changes.
- **Done (2026-12-26; owner's hand check passed the same day: unplugging and plugging headphones, switching output while playing, no dropouts at track changes, on the messy test library):** found first by experiment, on silent test outputs and once with the owner's real outputs turned off (owner's OK): switching or removing an output while another exists only moves the sound, but cpal reported each move as an error that Calando passed on as a message; with every real output gone PipeWire plays into a "Dummy Output" (auto_null) unheard, and moves the sound back when an output returns; a FLAC, WAV, Opus or Vorbis file cut short, or an AAC file with junk inside, left the player stuck without "finished"; a file that could not be opened stopped the queue. Now `player.rs` reports `Unplayable` (missing, no permission, unreadable, or damaged partway) and always ends the file with `Finished` or `Advanced`, so the queue goes on; a file that breaks before any sound counts as unreadable. The core sends the status strip text: "Skipped 01 Neon Rain.mp3: file is missing", "...: no permission to read the file", "...: file could not be read", "Skipped the rest of ...: file is damaged". A set of tracks skipped since a track last started stops endless skipping: meeting one again stops playback with "Stopped: no track in the queue could be played" (repeat All with every file gone, repeat One on a missing file); a damaged file is not in the set, so repeat One plays its first part again. Outputs: a watch thread in the player looks at cpal's output list (about 2 ms) at each play, after each cpal device change (every 0.25 s for 2 s, since PipeWire's list lags the change), and every second while none is left; only `auto_null` and cpal's stand-ins for "the default" do not count as real. cpal's "device removed", "stream invalidated" and "host unavailable" count as lost at once. On PipeWire the apps playing are listed as outputs too; only outputs that also offer capture count as real. On loss the core stops the player (so nothing plays into the Dummy Output), keeps the position, sends Paused and "No audio output: paused until one comes back"; when an output is back it reopens the track at that position, but only if the loss paused it (a Pause by hand, before or during the loss, keeps it paused, with no message when already paused). Resume while no output is left still plays: a wrong judgement must never lock playback out. An output that exists but refuses a stream gives "audio output: ..." and leaves the track paused. A move between outputs no longer sends a message. Scenarios: `errors.feature` (13, `@audio`; the loss uses a test-only switch, `PretendOutput`, behind `test-internals`, as no test may remove the machine's real outputs; the output switch uses the two silent test outputs), and in `playback.feature` the broken-file scenario now also wants "finished" (test change: the player event for it is `Unplayable` instead of `Error`) plus a FLAC cut in half that must finish 4.5 to 5.6 s after its sound started. Breaking the loop guard and the loss handling made 7 scenarios fail. Reviewed by reviewer agents (scenarios and diff) and `/code-review`; they caught range checks a climbing position could pass, an error step that hid wrong earlier errors, stale position events after the loss pause, a failed output open leaving the core "loaded" with nothing playing (or paused for good), an output that refuses streams retrying every second for ever, the auto-resume lost when the output went in the moment between Resume and the sound starting, repeat One stopping on a damaged file, no check when playing after the outputs went while stopped, and shutdown able to hang on PipeWire; all fixed. Known gaps: the real chain (cpal's signal, the output list, pause, resume) passed no automated test; in the owner-approved run the version before the last fixes did not pause (the output list still showed the real outputs when checked), a second approved run caught the loss but sent "output back" 20 ms later. A debug run showed why: cpal lists the apps playing on PipeWire (here the browser and Calando itself) as outputs, and they were counted as real. On PipeWire only outputs that also offer capture count now (real sinks do, app streams do not; plain ALSA keeps every device). The next run with the outputs turned off sent "output lost" at once and "output back" only when they returned 5 s later. This proves the player's half on real outputs; the core's pause and resume on those events is proven by the scenarios. The owner's hand check passed afterwards. An output lost within milliseconds of a gapless track change may come back on the track before, from near its start. A file whose every packet fails to decode plays nothing and is skipped without a message. The status strip itself comes with milestone 4; until then the thin window shows these as errors.

### Step 3.6: AAC gapless

- **Goal:** `.m4a` (AAC) tracks are gapless: Calando reads the encoder delay and padding from the MP4 edit list or the `iTunSMPB` tag, which Symphonia ignores.
- **Audio check:** the AAC boundaries in `test-data/sounds/gapless` pass.
- **Done when:** the audio check passes; milestone 3's "done when" above is met.
- **Done (2026-12-26):** `crates/calando-core/src/trim.rs` finds which decoded frames of an MP4 track are its sound; `player.rs` drops the encoder's priming before them and stops at the end of the sound, so the padding never plays. The values come from the edit list when its time units are whole frames (the muxer wrote it, while a tag can be copied from another file), else from the `iTunSMPB` tag (exact in frames, as iTunes writes it), else from an edit list in coarser units, its length rounded up (ffmpeg's default 1/1000 s and Apple's 1/600 s can be about 20 frames off: a few frames of padding may then play, but no sound is cut). Symphonia parses the edit list but keeps it private, so Calando reads the file's `moov` box itself (capped at 64 MB); Symphonia passes the `iTunSMPB` tag through. A value that would leave no sound, or drop more than a second at either end, is ignored, so a wrong or copied tag cannot cut a track short. A seek decodes from the same time in the file and skips the priming's length more, which also primes the decoder, so the sound after a seek starts clean (before, the first 1024 frames after an AAC seek came out wrong). The trim position comes from each packet's timestamp, so a packet that fails to decode cannot shift it. New test album `test-data/sounds/gapless/aac-itunsmpb` (no edit list, the tag written with mutagen, as `tools/make-test-library.py` already does); `make-test-sounds.py` checks it has no edit list and an exact tag. Audio check: the 6 AAC boundaries (edit list and tag) pass with shift 0 and no silence, and a new check finds a seek in either album landing within 64 samples of the target (0 measured; a seek that forgot the priming lands 1115 samples off at 48 kHz). Breaking each part on its own failed the checks meant for it: no start trim and no end trim failed all 6 AAC boundaries, no priming in seeks failed both seek checks, no tag reading and no edit-list reading each failed only their own album. 13 unit tests cover the tag and edit-list parsing (versions 0 and 1, empty edits, coarse units, two edits ignored, the track found by its id, `moov` after `mdat` with a 64-bit size, a broken list) and the rule for ignoring values. Reviewed by reviewer agents (check plan and diff) and `/code-review`; they caught a copied tag able to cut a track short, a corrupt packet shifting the trim by a packet, Symphonia's track length being in the track's time units rather than frames, coarse edit lists cutting the last frames of ALAC tracks, a 32-bit overflow in the parser, the seek after-effect of the unprimed decoder, and the priority between tag and edit list; all fixed. Known gaps: no test file has coarse units or iTunes's 2112-frame priming (no local encoder makes them; unit tests only); HE-AAC (Symphonia decodes the core only) and fragmented MP4 were not tried; the reported track length still comes from the library scan, not from the trim.

## Milestone 4: Main screens

**Goal:** the real window as designed: window frame (sidebar, top bar, side panel, bottom bar, status strip, page history), Library with album grid and album detail, search, queue panel, now playing view. Keys, focus and screen-reader names as in `docs/design.md` sections 1-7, 12 and 14.

**Covers:** search in the core (title, artist, album artist, album, genre, decade, file name for untagged files; recent searches stored locally); art in the window with the 16 MB in-memory budget and background loading (section 16); Back and Forward with keys and mouse side buttons; focus rules (starting focus per page, outline only after a key press).

**Open questions answered here:**

- Software or GPU renderer. Software stays the default (it won on memory); the GPU renderer is measured again on the real screens, and HiDPI scaling is tried.
- Art took 55 MB in the spike against about 30 MB expected, and it is not known whether Slint frees an image's memory when it is dropped. Both are settled by the art memory test.
- Mouse side buttons in tests are sent with XTest (`libXtst.so.6` through ctypes); AT-SPI cannot send buttons 8 and 9.

**Done when:** an AT-SPI check per screen passes (roles, names and actions from section 14); art stays within its 16 MB budget after scrolling the whole big-library grid; the whole app stays at or under 100 MB while playing with the big library after scrolling; CPU target held with the window idle; the owner's hand check with the keyboard and with Orca.

**Steps (approved by the owner 2026-12-26, with `unicode-normalization` and these choices: what leads to the artist page is hidden until milestone 5; Recently added uses the date a scan first saw the file, the file date when that is the same; search ranks a whole-name match first, then album before track).** Core first (4.1, 4.2: scenarios, in the sandbox), then the window from the outside in (4.3-4.10: AT-SPI checks, `tools/ui-check.py` grown into one check per screen, XTest for key presses, mouse side buttons and drags), then the measurements and the owner's hand check (4.11). The album grid comes early (4.5) because its art budget is the riskiest open question. The review loop of milestones 2 and 3 carries on. The real window replaces the thin window's screen in 4.3; until 4.5 the main area shows the thin window's track list, so the app stays usable after every step.

Not in milestone 4, because what they lead to comes in milestone 5: Home, the artist page (so the Artists tab, artist results in search, artist links and "Go to artist" are left out, not shown disabled), shuffle, playlists in the sidebar, the queue's History, the Problems view (the sidebar count shows; it opens with the view). Shortcuts are the section 12 defaults, fixed in code; `[keys]` makes them changeable in milestone 6. The Library opens on the Albums tab; remembering the last tab comes with the other window state in milestone 6.

### Step 4.1: Albums, track details and art for the window

- **Goal:** the core gives the window what the Library, album page and info dialogs need: the album list (grouped as in step 2.2) sorted by Artist, Album, Year or Recently added; an album's tracks in disc order, with its totals ("2 discs, 32 tracks, 2 h 4 min"); each track's format details (format, bit depth, sample rate, bitrate, ReplayGain values) stored by the scan, and an album's summary of them ("Mixed formats"); the date each track was first seen by a scan, for Recently added; Play an album or a list from a given track, with its "Next from" name ("Best of the 80s", "Tracks", "Search results"); the thumbnail file of each album, and a Thumbnails ready event (promised in step 2.5), so Scan finished no longer waits for thumbnails.
- **Scenarios cover:** the four sort orders on `messy-library.toml` (artist sort tag first, else "The" ignored; Year newest first; Recently added newest first); a compilation under "Various artists"; an album's tracks and totals; format details of each format in the messy library and "Mixed formats"; the first-seen date stays when a file is retagged or moved; Play album from track 3 fills "Next from" with the rest under the album's name; Scan finished comes before the thumbnails are made, and Thumbnails ready names the albums whose art changed; an album with no art has no thumbnail.
- **Done when:** scenarios pass; the thin window still works.
- **Done (2026-12-26):** the scan reads year (rule 15, also from ID3 TDRC, which lofty gives as a timestamp, and from a v2.3 TYER it upgrades), genres (ID3v1 numbers such as "(17)" turned into names by lofty) and the album-artist and artist sort tags (rule 14); database schema version 8 stores them with each track's first-seen time (kept when a file is retagged, and when it is moved and taken over by id), and clears stamps so the next scan reads every file again. `messy-library.toml` gained rules 14 to 16 and the case "years-genres-sort" (owner's approval 2026-12-26; renaming its "Low Tide" to "Still Water", which clashed with an older album, and marking its albums `art = "none"` approved the same day), so the library is now 37 albums and 71 tracks (tests naming 62 tracks, 65 files and schema 7 moved to 71, 74 and 8; the test-only schema from 8 to 9; the grouping scenarios now also compare the album year). `albums.rs`: album year, the four sort orders (one sort key per artist, from the first of its albums with a sort tag, so an artist's albums stay together; Unknown artist stays last whatever its tags), and totals ("2 discs, 4 tracks, 16 s"). `details.rs` reads format details when the window asks (Track info, Album info), not in the scan, so no schema column and no slower scan; an album's summary ("Mixed formats", "MP3 / 44.1 kHz", "FLAC 24-bit / 44.1 kHz"). New command Play list (name, tracks, start). Scan finished now comes before the thumbnails; Thumbnails ready follows, naming the hashes of the thumbnails made (empty when none changed), and a scan counts as running until then, so a Scan asked for meanwhile waits for it. `browse.feature`, 27 scenarios (outline rows counted), plus unit tests for the totals rounding and the sort keys. Test change: the shared scan steps and "the scan finishes" wait for Thumbnails ready. Breaking first-seen on a move and making Thumbnails ready name every album each made the scenarios meant for them fail. Reviewed by a reviewer agent and `/code-review`; they caught the test-only schema no longer upgrading anything (same length as the real one), "60 min" for albums just under an hour, thumbnails made before a write error not announced, a panic while making thumbnails reported as a failed scan, raw ID3 genre numbers, an artist's albums split when only some carry a sort tag, and a sort tag moving Unknown artist; all fixed. Known gaps: a file moved while Calando is closed, before the first scan after the upgrade, gets a new id and a new first-seen time (the upgrade clears stamps, as steps 2.5 and 2.6 did); a Scan pressed while thumbnails are made starts only after them, with no progress shown until then (seconds on the big test library; longer on a large first scan); format details that lofty cannot read leave the dialog fields empty.

### Step 4.2: Search in the core

- **Goal:** search as in `docs/design.md` sections 5 and 14: title, artist, album artist, album, genre, decade, and the file name of untagged files; case and accents ignored; words in any order, all must match; results by kind (tracks and albums; artists come with the artist page, playlists in milestone 5) with a top result and the matching part marked; the last 10 searches stored in the database.
- **Scenarios cover:** "bjork" finds "Björk"; Japanese, Cyrillic and Arabic names match as typed; "davis blue" finds "Blue in Green" by Miles Davis; "80s", "1980s" and "eighties" match 1980-1989 and "1985" does not match the year; an untagged file is found by its file name and says so; no results; the top result is the best match (a whole name before part of a name, then album before track); recent searches keep 10, newest first, no duplicates, survive a restart, and Clear empties them; a search over the 20,000-track library answers within 50 ms (measured, reported).
- **New library (expected):** `unicode-normalization` (splits "ö" into "o" plus its accent, so accents can be dropped; MIT/Apache-2.0, widely used). Asked for in the step.
- **Done when:** scenarios pass, the speed is recorded.

### Step 4.3: Window frame, keys and focus rules

- **Goal:** the frame of section 1 with the look of section 11: top bar (Back, Forward, search field, main menu with Quit, F10, Ctrl+Q), sidebar (Library, Problems count), main area, side panel and status strip places; F6 through the regions; landmarks; the shared focus-outline flag (shown after a key press, hidden by a click); the page history machinery with Alt+Left/Right and mouse buttons 8 and 9 passed on by every area; the Space rule and "text field first" (section 12); `/`, Ctrl+L and Ctrl+F to the search field; the window title while playing; tooltips with their shortcut; the sidebar shrinking to icons at a narrow width.
- **UI check:** regions and landmark names in F6 order; Back and Forward named and disabled with no history; Space plays and pauses with focus in the sidebar, presses a focused button, and types a space in the search field; `/` moves focus to the field; the window title follows the playing track; at a narrow width the sidebar items keep their names.
- **Done when:** UI check passes; the toolkit spike's AT-SPI check still passes.

### Step 4.4: Bottom bar and status strip

- **Goal:** the bottom bar of sections 1 and 14 (track info, Previous, Play/Pause, Next, Repeat, seek bar that jumps on release, volume with mute and the mouse wheel, Now playing and Queue buttons) and their shortcuts (Ctrl+Left/Right, Shift+Left/Right, Ctrl+Up/Down, Ctrl+M, Ctrl+R); the status strip (scan progress, failed-file count, 10-second messages as a live region, in the F6 cycle while shown). The core's skip messages from step 3.5 show here instead of as errors.
- **UI check:** names and states ("Repeat: all", "1:23 of 4:56", "Volume 60 percent", "Unmute", "Nothing playing"); Previous, Play and Next disabled with an empty queue; each shortcut does its action with focus in the main area; seek by keys; a skipped file's message reaches AT-SPI as an announcement and goes after 10 s; the strip joins the F6 cycle only while shown.
- **Done when:** UI check passes.

### Step 4.5: Album grid and art

- **Goal:** the Albums tab of sections 2 and 14 (cards, sort, keys, hover Play with Shift+Enter, card menu, playing mark) and art as section 16: thumbnails from the disk cache loaded off the UI thread, at most 16 MB in memory, the longest-unseen dropped first, a muted square while loading, the note tile for no art.
- **UI check:** card names ("Abbey Road, The Beatles, 1969"); arrows, Home, End, Page Up and Down; sort changes the order; Shift+Enter plays an album; Space on a card plays and pauses without opening it; starting focus on the first card when entered with F6.
- **Measure:** after scrolling the whole big-library grid, art memory stays within 16 MB while thumbnails did load (counted), and whether Slint frees dropped images (the two questions from the spike).
- **Done when:** UI check passes; the art memory result recorded (over budget: stop and report).

### Step 4.6: Album page, info dialogs and Back

- **Goal:** the album page of sections 2 and 14 (header with totals, Play/Pause, Add to queue with its message, `[...]` menu, track rows with the playing mark, disc headers, the artist column only when artists differ, missing files muted), the Album info and Track info dialogs with Copy path and Ctrl+I, and Back and Forward between the grid and album pages.
- **UI check:** start focus on Play when opened from the grid, and focus staying in the sidebar when a page is opened from there; Tab order; track row names ("2, Don't You (Forget About Me), Simple Minds, 4 minutes 23, playing"); Enter plays from that track, `q` adds it to the queue; Track info shows format and path, Escape closes and focus returns; Back from an album opened from a card far down the grid returns to that card at the same scroll position, by Alt+Left and by mouse button 8 over each region; Forward goes back to the album.
- **Done when:** UI check passes.

### Step 4.7: Tracks tab

- **Goal:** the Tracks tab (sortable columns, a second click reverses, Enter plays on through the list in its order as "Next from: Tracks"), the tab bar (Left and Right on it, Ctrl+Page Up/Down from the main area), each tab keeping its scroll and focus.
- **UI check:** "Title, sorted ascending" then descending; Enter plays and the queue says "Next from: Tracks"; switching tabs and back keeps focus and scroll.
- **Done when:** UI check passes.

### Step 4.8: Search results page

- **Goal:** the results page of sections 5 and 14 on top of step 4.2: tabs with counts (disabled when empty), top result, sections, the matching part in bold, one history entry per search, the Escape and leaving rules, recent searches under the empty field.
- **UI check:** typing keeps focus in the field; Enter and Down move into the results and never play; after typing "davis" one Back goes straight to the page before the search; Back from an opened result returns to the same text, tab, scroll and focus; leaving clears the field and Forward brings it back; Escape clears and returns; recent searches with Delete and Clear; "Nothing found for 'xyz'".
- **Done when:** UI check passes.

### Step 4.9: Queue panel

- **Goal:** the Queue tab of sections 6 and 14 (Now playing row, "Next in queue" with Clear, "Next from" with its name and count, jump, remove, Alt+Up/Down, drag to reorder, live updates keeping focus, the empty text), F9, and opening the panel without moving focus into it.
- **UI check:** row names ("So What, Miles Davis, 1 of 2"); jumping in each part as section 14 says; Delete moves focus to the next row; Alt+Up on the first "Next from" track makes it hand-added; a drag moves a track; with focus on a row, removing a row above it keeps focus on the same track; F9 opens the panel and focus stays where it was.
- **Done when:** UI check passes.

### Step 4.10: Now playing view and narrow window

- **Goal:** the Now playing tab of sections 7 and 14 (big art, links, Next up, Show queue), Ctrl+Page Up/Down between the panel's tabs, and the narrow window's panel sliding over the main area, closed by Escape.
- **UI check:** the group name "Now playing: ... by ..., from ..."; on a track change the view updates with focus on the same link; Next up jumps; at a narrow width the panel covers the main area and Escape closes it.
- **Done when:** UI check passes.

### Step 4.11: Measurements and hand check

- **Goal:** the milestone's numbers and the renderer question.
- **Measure:** the whole app with the big library while playing, after scrolling every page: at or under 100 MB; CPU with the window idle while playing within the target; the GPU renderer and HiDPI scaling tried on the real screens, with memory and CPU, for the owner to choose (software stays the default unless the owner chooses otherwise).
- **Hand check:** the owner, with the keyboard only and with Orca: browse, search, play, edit the queue; also what AT-SPI cannot see: the focus outline only after a key press, tooltips, hover states.
- **Done when:** numbers recorded and within the targets (or the owner accepts them with their reason); the hand check passes; milestone 4's "done when" is met.

## Milestone 5: The other screens

**Goal:** everything else in the first-version scope that has a screen.

**Covers:** shuffle; playlists and playlist folders in the database, with `.m3u` import and export; play history, stored only locally; Home (recently played, recently added, most played); artist page (discography, top tracks from local play counts); the library problems view with its row menu and Ignore, plus the Missing group for playlist entries whose file is gone. Ratings, likes and play-count export are not in the first-version scope (`docs/exploration.md`), except that play counts feed Home and the artist page.

**Done when:** scenarios for each feature pass; an AT-SPI check per screen passes; a playlist survives a track being renamed on disk; `.m3u` export and import of the same playlist gives the same tracks in the same order.

## Milestone 6: Settings, theme file, shortcuts, EQ, sleep timer

**Goal:** everything configurable is configurable, as `docs/design.md` sections 12, 13 and 15 and `docs/config-format.md` describe.

**Covers:** first start screen (offer `~/Music`, or a folder picker); settings page (music folders, volume levelling, theme); writing `config.toml` with `toml_edit`, keeping the user's comments, and never writing a file that could not be read; app state (volume, window size, last tab, scroll position) in the database; built-in Dark and Light themes and user themes with a `base`; `[keys]` remapping and the `?` shortcut list; config and theme warnings in the status strip, the settings page and error output; the 10-band EQ with presets and no clipping, saved under `[eq]`; the sleep timer with its 10-second fade.

**New libraries:** `toml_edit` (chosen in step 7 of Phase 2).

**Done when:** scenarios pass, including a hand-edited `config.toml` keeping its comments after a change on the settings page, and a theme with a bad value still starting; an audio check shows the EQ at flat changes no samples and a boost never clips; an AT-SPI check for the settings page, EQ popup and sleep timer.

## Milestone 7: MPRIS

**Goal:** media keys, the Xfce panel controls and `playerctl` control Calando and show what is playing.

**Covers:** play, pause, next, previous, seek, volume, shuffle and repeat over MPRIS; track metadata and art for the panel; position updates. Kept in its own small module (Linux only).

**New libraries (expected):** an MPRIS or D-Bus library such as `mpris-server` or `zbus`. Approved in the step.

**Done when:** scenarios drive Calando with `playerctl` and check its answers; the owner's hand check with real media keys and the Xfce panel.

## Milestone 8: Local install and wrap-up

**Goal:** the owner uses Calando as their everyday player, installed the Phase 3 way (`docs/install.md`).

**Covers:** an install script that builds, copies the program to `~/.local/bin` and adds a menu entry and icon under `~/.local/share`, plus its uninstall; a full measurement run (memory, CPU, scan, rescan, startup) against every target; the manual checklist (headphones, media keys, Orca, mouse side buttons, real library); README updated; `roadmap.md` Phase 3 ticked.

**Decided at this point, with the owner:** whether `spikes/` is deleted or kept, and the app ID (only needed for the menu entry and the later Flatpak).

**Done when:** every check in `tools/check.sh` passes, every target in `docs/measurements.md` is met or explained, and the manual checklist is done.

**Not in Phase 3:** Flatpak and the Flathub checks in `docs/install.md` ("To check when packaging"); they come with the first public release.

## Where the open questions are answered

| Open question (from Phase 2) | Milestone |
|---|---|
| Cargo cache location in the sandbox | 0 (step 0.1) |
| Spike baseline rose from 75 to 82 MB, cause not found | 1 (step 1.5, first real baseline) |
| Tag reader | 1 (step 1.2) |
| Database location | 2 (step 2.1) |
| Scan, rescan and startup targets | 2 (step 2.3) |
| What counts as a duplicate | 2 (step 2.6) |
| CPU over 2% while playing | 3 |
| AAC gapless in `.m4a` | 3 |
| Software or GPU renderer, HiDPI | 4 |
| Art 55 MB against about 30 MB expected; does Slint free dropped images | 4 |
| Mouse side buttons in automated tests (XTest) | 4 |
| Wayland and a real screen reader (untested in the spike) | 4 (Orca), 8 (Wayland, if the owner wants it checked) |
| Flathub checks | after Phase 3 (public release) |
