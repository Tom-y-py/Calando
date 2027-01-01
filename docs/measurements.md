# Calando: measurements

How: `docs/exploration.md`, "Testing and measuring". PSS sampled every second for 60 s; CPU as percent of one core. Targets: at most 100 MB (ideally about 50 MB) for the whole app with a 20,000-track library; under 2% CPU while playing with the window idle.

| Date | Commit | What | File | PSS peak / steady | CPU avg / max |
|---|---|---|---|---|---|
| 2026-12-22 | 53b4044 | Engine spike, GStreamer (pulsesink), command line, no window | 44.1 kHz FLAC | 13.0 / 13.0 MB | 1.52% / 2% |
| 2026-12-22 | 53b4044 | Engine spike, GStreamer (pulsesink), command line, no window | 48 kHz FLAC | 13.1 / 13.1 MB | 1.54% / 3% |
| 2026-12-22 | 53b4044 | Engine spike, Symphonia (cpal, ALSA), command line, no window | 44.1 kHz FLAC | 6.1 / 6.0 MB | 2.07% / 3% |
| 2026-12-22 | 53b4044 | Engine spike, Symphonia (cpal, ALSA), command line, no window | 48 kHz FLAC | 5.9 / 5.9 MB | 1.71% / 3% |

CPU is read from the kernel in 10 ms steps once a second, so single readings jump in whole percents; the averages are what count.

## Toolkit spike

`tools/toolkit-measure.py`: the spike starts with 20,000 tracks, Play is pressed (seek bar ticks), the whole album grid scrolls automatically at high speed, then the window sits idle. PSS peak over the whole run, steady = median of the second half of the idle part. Startup = until the window shows (slightly before the first frame). UI only; the engine adds about 6 MB. Hard limit 80 MB, ideal about 40 MB.

| Date | Commit | What | PSS peak / steady | CPU idle avg / max | CPU scrolling avg | Startup |
|---|---|---|---|---|---|---|
| 2026-12-24 | 585b7d9 | GTK, GPU renderer (default), max 32 columns | 396 / 369 MB | 0.4% / 6% | 293% | n/a |
| 2026-12-24 | 585b7d9 | GTK, software renderer (cairo), max 32 columns | 382 / 382 MB | 1.9% / 38% | 380% | n/a |
| 2026-12-24 | de98a2c | GTK, GPU renderer (default), max 9 columns | 188 / 188 MB | 0.4% / 7% | 398% | 1.3 s |
| 2026-12-24 | de98a2c | GTK, software renderer (cairo), max 9 columns | 185 / 185 MB | 1.9% / 47% | 428% | 1.4 s |
| 2026-12-24 | de98a2c | GTK, GPU, max 9 columns, no art loaded | 79 / 79 MB | 0.7% / 7% | 22% | 1.1 s |
| 2026-12-24 | de98a2c | GTK, GPU, max 9 columns, malloc limited to 2 arenas | 175 / 170 MB | 0.6% / 4% | 410% | 1.5 s |
| 2026-12-24 | ca5b772 | Slint, GPU renderer (femtovg, default) | 166 / 166 MB | 1.3% / 2% | 134% | 0.7 s |
| 2026-12-24 | ca5b772 | Slint, software renderer | 75 / 75 MB | 0.6% / 2% | 159% | 1.8 s |
| 2026-12-24 | ca5b772 | Slint, GPU, no art loaded | 55 / 55 MB | 1.4% / 2% | 59% | 0.3 s |
| 2026-12-24 | ca5b772 | Slint, software, no art loaded | 19 / 19 MB | 0.6% / 1% | 61% | 0.1 s |

- The first two rows: GTK's grid keeps about 32 rows of cards alive, sized for the maximum column count, so 32 columns meant 1,024 cards with decoded art. Startup was not measured correctly (matched another open copy of the spike).
- Art costs about 105 MB: 288 live cards each decode a 600 px JPEG and keep a 160 px texture; only about 15 MB of it is allocator leftovers.
- Scrolling CPU is almost all JPEG decoding, for cards that are only on screen for a moment.
- Slint keeps at most 300 thumbnails (GTK keeps 288 cards alive), so the art load is comparable. Slint decodes art only for rows the list has built, which is part of why it scrolls with less CPU.
- The whole-grid scroll took about 22 s in Slint and 61-68 s in GTK with the same step per 16 ms timer tick: GTK's main thread was too busy to keep the timer on time.
- Slint's GPU renderer costs about 36 MB more than its software renderer without art, and about 90 MB more with art (likely the thumbnails also kept as GPU textures; not verified).
- Idle runs of 20 s (last two rows, and one repeat of the plain run that showed 5.2% idle CPU) are noisier than 60 s runs.

## UI and engine together

Slint spike, software renderer, with the Symphonia engine spike built in (`SPIKE_PLAY_FILE`), measured the same way with `tools/toolkit-measure.py`: Play starts the real engine, and the seek bar follows the engine's position. Sound went to a temporary silent PipeWire sink. The 90 s file played for the whole run (about 83 s).

| Date | Commit | What | File | PSS peak / steady | CPU idle avg / max | CPU scrolling avg | Startup |
|---|---|---|---|---|---|---|---|
| 2026-12-24 | 568a66a | Slint, software, engine built in but not used | none | 81.8 / 81.8 MB | 0.58% / 2% | 154% | 0.1 s |
| 2026-12-24 | 568a66a | Same, repeated | none | 81.7 / 81.7 MB | 0.55% / 2% | 155% | 0.1 s |
| 2026-12-24 | 568a66a | Slint, software, engine playing | 44.1 kHz FLAC | 86.5 / 86.5 MB | 2.74% / 7% | 150% | 0.1 s |
| 2026-12-24 | 568a66a | Slint, software, engine playing | 48 kHz FLAC | 87.7 / 87.7 MB | 2.23% / 3% | 157% | 0.1 s |

- Memory: the engine adds about 5-6 MB, as it did alone. Together they are under the 100 MB limit for the whole app but over the 50 MB ideal. Most of it is album art (about 55 MB, see above).
- The same spike without the engine code measured 75 MB at ca5b772 and 82 MB now, in two runs. Cause not found. Possibly the bigger program (35 MB, was 31 MB) or a change on the machine; not checked by measuring the old build again.
- CPU: over the 2% target while playing with the window idle, on both files. The engine adds about 1.7% (48 kHz) to 2.2% (44.1 kHz) on top of the UI's 0.6%, close to what the engine used alone. The extra on 44.1 kHz is the conversion to 48 kHz inside Calando's process (see `docs/engine-spike.md`, finding 5).
- Startup 0.1 s, where ca5b772 measured 1.8 s with the same renderer. Not explained; the window-shown check may fire earlier now.

## The real app (step 1.5)

`python3 tools/toolkit-measure.py --app calando`: the thin window (Slint, software renderer, no art) with music folders `test-data/sounds/gapless/flac` (four 30 s tracks, 44.1 kHz 16-bit FLAC, listed first) and the big library, 20,004 tracks in all. It waits for the scan, presses Play over AT-SPI, samples 60 s playing (one track change in that time), presses Pause and samples 60 s paused. Window idle throughout, sound to a temporary silent PipeWire output, desktop accessibility flag on (needed to press the buttons).

| Date | Commit | What | PSS playing peak / steady | CPU playing avg / max | PSS paused | CPU paused avg / max | Scan done | Startup |
|---|---|---|---|---|---|---|---|---|
| 2026-12-25 | step 1.5 | Calando, first run | 31.3 / 31.3 MB | 2.40% / 6% | 31.3 MB | 1.51% / 2% | 6.8 s | 0.07 s |
| 2026-12-25 | step 1.5 | Calando, repeated | 31.2 / 31.2 MB | 2.35% / 6% | 31.4 MB | 1.55% / 3% | 0.6 s | 0.03 s |
| 2026-12-25 | 59b7f5b | Before step 3.3: output at the file's rate, PipeWire converts to 48 kHz | 84.5 / 84.5 MB | 2.48% / 9% | 84.5 MB | 1.58% / 3% | 21.5 s | 0.06 s |
| 2026-12-25 | step 3.3 | Output at 48 kHz, Calando resamples with rubato | 57.0 / 57.0 MB | 2.56% / 12% | 57.0 MB | 1.23% / 2% | 1.7 s | 0.06 s |
| 2026-12-25 | step 3.3 | Same, repeated | 57.4 / 57.4 MB | 2.49% | | 1.23% | 1.7 s | |
| 2026-12-25 | step 3.3 | Same, cpal's native PipeWire output | 85.5 / 85.5 MB | 1.88% / 12% | | 0.50% / 2% | 20.5 s | |
| 2026-12-25 | step 3.3 | Same, repeated | 56.0 / 56.0 MB | 1.91% / 10% | | 0.53% / 2% | 1.7 s | |

- Memory: 31 MB with 20,004 tracks, playing. Under the 50 MB ideal for now, but there is no art yet, which cost about 55 MB in the spike. The track list is read straight from the core's list, not copied into the window.
- The spike's 75 to 82 MB rise cannot be compared here: those numbers were mostly art and the album grid, which the thin window does not have. It is looked at again when art comes in (step 2.5 and milestone 4).
- CPU playing: 2.35-2.40%, still over the 2% target, as in the spike (2.2-2.7%). The test file is 44.1 kHz, so the conversion to 48 kHz is included. Left for milestone 3 (native PipeWire output), as planned.
- CPU paused: about 1.5%. Pause keeps the output running and feeds it silence (step 1.3), so pausing saves only the decoding. Stopping or pausing the output stream itself is a milestone 3 item.
- Step 3.3 (CPU question, `docs/build-plan.md`): resampling 44.1 to 48 kHz in Calando costs the same as PipeWire's conversion did (2.49-2.56% against 2.48%, within run-to-run noise), so playing is still over the 2% target. cpal's native PipeWire output (needs `libpipewire-0.3-dev` and `libclang-dev` to build) brings it under: 1.88-1.91% playing and about 0.5% paused, so the ALSA layer itself cost about 0.6% (I expected less, since no conversion moved). Kept. Memory: the two runs with a slow first scan (21.5 s and 20.5 s, files partly out of the disk cache after builds) show about 85 MB, the fast ones about 57 MB, so the higher number goes with the slow scan, not with the output; why a slow scan leaves more memory was not checked.
- Scan done counts from start until the status line shows the count. The first run read the files from disk (6.8 s), the second from the disk cache (0.6 s; step 1.2 measured 0.5 s without the window).

## Scan, rescan and startup (step 2.3)

`cargo run --release -p calando-core --example scan-times -- test-data/big`: the core alone, through the same commands the window sends, with a fresh database in a temporary folder. Full scan = Scan sent on an empty database until Scan finished, saving included. Startup = core started with the library stored until the track list arrives. Rescan = Scan with nothing changed until Scan finished. 20,000 tracks (3 s of silence each, so tag and header reading dominate, as with real files).

| Date | Commit | What | Full scan | Startup, library stored | Rescan, nothing changed |
|---|---|---|---|---|---|
| 2026-12-25 | step 2.3 | first run: full scan with files not in the disk cache; startup and rescan right after it, so cached | 12.1 s | 0.042 s | 0.11 s |
| 2026-12-25 | step 2.3 | repeated, files in the disk cache | 0.59-0.60 s | 0.042-0.043 s | 0.10 s |
| 2026-12-25 | step 2.4 | repeated, watching on (2,396 folders) | 0.68 s | 0.041-0.042 s | 0.14 s |
| 2026-12-25 | step 2.5 | art on: pictures read and hashed, 1,449 album thumbnails made, files in the disk cache | 2.8-3.0 s | 0.051-0.052 s | 0.16 s |
| 2026-12-25 | step 2.6 | problems worked out after each scan and at start (1,919 in the big library); files in the disk cache | 2.89 s | 0.055 s (problems known at 0.092-0.094 s) | 0.20 s |

- The cold full scan cannot be repeated on purpose: emptying the disk cache needs root (`/proc/sys/vm/drop_caches`). 12.1 s is from the first run after the files had dropped out of the cache by themselves.
- Only the 12.1 s full scan is a cold number. Startup and rescan were only measured with the disk cache warm; a rescan checks just each file's modification time and size (about 5 µs a file warm), but its cold time was not measured.
- Step 2.5, art: the full scan now reads every embedded picture (a third of the big library's files embed a 600 px, 123 KB cover) and makes every thumbnail (`scan-times` starts with an empty art folder). First try, with SHA-256 and one thread: 12.7 s warm, of which 7.5 s thumbnails and about 3 s hashing (this CPU, an i7-9700F, has no SHA instructions: 263 MB/s). With BLAKE3 and thumbnails on half the cores (4): 2.8-3.0 s. A rescan with nothing changed also checks each folder image's stamp and that each thumbnail exists: 0.14 to 0.16 s. Real covers are often larger (1000-1500 px), so the first full scan of a real library will take longer; it happens once. The cold full scan with art was not measured: the first SHA-256 run took 37.5 s with some files out of the disk cache, which says little, and the cache cannot be emptied on purpose.
- Step 2.6, problems: startup still sends the track list first; the problems follow once the albums are grouped and the duplicates found (about 0.04 s more). The rescan grew from 0.16 to 0.20 s, most likely the same work on the scan thread; not checked further.
- Step 2.4, watching on: the full scan took 0.08-0.09 s longer and the rescan 0.03-0.04 s longer. The cause was not checked. Most likely the timings now include setting up the watch on 2,396 folders: the core sets it up before it reads its first command, and `scan-times` starts its clock when it sends Scan. All numbers stay far inside the proposed targets.

**Targets** (confirmed by the owner 2026-12-25; on this machine, per 20,000 tracks). He noted the 12.1 s cold full scan could be made faster later, with no rush:

| What | Target | Measured | Why this number |
|---|---|---|---|
| Startup with the library stored, until the list shows | 0.5 s | 0.05 s (step 2.5) | Feels instant; leaves room for the album and art data that later steps load at start |
| Rescan with nothing changed (warm cache) | 1 s | 0.16 s (step 2.5) | Runs at every start; must not be noticed |
| Full scan, files in the disk cache | 5 s | 2.9 s (step 2.5, art included) | Generous headroom for real files, which are larger and have more tags |
| Full scan, first time from disk | 60 s | 12.1 s | Happens once; the list fills in folder by folder meanwhile, so music can be played after the first folder |

## Search (step 4.2)

`cargo run --release -p calando-core --example search-times -- test-data/big`: the track list a full scan of the big library gives (20,000 tracks, 1,693 albums), grouped and indexed once, then each search run 21 times. The window will search on every key press. Target from the build plan: 50 ms.

| Date | What | Time |
|---|---|---|
| 2026-12-26 | grouping into albums, once per track list | 26 ms |
| 2026-12-26 | building the index, once per track list | 44 ms |
| 2026-12-26 | "e" (19,687 tracks and 1,579 albums match: the worst case) | 9.1 ms median, 9.3 ms slowest |
| 2026-12-26 | "a" (19,363 tracks) | 8.9 ms median, 9.2 ms slowest |
| 2026-12-26 | "night ri" (802 tracks) | 2.2 ms median, 2.3 ms slowest |
| 2026-12-26 | "love", "80s", "zzzz" (no match; the big library has no years) | 1.6-2.4 ms median, 2.5 ms slowest |

- Memory: the index keeps, for marking, 8 bytes for each byte of the titles and artists, about 4.7 MB for the big library (estimated from the text lengths by `search-times`, not measured), plus the folded text itself.
- The big library's tags are made up and short; real titles and genres are longer, so searches will be somewhat slower. A real library on this machine was not available.

## Album art memory (step 4.5)

`python3 tools/art-measure.py [--warm]`: the release build on `test-data/big` (1,718 albums, 1,449 distinct thumbnails), window 1280 x 800, software renderer. It pages the album grid from the first card to the last (172 Page Down presses, about 55 s) and back up, and samples PSS at the top, at the bottom and back at the top. The app's own counts come from `CALANDO_ART_STATS=1`. `--warm` scans and makes the thumbnails in a first run, then measures a second start.

| Date | Run | PSS at the top | at the bottom | back at the top | Loaded / dropped | Peak held |
|---|---|---|---|---|---|---|
| 2026-12-26 | cold | 91.1 MB | 108.4 MB | 108.4 MB | 3,721 / 3,558 | 16,691,200 bytes |
| 2026-12-26 | cold | 70.1 MB | 87.3 MB | 87.3 MB | 3,722 / 3,559 | 16,691,200 bytes |
| 2026-12-26 | warm | 68.4 MB | 85.7 MB | 85.7 MB | 3,721 / 3,558 | 16,691,200 bytes |

- Within budget: the most held at once is 16.69 MB of the 16.78 MB budget (163 thumbnails of 160 x 160 RGBA), and scrolling the whole grid adds about 17 MB, then stays flat.
- Slint frees dropped images: 3,558 drops (about 350 MB of pixels) leave no growth after the cache is full, so the spike's question is answered.
- The first scan is not the main cost (cold 70.1 against warm 68.4 at the top); the first cold run's 91.1 MB was not repeated, cause not known.
- Open for step 4.11: the window starts at about 68 MB on the big library, against 31 MB for step 1.5's thin window with 20,004 tracks. What the extra memory is has not been found yet.

## The whole app (step 4.11)

`python3 tools/app-measure.py [--env NAME=VALUE]`: the release build on `test-data/big` plus `test-data/sounds/gapless/flac` (20,004 tracks), window 1280 x 800, software renderer, empty config, data and cache folders. After the scan and the thumbnails it goes through every page with keys: the album grid paged to the end and back, the Tracks tab to its end and back, a track played from the Tracks tab ("Next from" then holds every track), a search typed letter by letter ("rain"), an album page, the queue panel to its end and back, the Now playing tab. Then it plays the gapless test album (30 s tracks; the big library's are 3 s, which would change track about 20 times a minute) and samples 60 s with the window idle and the side panel open on Now playing. "Peak" is the most PSS seen over all pages and the idle sample.

| Date | Commit | What | PSS at start | after the grid | after the search | Peak | PSS idle playing | CPU idle playing avg / max | Queue rebuild median / slowest |
|---|---|---|---|---|---|---|---|---|---|
| 2026-12-27 | ce1b9f2 | Before the fixes | 94.8 MB | 112.5 MB | 176.8 MB | 177.1 MB | 177.1 MB | 2.55% / 5% (3 s tracks) | 7.8 / 20.5 ms |
| 2026-12-27 | ce1b9f2 | Same, `GLIBC_TUNABLES=glibc.malloc.arena_max=1` | 69.7 MB | 75.9 MB | 142.0 MB | 144.3 MB | 144.3 MB | 2.79% / 7% (3 s tracks) | 9.9 / 22.2 ms |
| 2026-12-27 | 8804d06 | Rows on demand, two malloc arenas | 67.8 MB | 81.6 MB | 104.9 MB | 108.8 MB | 105.2 MB | 1.91% / 3% | 1.1 / 3.7 ms |
| 2026-12-27 | 8804d06 | Same, repeated | 70.0 MB | 82.7 MB | 104.7 MB | 108.7 MB | 103.8 MB | 1.90% / 3% | 1.1 / 3.7 ms |
| 2026-12-27 | 8804d06 | Same, one arena (`GLIBC_TUNABLES`) | 68.7 MB | 74.7 MB | 103.3 MB | 106.4 MB | 100.4 MB | 1.93% / 3% | 1.2 / 5.7 ms |
| 2026-12-27 | 8804d06 | Same, two arenas, `SLINT_SCALE_FACTOR=2` | 74.2 MB | 87.4 MB | 110.9 MB | 114.1 MB | 107.0 MB | 1.93% / 4% | 1.1 / 5.3 ms |
| 2026-12-27 | step 4.11 | Smaller search index | 70.6 MB | 82.3 MB | 97.1 MB | 101.0 MB | 92.3 MB | 1.93% / 3% | 1.1 / 5.4 ms |
| 2026-12-27 | step 4.11 | Same, repeated | 69.8 MB | 82.7 MB | 96.7 MB | 102.4 MB | 95.4 MB | 1.91% / 3% | 1.2 / 3.9 ms |

- The 68 MB start of step 4.5 is explained: glibc gives each thread that allocates its own memory pool (arena) and keeps freed memory there, and the scan threads left about 25 MB of it. The app now limits itself to two arenas at start (`set_up_malloc` in `main.rs`); one arena saves another 2-4 MB in these runs with the same CPU and scan time, two were kept so threads that allocate at once wait on each other less.
- Long lists made a full row for every track: about 15 MB for the queue panel's 20,004 rows, and about 45 MB on the heap while typing a search, as the first letter matches nearly every track and the rows were made again for each letter. Rows are now made only when Slint asks for them (`rows.rs`), which is for the rows on screen; the queue rebuild went from 7.8 ms to 1.1 ms median (part of the work now happens in the next frame, so the two numbers are not quite the same measure).
- The search index (built on the first search and kept) took 11.5 MB for 1.0 MB of track text, measured with a counting allocator in a throwaway program on the same 20,004 tracks: each title and artist kept eight bytes of source position per byte, and every text kept the spare room it grew with. The positions are now dropped where every byte stayed in place (most names), the spare room is given back, and the rare file-name entry is boxed: 4.4 MB. Matching is unchanged. Typing "r" still makes about 5 MB of hits (19,264 tracks) for a moment.
- Within the 100 MB target now: 92-95 MB playing with the window idle after every page. The highest reading is 101-102 MB for a moment on the Now playing tab (its big art is decoded from the original), before the idle sample; the owner accepted this on 2026-12-28. The rest at the peak: the program file itself about 22 MB, the art cache within its 16 MB budget.
- CPU idle while playing is 1.90-1.93%, under the 2% target, the same as step 3.3's thin window (1.88-1.91%): the window costs nothing measurable when idle, the Now playing tab open included. The first run's 2.55% came from the 3 s tracks.
- Scale factor 2 (HiDPI) adds about 5-6 MB (the window's pixels at twice the size each way) and no CPU. The window was not looked at during the run, so whether it showed at scale 2 on screen is not checked beyond the memory.
- The scan and thumbnails settled in 6.2 s in every run after the first (22.2 s, files partly out of the disk cache).

## The whole app with milestone 5 (step 5.11)

`python3 tools/app-measure.py`: as step 4.11, after also going through Home, its "Show all" pages, a playlist of 5,000 tracks, its folder, the Artists tab, an artist's page, the problems and the play history, with 100,000 stored plays. `--plain` leaves the new pages and data out. Run on the invisible screen (`tools/hidden-desktop.sh`).

| Date | What | PSS at start | Highest at a page | PSS idle playing | CPU idle playing avg / max | Queue rebuild median / slowest |
|---|---|---|---|---|---|---|
| 2026-12-31 | Only the hidden pages' rows left out | 80.1 MB | 123.4 MB | 111.9 MB | 2.38% / 7% (PC busy) | 2.6 / 8.0 ms |
| 2026-12-31 | All the changes below | 74.3 MB | 107.8 MB | 99.2 MB | 2.59% / 6% (PC busy) | 2.4 / 7.2 ms |
| 2027-01-01 | Same, quiet PC | 74.6 MB | 110.1 MB | 100.6 MB | 2.01% / 5% | 1.3 / 5.1 ms |
| 2027-01-01 | Same, `--plain`, quiet PC | 75.8 MB | 105.5 MB | 100.3 MB | 2.04% / 3% | 1.5 / 7.5 ms |

- The targets, 100 MB and 2%, are missed by 0.6 MB and 0.01 points. The owner accepted these numbers on 2027-01-01; the targets stay as they are.
- The new pages and their data cost nothing measurable once left: the run without them gives the same memory and CPU.
- CPU was 1.90-1.93% in step 4.11, so it may have crept up a little, or it varies between runs. Measure again in milestone 6.
- Before the changes it was about 120 MB idle. What brought it down: pages that do not show keep no rows (with a full page of problems, hidden rows also doubled the CPU while playing); blocks from 64 KB on, thumbnails among them, go straight back to the system (5 MB in a shorter run); freed memory is given back 3 s after art loads, searches, page changes and scans; the search index (4.4 MB) and the problem lists (3 MB) go when their page is left. The first letter typed after coming back to the search builds the index again: 44 ms with 20,000 tracks.
- Play history is read after every play. It grouped all plays by track, 80 ms with 100,000 of them; it now goes back from the newest and stops at the limit, about 0.25 ms. In the worst case, the same few tracks played over and over, it is about 40 ms in a trial outside the app, no slower than before.
- Still possible if memory grows: link-time optimisation takes 3.2 MB off the program's code (thin) or 6.7 MB (fat), for release builds of 219 s or 335 s instead of about 51 s.
- PSS splits the program file between all processes that use it, so a second Calando open at the same time makes the reading about 12 MB too low. Close it before measuring; "calando" in the breakdown should be about 24-26 MB.
