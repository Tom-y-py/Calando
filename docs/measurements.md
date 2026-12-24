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
