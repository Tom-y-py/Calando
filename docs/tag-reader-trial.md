# Step 1.2 trials: encoding detector and tag reader

Run 2026-12-25 on `test-data/messy/` (all 63 audio files). Code: `spikes/tags/`
(throwaway). Reproduce:

```
cd spikes/tags && cargo run -- ../../test-data/messy reads.jsonl
python3 compare.py ../../crates/calando-core/tests/messy-library.toml reads.jsonl
```

## Trial 1: chardetng on old tag text (rule 12)

Old tag text (marked Latin-1, bytes above 127) read straight from the files,
pooled per folder, valid UTF-8 checked first, then chardetng with no hint.

| Folder | Guess | Problem row | Right? |
|---|---|---|---|
| Old/Les Etoiles (real Latin-1, French) | windows-1252, same text as Latin-1 | none | yes |
| Old/Zabi Hlasy (Czech) | windows-1250 | yes | yes |
| Old/Jiri Kun (Czech, one short track) | windows-1250 | yes | yes |
| Old/Los Ninos (Spanish, with "…") | windows-1252 | yes | yes |
| Old/Teply Veter (Russian) | windows-1251 | yes | yes |
| Old/Gruene Wiese (UTF-8 bytes) | UTF-8 | yes | yes |

All six right, all decoded text matches the spec. No other folder in the messy
library has old tag text, so no false alarms.

Side check: chardetng accepts a country hint. With a Czech hint (as if taken
from the system language), the French and Spanish folders turn into Czech
(`Là` would read `Lŕ`). So Calando gives no hint.

## Trial 2: tag reader

Each reader's title, artist, album, album artist, track, disc and length
compared with the spec, file by file.

| | lofty 0.26 | Symphonia 0.6 |
|---|---|---|
| Files fully right | 63/63 | 58/63 |
| Old encodings | right (keeps the original bytes, says which frames are Latin-1) | wrong: bytes 0x80–0x9F become "�" before Calando sees them, and it does not say which frames were Latin-1, so rule 12 cannot work |
| WAV with ID3 | right | no tags read |
| ID3v1 + ID3v2 | ID3v2 wins | both returned; Calando would pick (fixable) |
| Multi-value artist (FLAC) | right | right |
| MP4, Ogg, Opus | right | right |
| Broken, empty, unreadable files | fail | fail |

Symphonia's two real gaps (old encodings, WAV) could only be closed by writing
our own ID3 reader. lofty closes both.

lofty: MIT or Apache-2.0, 12 small dependencies (flate2, crc32fast,
byteorder, ogg_pager, ...), all licenses allowed by `deny.toml`.

Notes for the scanner:
- lofty reports an unreadable file as "failed to parse file". To show "no
  read permission" as the reason, Calando opens the file itself first.
- The test library has multi-value artists only in FLAC; rule 7 also names
  ID3v2.4 and MP4, which these trials did not cover.

## Result

- chardetng: passes, used as rule 12 says. Adds `chardetng` and
  `encoding_rs` (already its dependency; does the decoding).
- Tag reader: lofty recommended. Waiting for the owner's OK to add it.
