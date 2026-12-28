Feature: Library database

  The core keeps the track list in a SQLite database, so a restart shows the
  library at once, before any scan. The file is library.db in Calando's data
  folder: XDG_DATA_HOME/calando, or ~/.local/share/calando when XDG_DATA_HOME
  is not set or not an absolute path. It is not in the cache folder because it
  will also hold play counts, playlists and ignored problems, which must
  survive clearing a cache.

  A scan replaces the stored list as a whole, in one transaction, so a crash
  while saving leaves the previous list; step 2.3 makes rescans read only
  changed files. Failed files and folders, old-encoding problems and ignored
  problems are stored too (step 2.6, problems.feature).

  A missing file is the normal first start: nothing is reported and the first
  scan builds it. A damaged file is never deleted: it is renamed to
  library.db.set-aside-<seconds since 1970>, reported, and the next scan
  rebuilds the library, but not the playlists. A file from a newer Calando is
  left as it is, and nothing is saved. In the expected messages, <seconds> stands for those
  digits. Problems are reported as error events, which the
  window prints to error output and shows in its status line.

  Rule: Where the database lives

    Scenario: XDG_DATA_HOME is not set
      Given XDG_DATA_HOME is not set
      When Calando works out its folders
      Then the library database is "~/.local/share/calando/library.db"

    Scenario: XDG_DATA_HOME is set
      Given XDG_DATA_HOME is "~/data"
      When Calando works out its folders
      Then the library database is "~/data/calando/library.db"

    Scenario: A relative XDG_DATA_HOME is ignored
      Given XDG_DATA_HOME is "data"
      When Calando works out its folders
      Then the library database is "~/.local/share/calando/library.db"

  Rule: A restart shows the library without scanning

    Scenario: The track list survives a restart
      Given the music folder is the messy test library
      And the scan has finished
      When the core is restarted
      Then a Track list changed event lists 71 tracks
      And the list equals the one from before the restart, every field and the order
      And it arrived without a Scan being sent, and no Scan progress or Scan finished event came before it

    Scenario: The first start reports nothing and the first scan builds the database
      Given the data folder "~/.local/share/calando" does not exist
      And the music folder is the messy test library
      Then no event but Volume changed arrives within 1 s
      When I send Scan
      Then the library database exists
      And the library database records schema version 12

    Scenario: A new scan replaces the stored list
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the file of "Static Bloom" is deleted
      And I send Scan
      And the core is restarted
      Then a Track list changed event lists 2 tracks
      And no track in it is called "Static Bloom"

  Rule: The database records its schema version, and a newer Calando upgrades an older one

    Scenario: An older database is upgraded without losing data
      Given the music folder is the messy test library
      And the scan has finished
      When the core is restarted with a test schema version 13 that adds a column
      Then a Track list changed event lists 71 tracks
      And the library database records schema version 13
      And the list equals the one from before the restart, every field and the order

  Rule: A damaged database is set aside, and one from a newer Calando is left alone

    Scenario: The file is not a database
      Given the library database file holds "this is not a database"
      And the music folder is the messy test library
      Then an error event starts with "Could not read the library database"
      And the error ends with "but playlists are only in the old file, renamed to library.db.set-aside-<seconds>"
      And the set-aside file still holds "this is not a database"
      And no Track list changed event arrives within 1 s
      When I send Scan
      And the core is restarted
      Then a Track list changed event lists 71 tracks

    Scenario: A database made by a newer Calando
      Given the library database records schema version 99
      And the music folder is the messy test library
      Then an error event starts with "The library database was made by a newer Calando (schema version 99; this one knows 12)"
      And the whole error ends with "it was left as it is, and this Calando saves nothing"
      When I send Scan
      Then the list has 71 tracks
      When I send Scan again
      And the core is restarted
      Then no Track list changed event arrives within 1 s
      And the library database records schema version 99
      And nothing was set aside

  Rule: A database that cannot be written does not stop the scan

    Scenario: The data folder cannot be written
      Given "~/.local/share/calando" exists and has no write permission
      And the music folder is the messy test library
      When I send Scan
      Then a Track list changed event lists 71 tracks
      And an error event starts with "Could not save the library database"

  Rule: A scan that cannot open a music folder keeps the stored library

    Scenario: The music folder is gone, as when a drive is unplugged
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the music folder is renamed away
      And I send Scan
      Then an error event starts with "Could not open the music folder"
      When the core is restarted
      Then a Track list changed event lists 3 tracks

  @audio
  Rule: The playing track keeps its place when a scan changes the list

    Scenario: A file added before the playing track
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the core is restarted
      Then a Track list changed event lists 3 tracks
      When I send Play for "Static Bloom"
      Then a Playing event follows
      When a copy of the file of "Loud" is added as "00 Copy"
      And I send Scan
      Then after the new track list, a Track changed event names "Static Bloom" at its new number
