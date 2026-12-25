Feature: Album art and thumbnails

  Which art an album gets follows rule 10 of messy-library.toml: the embedded
  art of the album's first track that has any, else cover.*, else folder.*, in
  the first track's folder (names compared ignoring case; .jpg .jpeg .png). An
  album with none of these has no art. The test art is plain coloured squares,
  300 px, so which art won is checked by the colour of its thumbnail. A colour
  matches when the thumbnail's middle pixel is within 24 of the spec's RGB
  value on each channel, because JPEG shifts colours a little.

  After each scan Calando makes a thumbnail of every album's art: a JPEG
  160 px on its longest side, in the art folder, XDG_CACHE_HOME/calando/art,
  or ~/.cache/calando/art when XDG_CACHE_HOME is not set or not an absolute
  path. Its name is the BLAKE3 hash of the art's bytes, as 64 lowercase hex
  digits, then "-160.jpg", so changed art always gives a new name and albums
  with the same art share one file. Thumbnails are made on the scan thread,
  after the library is saved and before Scan finished is sent, never on the
  thread that answers commands; so in these scenarios "the scan has finished"
  also means the thumbnails are made. Then every file in the art folder that
  is named like a thumbnail (64 lowercase hex digits, "-", digits, ".jpg",
  whatever the size) and that no album uses is deleted; files with other names
  are left alone, except Calando's own temporary files over an hour old. When a music folder cannot be opened nothing is
  deleted, as the stored library is then kept too.

  The art each track carries is stored in the library database, so a restart
  shows the same art without a scan. A cover or folder image that changes is
  noticed by its modification time and size, as audio files are, even when no
  audio file in its folder changed.

  "The album X" is the album with that title in the last Track list changed
  event, grouped as in grouping.feature; each title used here is unique.

  Rule: Where the art folder is

    Scenario: XDG_CACHE_HOME is not set
      Given XDG_CACHE_HOME is not set
      When Calando works out its folders
      Then the art folder is "~/.cache/calando/art"

    Scenario: XDG_CACHE_HOME is set
      Given XDG_CACHE_HOME is "~/cache"
      When Calando works out its folders
      Then the art folder is "~/cache/calando/art"

    Scenario: A relative XDG_CACHE_HOME is ignored
      Given XDG_CACHE_HOME is "cache"
      When Calando works out its folders
      Then the art folder is "~/.cache/calando/art"

  Rule: Each album gets the art rule 10 picks

    Scenario Outline: Each case's albums have the art the spec gives
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      Then each album of case "<case>" has the art written in messy-library.toml

      Examples:
        | case                 | what it checks                                                 |
        | clean-album          | embedded art in every track                                    |
        | formats              | no art anywhere: the album has none                            |
        | missing-album-artist | embedded art in FLAC, with no album artist tag                  |
        | compilation-various  | a compilation's art                                            |
        | same-album-title     | two albums with the same title keep their own art              |
        | two-discs            | cover.jpg in CD1, the first track's folder                     |
        | artist-spelling      | an album whose artist is spelled several ways                  |
        | the-prefix           | folder.jpg alone                                               |
        | art-sources          | embedded beats cover.jpg, cover.jpg beats folder.jpg          |
        | art-sources          | Folder.JPG in upper case, and cover.png                        |
        | duplicates           | art of an album that holds a duplicate                         |
        | missing-tags         | albums with no art and missing tags                            |

    Scenario: Every album in the library has the spec's art
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      Then every album the spec lists has the art it gives, and the art folder holds 10 files, one per different picture the spec uses

    Scenario: The art survives a restart without a scan
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When the core is restarted
      Then a Track list changed event lists 4 tracks
      And the album "Embedded Wins" has red art
      And the album "Png Cover" has pink art

    Scenario: A database from schema version 3 gets the art on the next scan
      Given the music folder is a copy of "Art" from the messy library
      And the library database was saved by schema version 3 after a scan, with its stamps
      When I send Scan
      Then the album "Embedded Wins" has red art
      And the album "Cover Wins" has green art

  Rule: Changed art always gives a new thumbnail

    Scenario: A cover image replaced by another picture
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When "Cover Wins/cover.jpg" is replaced by a copy of "Embedded Wins/cover.jpg" with a modification time 10 s later
      And I send Scan
      Then the album "Cover Wins" has blue art
      And its thumbnail has a different name from before
      And the thumbnail it had before is gone from the art folder

    Scenario: A cover image removed makes folder.jpg the art
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When "Cover Wins/cover.jpg" is deleted
      And I send Scan
      Then the album "Cover Wins" has blue art

    Scenario: Embedded art replaced by another picture
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When the embedded art of "Embedded Wins/01 One.mp3" is replaced by the picture "Png Cover/cover.png"
      And I send Scan
      Then the album "Embedded Wins" has pink art

  Rule: Thumbnail files

    Scenario: A thumbnail is named after its art's bytes and its size
      Given the music folder is a copy of "Art/Png Cover" from the messy library
      And the scan has finished
      Then the art folder holds 1 file
      And its name is the BLAKE3 hash of "cover.png" followed by "-160.jpg"
      And it is a JPEG image 160 by 160 px

    Scenario: Albums with the same art share one file
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      Then the albums "Low Tide" and "Cover Wins" use the same thumbnail file
      And the albums "Greatest Hits" by "Copper Kettle" and "Upper Case" use the same thumbnail file

    Scenario: Thumbnails no album uses are deleted after a scan
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      And the art folder holds 4 files
      When "Png Cover" is deleted
      And I send Scan
      Then the art folder holds 3 files
      And no file in the art folder is the thumbnail of "Png Cover/cover.png"

    Scenario: Files in the art folder with other names are left alone
      Given the music folder is a copy of "Art" from the messy library
      And a file "notes.txt" holding "mine" is in the art folder
      And a file "cover.jpg" holding "also mine" is in the art folder
      And a file "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef-320.jpg" holding "old" is in the art folder
      When I send Scan
      Then "notes.txt" in the art folder still holds "mine"
      And "cover.jpg" in the art folder still holds "also mine"
      And "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef-320.jpg" is gone from the art folder

    Scenario: Deleting the art folder by hand is safe
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When the art folder is deleted
      And I send Scan
      Then no error event arrived
      And the art folder holds the same 4 file names as after the first scan

    Scenario: A music folder that cannot be opened keeps every thumbnail
      Given the music folder is a copy of "Art" from the messy library
      And the scan has finished
      When the music folder is renamed away
      And I send Scan
      Then an error event starts with "Could not open the music folder"
      And the art folder holds the same 4 file names as after the first scan

  Rule: Thumbnails never hold up commands

    Scenario: A command is answered while thumbnails are being made
      Given the music folder is a copy of "Art" from the messy library
      And the scan will be held before making thumbnails
      When I send Scan
      And the scan is held
      And I send Play for track 999
      Then an error event says "There is no track 999"
      When the hold is released
      Then the scan finishes within 30 s
      And a Scan finished event says 4 tracks, 0 failed
      And the album "Embedded Wins" has red art
