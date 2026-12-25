Feature: Scanning the music folders

  Calando walks the music folders and reads every audio file's tags into a
  track list: title, artist, album, track number, length and file path. A file
  it cannot read is listed as failed, with the reason.

  These scenarios scan the messy test library, test-data/messy/, made by
  "python3 tools/make-test-library.py --messy". Its specification is
  tests/messy-library.toml; file paths below are relative to test-data/messy/.
  Step 1.2 builds only the track list: albums, art, duplicates and the other
  problem groups come in milestone 2. In the tables an empty cell means "no
  value", and several artist values are shown joined with ", " (rule 7).

  Background:
    Given the messy test library is the only music folder
    When Calando scans the music folders

  Rule: Only audio files are picked up

    Scenario: The whole library
      Then it finds 62 tracks and 3 failed files

    Scenario: Audio files are found by extension, whatever the case
      Then these files are tracks:
        | file                               |
        | Test Pattern/Formats/01 Flac.flac  |
        | Test Pattern/Formats/02 Mp3.mp3    |
        | Test Pattern/Formats/03 Aac.m4a    |
        | Test Pattern/Formats/04 Alac.m4a   |
        | Test Pattern/Formats/05 Vorbis.ogg |
        | Test Pattern/Formats/06 Opus.opus  |
        | Test Pattern/Formats/07 Wav.wav    |
        | Tape Hiss/Neon Rain/03 LOUD.MP3    |

    Scenario: Other files, hidden files and link loops are skipped silently
      Then these files are neither tracks nor failed:
        | file                                   |
        | Tape Hiss/Neon Rain/notes.txt          |
        | Tape Hiss/Neon Rain/back.jpg           |
        | Tape Hiss/Neon Rain/Neon Rain.m3u      |
        | Tape Hiss/Neon Rain/._01 Neon Rain.mp3 |
        | .Trash/deleted.mp3                     |
      And no file is found through "Links/loop"

  Rule: A file that cannot be read is listed as failed, with the reason

    Scenario: Broken, empty and locked files
      Then the failed files are:
        | file             | reason                         |
        | Misc/broken.mp3  | Not a valid audio file         |
        | Misc/locked.ogg  | No permission to read the file |
        | Rips/empty.flac  | File is empty                  |

  Rule: A track is read with its title, artist, album, number and length

    Scenario: Every format, track numbers like "3/10", several artists in FLAC, MP3 and MP4
      Then these tracks read:
        | file                                     | title        | artist          | album        | number | length |
        | Tape Hiss/Neon Rain/01 Neon Rain.mp3     | Neon Rain    | Tape Hiss       | Neon Rain    | 1      | 5 s    |
        | Test Pattern/Formats/01 Flac.flac        | Flac         | Test Pattern    | Formats      | 1      | 4 s    |
        | Test Pattern/Formats/02 Mp3.mp3          | Mp3          | Test Pattern    | Formats      | 2      | 4 s    |
        | Test Pattern/Formats/03 Aac.m4a          | Aac          | Test Pattern    | Formats      | 3      | 4 s    |
        | Test Pattern/Formats/04 Alac.m4a         | Alac         | Test Pattern    | Formats      | 4      | 4 s    |
        | Test Pattern/Formats/05 Vorbis.ogg       | Vorbis       | Test Pattern    | Formats      | 5      | 4 s    |
        | Test Pattern/Formats/06 Opus.opus        | Opus         | Test Pattern    | Formats      | 6      | 4 s    |
        | Test Pattern/Formats/07 Wav.wav          | Wav          | Test Pattern    | Formats      | 7      | 4 s    |
        | Mira Sol/Out of Order/a.flac             | Third        | Mira Sol        | Out of Order | 3      | 4 s    |
        | Mira Sol/Out of Order/c.flac             | No Number    | Mira Sol        | Out of Order |        | 4 s    |
        | Ana Reyes/Two Voices/01 Echo Chamber.flac | Echo Chamber | Ana Reyes, Kito | Two Voices   | 1      | 4 s    |
        | Ana Reyes/Two Voices/04 Night Bus.mp3     | Night Bus    | Ana Reyes, Kito | Two Voices   | 4      | 4 s    |
        | Ana Reyes/Two Voices/05 Last Tram.m4a     | Last Tram    | Ana Reyes, Kito | Two Voices   | 5      | 4 s    |

  Rule: A file without a title tag shows its file name as the title

    Scenario: No tags at all, or no title tag
      Then these tracks read:
        | file                            | title              | artist   | album    |
        | Unsorted/track01.mp3            | track01            |          |          |
        | Unsorted/Some Song.flac         | Some Song          |          |          |
        | Unsorted/04 - no title here.mp3 | 04 - no title here | Mira Sol | Heatwave |

  Rule: Old tag text is read in the encoding detected for its folder (rule 12)

    Scenario: Old encodings, real Latin-1, correct UTF-16, and ID3v1 with ID3v2
      Then these tracks read:
        | file                              | title                     | artist               | album           |
        | Old/Les Etoiles/01 La ou.mp3      | Là où dansent les étoiles | Les Étoiles          | Été             |
        | Old/Zabi Hlasy/01 Prilis.mp3      | Příliš žluťoučký kůň      | Žabí Hlasy           | Úpění           |
        | Old/Zabi Hlasy/02 Pel.mp3         | Pěl ďábelské ódy          | Žabí Hlasy           | Úpění           |
        | Old/Jiri Kun/01 Reka.mp3          | Řeka                      | Jiří Kůň             | Léto            |
        | Old/Los Ninos/01 Manana.mp3       | Mañana es otro día…       | Los Niños del Mañana | Corazón de León |
        | Old/Teply Veter/01 Vesna.mp3      | Весна идёт                | Тёплый Ветер         | Весна           |
        | Old/Gruene Wiese/01 Oelbaum.mp3   | Ölbaum an der Straße      | Grüne Wiese          | Sommer in Köln  |
        | Old/Both Tags/01 Both.mp3         | Right Title               | Night Ferry          | Both Tags       |

    Scenario: One problem per folder whose text differs from Latin-1
      Then the tag problems are:
        | folder           | reason                                                    |
        | Old/Gruene Wiese | Old text encoding, read as UTF-8                          |
        | Old/Jiri Kun     | Old text encoding, read as Central European (Windows-1250) |
        | Old/Los Ninos    | Old text encoding, read as Western European (Windows-1252) |
        | Old/Teply Veter  | Old text encoding, read as Cyrillic (Windows-1251)         |
        | Old/Zabi Hlasy   | Old text encoding, read as Central European (Windows-1250) |

  Rule: Non-Latin names come through unchanged

    Scenario: Japanese, Cyrillic and Arabic
      Then these tracks read:
        | file                              | title          | artist         | album          |
        | Hikari/夜明けの交差点/01 始発電車.flac | 始発電車       | 星野ひかり     | 夜明けの交差点 |
        | Veter/Белые ночи/01 Северный ветер.ogg | Северный ветер | Северный Ветер | Белые ночи     |
        | Waha/أغاني الصحراء/01 رمال.mp3     | رمال           | فرقة الواحة    | أغاني الصحراء  |
