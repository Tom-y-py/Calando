Feature: The artist page

  Step 5.8, as in docs/design.md sections 4 and 14. The window asks the core
  what an artist's page holds, and in which order Play plays it.

  An artist is one value of a track's artist tag, or an album's artist; case
  and spaces at the ends do not matter, and "feat." or "&" is never split (rule
  7 of messy-library.toml). "Various artists" and "Unknown artist" are not
  artists and have no page.

  The artist's own albums are those whose album artist they are, and those with
  no album artist tag whose tracks name them among several artists. All tracks
  of an own album are the artist's, also a guest's. A compilation, or another
  artist's album, that holds a track by them is under Appears on, and only the
  tracks by them count.

  An own album is under Singles and EPs when the release type tag most of its
  tracks with that tag have says "single" or "ep" (Picard writes it: TXXX
  "MusicBrainz Album Type", RELEASETYPE, the MP4 atom of the same name); any
  other own album, also with no tag, is under Albums. The tag can hold several
  values ("ep", "live"), as several values or as one text with ";" or "/". On a
  tie the album is under Albums.

  Every section is sorted the same way: Newest and Oldest by year, albums
  without a year last in both; A-Z by title. Equal ones come by title.

  Step 5.9: the Artists tab lists every artist with an own album, in the order
  of rule 14, with the number of own albums and of singles and EPs. A track
  leads ("Go to artist") to each artist its tag names, an album to its artist,
  or, when several are joined for lack of an album artist tag, to each of them; each is named as the tag writes it.

  What Play, Shuffle and Enter on a top track do to the queue is Command
  PlayAlbum, checked in queue.feature; that the window sends it is checked by
  tools/ui-check.py.

  Rule: What is on an artist's page

    Background:
      Given a library of these releases:
        | title    | artist              | album        | album artist    | type          | year | n | file                 |
        | Rise     | lena marsh          | Tides        | Lena Marsh      |               | 2001 | 1 | lena/tides/1.flac    |
        | Fall     | Lena Marsh feat. Bo | Tides        | Lena Marsh      |               | 2001 | 2 | lena/tides/2.flac    |
        | Hollow   | Lena Marsh          | Atlas        | Lena Marsh      | album         | 2010 | 1 | lena/atlas/1.flac    |
        | Sketch   | Lena Marsh          | Demos        | Lena Marsh      |               |      | 1 | lena/demos/1.flac    |
        | Attic    | Lena Marsh          | Attic Tapes  | Lena Marsh      |               |      | 1 | lena/attic/1.flac    |
        | Zero     | Lena Marsh          | Zero         | LENA MARSH      |               | 2010 | 1 | lena/zero/1.flac     |
        | Glow     | Lena Marsh          | Glow         | Lena Marsh      | single        | 2009 | 1 | lena/glow/1.flac     |
        | Embers   | Lena Marsh          | Embers EP    | Lena Marsh      | ep; live      | 2012 | 1 | lena/embers/1.flac   |
        | Duet     | Lena Marsh, Bo      | Together     |                 |               | 2015 | 1 | duo/together/1.flac  |
        | Answer   | Bo, Lena Marsh      | Bo Alone     | Bo              |               | 2005 | 1 | bo/alone/1.flac      |
        | Silence  | Bo                  | Bo Alone     | Bo              |               | 2005 | 2 | bo/alone/2.flac      |
        | Rise     | Lena Marsh          | Summer Hits  | Various Artists | compilation   | 2003 | 1 | va/summer/1.flac     |
        | Sunburn  | Cato                | Summer Hits  | Various Artists | compilation   | 2003 | 2 | va/summer/2.flac     |
        | No Name  |                     | Found        |                 |               |      | 1 | found/1.flac         |

    Scenario: The sections, newest first, albums without a year last
      When the window asks for the page of "Lena Marsh"
      Then its Albums are "Together", "Atlas", "Zero", "Tides", "Attic Tapes", "Demos"
      And its Singles and EPs are "Embers EP", "Glow"
      And its Appears on is "Bo Alone", "Summer Hits"

    Scenario: Oldest first
      When the window asks for the page of "Lena Marsh", sorted Oldest
      Then its Albums are "Tides", "Atlas", "Zero", "Together", "Attic Tapes", "Demos"
      And its Singles and EPs are "Glow", "Embers EP"
      And its Appears on is "Summer Hits", "Bo Alone"

    Scenario: A-Z
      When the window asks for the page of "Lena Marsh", sorted A-Z
      Then its Albums are "Atlas", "Attic Tapes", "Demos", "Tides", "Together", "Zero"
      And its Singles and EPs are "Embers EP", "Glow"
      And its Appears on is "Bo Alone", "Summer Hits"

    Scenario: The header counts own albums, and from others only the artist's tracks
      When the window asks for the page of "Lena Marsh"
      Then its header says "6 albums, 2 singles and EPs, 11 tracks"

    Scenario: The name is found in any case and shown as most tracks write it
      When the window asks for the page of " LENA MARSH "
      Then it is the page of "Lena Marsh"

    Scenario: A track with several artists is on each one's page
      When the window asks for the page of "Bo"
      Then its Albums are "Together", "Bo Alone"
      And the tracks on it are "Duet", "Answer", "Silence"
      And its Appears on is empty
      And its header says "2 albums, 3 tracks"

    Scenario: A name with "feat." in it is an artist of its own
      When the window asks for the page of "Lena Marsh feat. Bo"
      Then its Albums are empty
      And its Appears on is "Tides"
      And the tracks on it are "Fall"

    Scenario: An artist found only on a compilation has only Appears on
      When the window asks for the page of "Cato"
      Then its Albums are empty
      And its Singles and EPs are empty
      And its Appears on is "Summer Hits"
      And the tracks on it are "Sunburn"
      And its header says "1 track"

    Scenario: The header with one of each
      Given a library of these releases:
        | title | artist | album | album artist | type   | year | n | file      |
        | One   | Dee    | Uno   | Dee          |        | 2001 | 1 | d/1.flac  |
        | Two   | Dee    | Due   | Dee          | single | 2002 | 1 | d/2.flac  |
      When the window asks for the page of "Dee"
      Then its header says "1 album, 1 single or EP, 2 tracks"

    Scenario Outline: No page
      When the window asks for the page of "<name>"
      Then there is no such page

      Examples:
        | name            |
        | Various Artists |
        | Unknown artist  |
        | Nobody          |
        | Lena Marsh, Bo  |
        |                 |

    Scenario Outline: Which release types are singles and EPs
      Given the release type of every track of "Atlas" is "<type>"
      When the window asks for the page of "Lena Marsh"
      Then "Atlas" is under <section>

      Examples:
        | type                | section          |
        | single              | Singles and EPs  |
        | ep                  | Singles and EPs  |
        | live; ep            | Singles and EPs  |
        | album; compilation  | Albums           |
        | epilogue            | Albums           |
        | other               | Albums           |

    Scenario Outline: When an album's tracks disagree, the most common type wins
      Given a library of these releases:
        | title | artist | album | album artist | type  | year | n | file     |
        | One   | Dee    | Mixed | Dee          | <one> | 2001 | 1 | d/1.flac |
        | Two   | Dee    | Mixed | Dee          | <two> | 2001 | 2 | d/2.flac |
        | Three | Dee    | Mixed | Dee          | <three> | 2001 | 3 | d/3.flac |
      When the window asks for the page of "Dee"
      Then "Mixed" is under <section>

      Examples:
        | one    | two    | three  | section         |
        | album  | single | single | Singles and EPs |
        | single | album  | album  | Albums          |
        | single | album  |        | Albums          |
        | single |        |        | Singles and EPs |

    Scenario: The Artists tab lists the artists with an album or single of their own
      When the window asks for the Artists tab
      Then it lists:
        | artist     | under the name              |
        | Bo         | 2 albums                    |
        | Lena Marsh | 6 albums, 2 singles and EPs |

    Scenario: The Artists tab with one of each
      Given a library of these releases:
        | title | artist | album | album artist | type   | year | n | file     |
        | One   | Dee    | Uno   | Dee          |        | 2001 | 1 | d/1.flac |
        | Two   | Eve    | Due   | Eve          | single | 2002 | 1 | e/1.flac |
      When the window asks for the Artists tab
      Then it lists:
        | artist | under the name |
        | Dee    | 1 album        |
        | Eve    | 1 single or EP |

    Scenario Outline: Where "Go to artist" leads from a track
      When the window asks which artists the track "<title>" leads to
      Then it leads to <artists>

      Examples:
        | title  | artists               |
        | Hollow | "Lena Marsh"          |
        | Duet   | "Lena Marsh", "Bo"    |
        | Answer | "Bo", "Lena Marsh"    |
        | Fall   | "Lena Marsh feat. Bo" |
        | No Name | nobody               |

    Scenario Outline: Where the artist of an album leads
      When the window asks which artists the album "<title>" leads to
      Then it leads to <artists>

      Examples:
        | title       | artists            |
        | Tides       | "Lena Marsh"       |
        | Together    | "Lena Marsh", "Bo" |
        | Bo Alone    | "Bo"               |
        | Summer Hits | nobody             |
        | Found       | nobody             |

    Scenario: A track naming the same artist twice, and "Various Artists"
      Given a library of these releases:
        | title | artist                    | album | album artist | type | year | n | file     |
        | Echo  | dee, Dee, Various Artists | Uno   | Dee          |      | 2001 | 1 | d/1.flac |
      When the window asks which artists the track "Echo" leads to
      Then it leads to "dee"

  Rule: What Play plays

    Play starts with the top tracks as they are shown, then plays the rest
    shuffled. With "Albums in order" on, it goes through the sections as they
    are sorted, each album in its own order, and no track comes twice.

    Background:
      Given a library of these releases:
        | title | artist | album    | album artist    | type   | year | n | file        |
        | A2    | Lena   | Alpha    | Lena            |        | 2001 | 2 | a/2.flac    |
        | A1    | Lena   | Alpha    | Lena            |        | 2001 | 1 | a/1.flac    |
        | B1    | Lena   | Beta     | Lena            |        | 2005 | 1 | b/1.flac    |
        | B2    | Bo     | Beta     | Lena            |        | 2005 | 2 | b/2.flac    |
        | S1    | Lena   | Sigma    | Lena            | single | 2009 | 1 | s/1.flac    |
        | V1    | Bo     | Vault    | Various Artists |        | 2011 | 1 | v/1.flac    |
        | V2    | Lena   | Vault    | Various Artists |        | 2011 | 2 | v/2.flac    |

    Scenario: With no plays, all of it shuffled
      When the window asks 50 times how "Lena" plays, with no top tracks
      Then each time every one of "A1", "A2", "B1", "B2", "S1", "V2" comes once
      And not every time in the same order

    Scenario: With plays, the top tracks first, then the rest shuffled
      When the window asks 50 times how "Lena" plays, with the top tracks "V2", "A2"
      Then each time it starts with "V2", "A2"
      And each time every one of "A1", "A2", "B1", "B2", "S1", "V2" comes once
      And not every time in the same order

    Scenario: Albums in order, newest first
      When the window asks how "Lena" plays in album order
      Then it plays "B1", "B2", "A1", "A2", "S1", "V2"

    Scenario: Albums in order take no notice of the top tracks
      When the window asks how "Lena" plays in album order, with the top tracks "V2", "A2"
      Then it plays "B1", "B2", "A1", "A2", "S1", "V2"

    Scenario: A top track started by hand goes on with the ones after it
      When the window asks how "Lena" plays from "A2", with the top tracks "V2", "A2", "B1"
      Then it starts at "A2", then "B1", and the rest is "A1", "B2", "S1" in any order

    Scenario: With albums in order, a top track started by hand comes first
      When the window asks how "Lena" plays in album order from "A2", with the top tracks "V2", "A2"
      Then it plays "A2", "B1", "B2", "A1", "S1", "V2"

    Scenario: Albums in order follow the sort chosen
      When the window asks how "Lena" plays in album order, sorted Oldest
      Then it plays "A1", "A2", "B1", "B2", "S1", "V2"

    Scenario: An artist found only on a compilation plays those tracks
      When the window asks how "Bo" plays in album order
      Then it plays "V1", "B2"

  Rule: The Artists tab of the messy library

    Scenario: The spec's album artists, without the two that are no artist
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      When the window asks for the Artists tab
      Then its artists are the spec's artist_order without "Various artists" and "Unknown artist"

  Rule: Top tracks come from the play counts

    Background:
      # Neon Rain, Static Bloom and Loud by Tape Hiss, and Overpass by Night Ferry
      Given the music folder is a copy of the whole messy library
      And the scan has finished

    Scenario: The artist's tracks only, most played first
      Given I listen to "Overpass" for 3 s
      And I listen to "Overpass" for 3 s
      And I listen to "Static Bloom" for 3 s
      And I listen to "Static Bloom" for 3 s
      And I listen to "Loud" for 3 s
      When the window asks for the top tracks of "Tape Hiss" for all time
      Then they are "Static Bloom", "Loud"

    Scenario: A guest's track on the artist's own album counts for both
      Given I listen to "Pepper Song" for 3 s
      When the window asks for the top tracks of "Ana Reyes" for all time
      Then they are "Pepper Song"
      When the window asks for the top tracks of "Salt & Pepper Duo" for all time
      Then they are "Pepper Song"

    # "Loud" was played, so the page still shows Top tracks with its time span menu.
    Scenario: The time span decides
      Given it is 2026-05-31 12:00
      And I listen to "Loud" for 3 s
      And it is 2026-06-01 12:00
      And I listen to "Static Bloom" for 3 s
      When the window asks for the top tracks of "Tape Hiss" for this month
      Then they are "Static Bloom"
      When the window asks for the top tracks of "Tape Hiss" for all time
      Then they are "Static Bloom", "Loud"

    Scenario: No plays, no top tracks
      When the window asks for the top tracks of "Tape Hiss" for all time
      Then there are none

  Rule: The photo

    An image called artist (.jpg, .jpeg or .png, in any case) in the folder of
    an album whose album artist they are, or in any folder above it, up to the
    music folder, that holds nothing but such albums. Of several, the one in
    the outermost folder wins, then .jpg before .jpeg before .png.

    Background:
      Given the music folder is a copy of the whole messy library
      And the scan has finished

    Scenario Outline: Where it is found
      Given an image "<image>" is added to the music folder
      When the window asks for the photo of "<artist>"
      Then it is "<image>"

      Examples:
        | artist     | image                                  |
        | Tape Hiss  | Tape Hiss/artist.jpg                   |
        | Tape Hiss  | Tape Hiss/Neon Rain/Artist.PNG         |
        | Slow Orbit | Slow Orbit/Long Way Round/CD1/artist.jpg |
        | Slow Orbit | Slow Orbit/artist.jpg                  |
        | Ana Reyes  | Ana Reyes/artist.jpg                   |

    Scenario Outline: Where it is not looked for
      Given an image "<image>" is added to the music folder
      When the window asks for the photo of "<artist>"
      Then there is none

      Examples:
        | artist      | image                              | why                       |
        | Tape Hiss   | artist.jpg                         | the folder holds everyone |
        | Tape Hiss   | Compilations/Night Drive/artist.jpg | only appears there       |
        | Night Ferry | Tape Hiss/artist.jpg               | another artist's folder   |
        | Tape Hiss   | Tape Hiss/Neon Rain/cover.jpg      | the album's cover         |
        | Kito        | Ana Reyes/Two Voices/artist.jpg    | a guest there             |
        | Mira Sol    | Art/artist.jpg                     | the folder is shared      |
        | Night Ferry | Old/artist.jpg                     | the folder is shared      |

    Scenario: The outermost of several wins
      Given an image "Tape Hiss/Neon Rain/artist.jpg" is added to the music folder
      And an image "Tape Hiss/artist.png" is added to the music folder
      And an image "Tape Hiss/artist.jpeg" is added to the music folder
      When the window asks for the photo of "Tape Hiss"
      Then it is "Tape Hiss/artist.jpeg"

  Rule: The queue knows an artist from an album of the same name

    Scenario Outline: What was started, also after a restart
      Given the music folder is a copy of "Tape Hiss" from the messy library
      And the scan has finished
      When I play the tracks of <kind> called "Same Name"
      Then the queue plays from <kind> called "Same Name"
      When the core is restarted
      Then the queue plays from <kind> called "Same Name"

      Examples:
        | kind      |
        | an artist |
        | an album  |

  Rule: The scan reads the release type

    Scenario Outline: From each format's own tag
      Given the music folder is a copy of "Test Pattern/Formats" from the messy library
      And the release type tag of "<file>" is "ep"
      When I send Scan
      Then "<title>" in the list has the release type "ep"

      Examples:
        | file            | title  |
        | 01 Flac.flac    | Flac   |
        | 02 Mp3.mp3      | Mp3    |
        | 03 Aac.m4a      | Aac    |
        | 05 Vorbis.ogg   | Vorbis |
        | 06 Opus.opus    | Opus   |
        | 07 Wav.wav      | Wav    |

    Scenario Outline: However it is written
      Given the music folder is a copy of "Test Pattern/Formats" from the messy library
      And the release type tag of "01 Flac.flac" is "<tag>"
      When I send Scan
      Then "Flac" in the list has the release type "<type>"

      Examples:
        | tag               | type               |
        | Single            | single             |
        | EP/Live           | ep; live           |
        | album;Compilation | album; compilation |

    Scenario: Several values
      Given the music folder is a copy of "Test Pattern/Formats" from the messy library
      And the release type tags of "02 Mp3.mp3" are "ep" and "live"
      And the release type tags of "01 Flac.flac" are "ep" and "live"
      When I send Scan
      Then "Mp3" in the list has the release type "ep; live"
      And "Flac" in the list has the release type "ep; live"

    Scenario: It is stored
      Given the music folder is a copy of "Test Pattern/Formats" from the messy library
      And the release type tag of "01 Flac.flac" is "ep"
      And the scan has finished
      When the core is restarted
      Then "Flac" in the list has the release type "ep"

    Scenario: A library from before this version is read again once
      Given the music folder is a copy of "Test Pattern/Formats" from the messy library
      And the release type tag of "01 Flac.flac" is "ep"
      And the scan has finished
      When the core is restarted on its database as schema version 13 left it
      Then "Flac" in the list has no release type
      When I send Scan
      Then "Flac" in the list has the release type "ep"
      When the core is restarted
      Then "Flac" in the list has the release type "ep"
      When the title in "01 Flac.flac" is changed to "Flat" in place, keeping its modification time
      And I send Scan
      Then a track in it is called "Flac"

    Scenario: A file moved before that scan keeps its plays and its place in playlists
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Mix" with "Loud"
      And I listen to "Loud" for 3 s
      When the core is restarted on its database as schema version 13 left it
      And the file of "Loud" is moved into a new folder "Moved"
      And I send Scan
      Then the playlist "Mix" holds "Loud"
      And the play counts for all time are "Loud" 1

  Rule: The page's choices are kept

    "Albums in order", the time span and the sort are one choice for all artist
    pages, stored in the library database.

    Background:
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library

    Scenario: A new library
      Then the artist page choices are: not in order, this month, Newest

    Scenario: They survive a restart
      When I choose for the artist pages: in order, all time, A-Z
      Then the artist page choices are: in order, all time, A-Z
      When the core is restarted
      Then the artist page choices are: in order, all time, A-Z
