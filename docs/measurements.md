# Calando: measurements

How: `docs/exploration.md`, "Testing and measuring". PSS sampled every second for 60 s; CPU as percent of one core. Targets: at most 100 MB (ideally about 50 MB) for the whole app with a 20,000-track library; under 2% CPU while playing with the window idle.

| Date | Commit | What | File | PSS peak / steady | CPU avg / max |
|---|---|---|---|---|---|
| 2026-12-22 | 53b4044 | Engine spike, GStreamer (pulsesink), command line, no window | 44.1 kHz FLAC | 13.0 / 13.0 MB | 1.52% / 2% |
| 2026-12-22 | 53b4044 | Engine spike, GStreamer (pulsesink), command line, no window | 48 kHz FLAC | 13.1 / 13.1 MB | 1.54% / 3% |
| 2026-12-22 | 53b4044 | Engine spike, Symphonia (cpal, ALSA), command line, no window | 44.1 kHz FLAC | 6.1 / 6.0 MB | 2.07% / 3% |
| 2026-12-22 | 53b4044 | Engine spike, Symphonia (cpal, ALSA), command line, no window | 48 kHz FLAC | 5.9 / 5.9 MB | 1.71% / 3% |

CPU is read from the kernel in 10 ms steps once a second, so single readings jump in whole percents; the averages are what count.
