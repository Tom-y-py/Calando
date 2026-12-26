Feature: What the Library and album pages are built from

  Step 4.1. The core hands the window the album list in the four sort orders
  of docs/design.md section 14, an album's tracks with their totals, each
  track's format details for Track info and Album info, and plays an album or
  a list from a chosen track. The scan stores when it first saw each file, for
  "Recently added", and makes thumbnails after it reports Scan finished, so a
  big library is browsable before its art is ready.

  Expected values come from crates/calando-core/tests/messy-library.toml
  (rules 14 and 15) wherever the spec has them. An album's "first seen" is the
  earliest first-seen time of its tracks, and its file date the earliest file
  date of its tracks. Times are kept to the millisecond. Totals add the exact
  track lengths and round once, to whole seconds. A scan counts as done when
  its Thumbnails ready event has come.

  Background:
    Given the music folder is a copy of the whole messy library

  Rule: The album list in each sort order

    Scenario: Sorted by artist
      When I send Scan
      And the window asks for the albums sorted by Artist
      Then the albums' artists come in the order of the spec's artist_order
      And the albums of one artist come in album title order
      And every compilation comes after every named artist and before "Unknown artist"

    Scenario: An artist sort tag decides where its albums go
      When I send Scan
      And the window asks for the albums sorted by Artist
      Then "Updraft" by "DJ Kestrel" comes after the albums of "Jiří Kůň" and before those of "Kito"
      And "Nest" by "Mr Wren" comes after the albums of "Test Pattern" and before those of "Žabí Hlasy"

    Scenario: Sorted by album title
      When I send Scan
      And the window asks for the albums sorted by Album
      Then every album comes once
      And these albums come in this order:
        | title          | artist          |
        | Glass Harbour  | The Quiet Hours |
        | Greatest Hits  | Copper Kettle   |
        | Greatest Hits  | Night Ferry     |
        | Grey Water     | Saltmarsh       |
        | Long Way Round | Slow Orbit      |
        | Still Water    | Driftwood Choir |

    Scenario: Sorted by year, newest first
      When I send Scan
      And the window asks for the albums sorted by Year
      Then the first albums are:
        | title          | year |
        | Signal         | 2011 |
        | Paper Lanterns | 2003 |
        | Grey Water     | 1997 |
        | Still Water    | 1987 |
      And every album after them has no year, and they come in artist order

    Scenario: Recently added after the first scan follows the file date
      Given the files of "Driftwood Choir/Still Water" are dated 2020-01-01
      And the files of "Orchid Static/Signal" are dated 2021-01-01
      When I send Scan
      And the window asks for the albums sorted by Recently added
      Then "Signal" comes before "Still Water"

    Scenario: Recently added puts a new file first, even with an old file date
      Given the scan has finished
      And a millisecond has passed
      And "Driftwood Choir/Still Water/01 Still Water.flac" is copied to "Late Arrival/01 Late Arrival.flac" with the album "Late Arrival", dated 2001-01-01
      When I send Scan
      And the window asks for the albums sorted by Recently added
      Then the first album is "Late Arrival"

    Scenario: A retagged file keeps the date it was first seen
      Given the scan has finished
      And I note when "Still Water" was first seen
      And a millisecond has passed
      When the album tag of "Driftwood Choir/Still Water/01 Still Water.flac" is changed to "Still Water (Remaster)"
      And I send Scan
      Then "Still Water (Remaster)" was first seen at the time noted

    Scenario: A moved file keeps the date it was first seen
      Given the scan has finished
      And I note when "Still Water" was first seen
      And a millisecond has passed
      When the folder "Driftwood Choir/Still Water" is renamed "Driftwood Choir/Still Water 1987"
      And I send Scan
      Then "Still Water" was first seen at the time noted

  Rule: An album's tracks and totals

    Background:
      Given the scan has finished

    Scenario: A two-disc album in disc and track order, with totals
      When the window asks for the album "Long Way Round" by "Slow Orbit"
      Then its tracks are "Departure", "Apogee", "Perigee", "Splashdown"
      And its totals read "2 discs, 4 tracks, 16 s"

    Scenario: A one-disc album does not mention discs
      When the window asks for the album "Neon Rain" by "Tape Hiss"
      Then its totals read "3 tracks, 13 s"

  Rule: Format details for Track info and Album info

    Scenario Outline: Each format's details
      Given the scan has finished
      When the window asks for the details of "Test Pattern/Formats/<file>"
      Then the format reads "<format>"
      And the sample rate is <rate> Hz
      And the bit depth is "<bits>"
      And the bitrate is "<bitrate>"

      Examples:
        | file          | format | rate  | bits   | bitrate   |
        | 01 Flac.flac  | FLAC   | 44100 | 24-bit | any       |
        | 02 Mp3.mp3    | MP3    | 44100 | none   | 128 kbps  |
        | 03 Aac.m4a    | AAC    | 44100 | none   | any       |
        | 04 Alac.m4a   | ALAC   | 44100 | 24-bit | any       |
        | 05 Vorbis.ogg | Vorbis | 44100 | none   | any       |
        | 06 Opus.opus  | Opus   | 48000 | none   | any       |
        | 07 Wav.wav    | WAV    | 44100 | 16-bit | 1411 kbps |

    Scenario: ReplayGain values are part of the details
      Given "Driftwood Choir/Still Water/01 Still Water.flac" gets the track gain "-6.52 dB" and the track peak "0.98"
      When the window asks for the details of "Driftwood Choir/Still Water/01 Still Water.flac"
      Then the track gain reads "-6.52 dB" and the track peak "0.98"
      And the album gain and peak read "none"

    Scenario: An album of several formats
      Given the scan has finished
      When the window asks for the album details of "Formats" by "Test Pattern"
      Then the format reads "Mixed formats"

    Scenario: An album of one lossy format
      Given the scan has finished
      When the window asks for the album details of "Neon Rain" by "Tape Hiss"
      Then the format reads "MP3 / 44.1 kHz"

    Scenario: An album of one lossless format
      Given the scan has finished
      When the window asks for the album details of "Long Way Round" by "Slow Orbit"
      Then the format reads "FLAC 24-bit / 44.1 kHz"

  Rule: Playing an album or a list from a chosen track

    Background:
      Given the scan has finished

    Scenario: Play an album from its third track
      When I play track 3 of the album "Long Way Round" by "Slow Orbit"
      Then Calando plays "Perigee"
      And next from "Long Way Round" holds "Splashdown"

    Scenario: Play the album from the start
      When I play track 1 of the album "Neon Rain" by "Tape Hiss"
      Then Calando plays "Neon Rain"
      And next from "Neon Rain" holds "Static Bloom", "Loud"

    Scenario: Play a list under a given name
      When I play the second of "Still Water", "Ebb", "Signal" as "Search results"
      Then Calando plays "Ebb"
      And next from "Search results" holds "Signal"

  Rule: Thumbnails come after the scan

    The scan can be held before it makes thumbnails (a test-only hold behind
    test-internals), so the order is seen without a race.

    Scenario: Scan finished does not wait for the thumbnails
      Given the scan will be held before making thumbnails
      When I send Scan
      And the scan is held
      Then a Scan finished event has come and the art folder holds 0 files
      When the hold is released
      Then the scan finishes within 30 s
      And Thumbnails ready names exactly the albums with art
      And the album "Long Way Round" by "Slow Orbit" has a thumbnail file
      And the album "Still Water" by "Driftwood Choir" has no thumbnail file

    Scenario: Only albums whose art changed are named again
      Given the scan has finished
      When "Slow Orbit/Long Way Round/CD1/cover.jpg" is replaced by a copy of "Art/Embedded Wins/cover.jpg" with a modification time 10 s later
      And I send Scan
      Then Thumbnails ready names only "Long Way Round"

    Scenario: A scan that changes no art names no album
      Given the scan has finished
      When I send Scan
      Then Thumbnails ready names no album

  Rule: The Tracks tab's orders

    Step 4.7. The Tracks tab lists every track, sorted by the column whose
    header was clicked; a second click turns the whole list round. A track's
    artist sorts as the albums do (rule 14), by the text shown: its own artist
    sort tag, else the sort tag the Albums tab uses for that artist name, else
    the name with a leading "The" ignored; "Unknown artist" last. Albums come
    in the Albums tab's order by Album, and the tracks of one album in the
    album page's order. Time compares whole seconds, as shown. Ties: Title by
    artist, then album; Artist by album; Time by the Title order.

    Scenario: Sorted by title
      When I send Scan
      And the window asks for the tracks sorted by Title
      Then every track comes once, 71 in all
      And the first track is "04 - no title here"
      And the track "Ölbaum an der Straße" comes just before the first track "One"
      And the track "track01" comes after "Third" and before "Turn"
      And the last tracks are "Весна идёт", "Северный ветер", "رمال", "始発電車"
      And the tracks "One" come by artist: "Copper Kettle", "Kito", "Mira Sol", "Night Ferry"
      And the tracks "Beacon" come in the album page's order of "Signals" by "Kito"

    Scenario: Sorted by artist
      When I send Scan
      And the window asks for the tracks sorted by Artist
      Then every track comes once, 71 in all
      And the tracks' artists come in the order of the spec's artist_order, for the artists it lists
      And the artists "Ana Reyes feat. Mira Sol", "Ana Reyes, Kito" come in this order, before "Copper Kettle"
      And the track "Pepper Song" comes after the tracks of "The Quiet Hours" and before those of "Saltmarsh"
      And the tracks of "Kito" come album by album, in the Albums tab's order by Album, each in its album page's order

    Scenario: Sort tags and a leading "The" decide where a track goes
      When I send Scan
      And the window asks for the tracks sorted by Artist
      Then the track "Updraft" comes after the tracks of "Jiří Kůň" and before those of "Kito"
      And the track "Nest" comes after the tracks of "Test Pattern" and before those of "Žabí Hlasy"
      And the track "Glass Harbour" comes after the tracks of "Paper Moths" and before those of "Saltmarsh"

    Scenario: Sorted by album
      When I send Scan
      And the window asks for the tracks sorted by Album
      Then every track comes once, 71 in all
      And the tracks come album by album, in the Albums tab's order by Album, each in its album page's order
      And the track "Whistle" comes before the track "Crossing"

    Scenario: Sorted by time
      When I send Scan
      And the window asks for the tracks sorted by Time
      Then every track comes once, 71 in all
      And the tracks come from shortest to longest, in whole seconds
      And tracks of the same length in whole seconds keep their order of the Title sort

    Scenario Outline: A second click reverses the order
      When I send Scan
      And the window asks for the tracks sorted by <column>
      And the window asks again, reversed
      Then the second list is the first one backwards

      Examples:
        | column |
        | Title  |
        | Artist |
        | Album  |
        | Time   |
