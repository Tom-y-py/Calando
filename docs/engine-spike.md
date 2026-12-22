# Calando: audio engine spike results

Date: 2026-12-22. Criteria: `docs/exploration.md`, "Audio engine: paper check and criteria".
Code: `spikes/engine/` (throwaway). Measuring: `python3 tools/engine-check.py`, raw results in `test-data/engine-results.json`.

Setup: Debian 13, PipeWire 1.4.2 at a fixed 48 kHz, GStreamer 1.26.2, Symphonia 0.6.1, cpal 0.18.2, Rust 1.100, release builds. All checks played into temporary virtual outputs and recorded what reached PipeWire.

## Results

| # | Criterion | GStreamer | Symphonia |
|---|---|---|---|
| 1 | Plays all 7 formats (hard) | Pass, 8/8 files | Pass, 8/8 files |
| 2 | Unchanged output, 48 kHz FLAC/WAV, 16 and 24 bit (hard) | Pass, 4/4 sample-exact | Pass, 4/4 sample-exact |
| 3 | Gapless FLAC and MP3 (hard) | **Fail**: FLAC 3/3, MP3 0/6 (about 40 ms of silence at every boundary) | Pass: FLAC 3/3, MP3 6/6 |
| 4 | PipeWire, output switch (hard) | Pass (automated) | Pass (automated and by hand with real headphones) |
| 5 | Seeking (hard) | Pass, 16/16 | Pass, 16/16 |
| 6 | Gapless Vorbis, Opus, AAC, ALAC | Vorbis 3/3, Opus 3/3, ALAC 3/3, AAC 2/3 (one boundary 1 sample off) | Vorbis 3/3, Opus 3/3, ALAC 3/3, AAC 0/3 (23–38 ms gaps) |
| 7 | Memory (PSS), playing FLAC | 13.0 MB | 6.0 MB |
| 8 | CPU, 44.1 kHz file / 48 kHz file | 1.5% / 1.5% | 2.1% / 1.7% |
| 9 | Own code needed | Least: EQ, ReplayGain, volume and resampling are built in. Crossfade is hard (two pipelines and a mixer) | More: resampling between tracks of different rates, volume, ReplayGain (simple), EQ (moderate), AAC gapless if wanted. Crossfade is easy (mix two decoders) |
| 10 | Packaging on Linux | Needs GStreamer plus plugin sets (base, good, libav for AAC/ALAC) on the system or in the Flatpak runtime | One program; needs only libasound and libopus (or libopus built in) |
| 11 | Windows later | Possible but heavy: GStreamer and its plugins must be shipped along | Easy on paper: pure Rust plus cpal (WASAPI); libopus builds on Windows. Not tried |

Spike code size: GStreamer engine 185 lines, Symphonia engine 372 lines.

## Findings worth keeping

1. **GStreamer ignores MP3 gapless info.** Both of its MP3 decoders return 1,324,800 samples for a track that is 1,322,998 long: the encoder delay and padding from the LAME header are not trimmed. MP3 is most of the owner's collection.
2. **GStreamer's `pipewiresink` skips audio.** About 1024 samples (one PipeWire processing block) at stream starts and at some track changes, and it scrambles planar audio from the libav AAC and ALAC decoders. With `pulsesink` (through PipeWire's PulseAudio layer) and interleaved audio, both problems are gone. All GStreamer results above use `pulsesink`; the `pipewiresink` run passed only 9/24 gapless boundaries.
3. **Symphonia has no MP4 gapless support**, as its README says: AAC in `.m4a` has gaps. ALAC is gapless anyway (lossless, no encoder delay). Fixing AAC means reading the MP4 edit list (or the `iTunSMPB` tag) ourselves, or helping upstream.
4. **Both engines pass samples unchanged.** 16- and 24-bit files arrive in PipeWire sample-exact.
5. **CPU depends on where 44.1 kHz is converted to 48 kHz.** Symphonia's output goes through ALSA's PipeWire plugin, which converts inside Calando's process; `pulsesink` leaves it to the PipeWire server. On a 48 kHz file both are close (1.5% and 1.7%). cpal's native PipeWire mode (needs extra build packages) would likely move the conversion out of Calando.
6. **Test lesson:** a pure sweep can't be lined up reliably (it looks like a pure tone over short stretches); the gapless album now has noise mixed in. A click detector works for lossless files only, since separately encoded lossy tracks always leave a small artefact at the cut.

## Known gaps in the Symphonia spike code (not engine limits)

- A seek past the end of a file reports an error instead of "finished".
- Tracks with a different sample rate or channel count than the first stop playback.
- A seek right after the decoder has moved on to the next track seeks in that next track.

## Checked by hand

Done by the owner on 2026-12-22 with real headphones: on Symphonia, no dropouts were heard at track changes, and unplugging and plugging in the headphones did not stop playback. The owner judged Symphonia better than GStreamer.

## Decision

Symphonia, chosen by the owner on 2026-12-22.

## Recommendation (as given)

**Symphonia.** It passes every hard rule; GStreamer fails hard rule 3 on MP3, the owner's main format, because of a decoder limitation, not our code. Symphonia also uses half the memory, packages as one program, and fits the Windows-later plan.

The price is more of our own code: resampling for tracks with different sample rates, ReplayGain, EQ, and AAC gapless if `.m4a` files matter. Each is a known, bounded task, and crossfade later becomes easier, not harder.
