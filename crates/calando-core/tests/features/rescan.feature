Feature: Fast rescans

  A rescan reads the tags only of files that are new or changed since the last
  scan. A file counts as unchanged when its modification time and size are the
  same as stored. Calando's text-encoding guess is made per folder from all its
  files, so when any file in a folder is new, changed or removed, every file in
  that folder is read again; other folders are not.

  A failed file is tried again on every scan, on its own, even though failed
  files are stored (step 2.6): a failed file gives the encoding guess
  nothing, so it does not make its folder be read again.

  A file that is gone leaves the track list, but its row stays in the database,
  marked as gone, with the same database id. Play counts and playlist entries
  (later milestones) hang off that id, so they come back when the file returns
  to the same path.

  While a scan reads tags, the track list fills in: a new list is sent after the
  first folder that was read, then at most once a second, and once at the end.
  Tracks whose files were unchanged stay in the list the whole time. A scan
  that changes nothing sends no new track list (unless a file's details cannot
  be read at all: its folder is then read on every scan). In these scenarios "the list"
  is the last Track list changed event before Scan finished, and "the scan has
  finished" reads every event up to Scan finished.

  Quitting stops a running scan. A stopped scan saves nothing, so the database
  keeps the list from the last finished scan, and the next scan does the work
  again.

  File edits "in place" replace the first match of the old title's bytes (the
  title tag) with a new title of the same length, so the size stays the same.

  Rule: A rescan reads only new and changed files

    Scenario: Nothing changed, so no file is read again
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And I send Scan
      Then a Scan finished event says 3 tracks, 0 failed
      And no Track list changed event came after the Scan was sent
      When the core is restarted
      Then a Track list changed event lists 3 tracks
      And a track in it is called "Static Bloom"

    Scenario: A file with a new modification time is read again
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And the modification time of "02 Static Bloom.mp3" is moved 10 s later
      And I send Scan
      Then the list has 3 tracks
      And a track in it is called "Static Gloom"
      And no track in it is called "Static Bloom"
      And "Static Gloom" has the same database id that "Static Bloom" had

    Scenario: A file with a new size is read again
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And 16 zero bytes are added to the end of "02 Static Bloom.mp3", keeping its modification time
      And I send Scan
      Then the list has 3 tracks
      And a track in it is called "Static Gloom"

    Scenario: A changed file makes its whole folder be read again, and only that folder
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      When the title in "Tape Hiss/Neon Rain/03 LOUD.MP3" is changed to "Lout" in place, keeping its modification time
      And the title in "Test Pattern/Formats/01 Flac.flac" is changed to "Flak" in place, keeping its modification time
      And the title in "Tape Hiss/Neon Rain/02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And the modification time of "Tape Hiss/Neon Rain/02 Static Bloom.mp3" is moved 10 s later
      And I send Scan
      Then the list has 71 tracks
      And a track in it is called "Static Gloom"
      And a track in it is called "Lout"
      And a track in it is called "Flac"
      And no track in it is called "Flak"

    Scenario: A failed file does not make its folder be read again
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And a file "04 Broken.mp3" holding "not audio" is added to it
      And the scan has finished
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And I send Scan
      Then a Scan finished event says 3 tracks, 1 failed
      And no Track list changed event came after the Scan was sent
      When the core is restarted
      Then a Track list changed event lists 3 tracks
      And a track in it is called "Static Bloom"

    Scenario: A save that failed is made by the next scan, even with nothing changed
      Given "~/.local/share/calando" exists and has no write permission
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      When I send Scan
      Then an error event starts with "Could not save the library database"
      When "~/.local/share/calando" gets its write permission back
      And I send Scan
      And the core is restarted
      Then a Track list changed event lists 3 tracks

  Rule: A removed file leaves the list but keeps its place in the database

    Scenario: A file that is deleted and comes back keeps its database id
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When "02 Static Bloom.mp3" is moved out of the music folder
      And I send Scan
      Then the list has 2 tracks
      And no track in it is called "Static Bloom"
      And the library database still holds "Static Bloom", marked as gone
      When "02 Static Bloom.mp3" is moved back
      And I send Scan
      Then the list has 3 tracks
      And "Static Bloom" has the same database id it had before it was moved
      And the library database marks nothing as gone

  Rule: The track list fills in while a scan runs

    Scenario: The first scan sends the first folder's tracks before it finishes
      Given the data folder "~/.local/share/calando" does not exist
      And the music folder is the messy test library
      When I send Scan
      Then a Track list changed event arrives before the Scan finished event, listing fewer than 71 tracks
      And the list has 71 tracks
      And every Track list changed event lists its tracks in the same order as the list

    Scenario: A rescan keeps the unchanged tracks listed while it reads
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      When a copy of "Tape Hiss/Neon Rain" is added to the music folder as "aa New/Neon Rain"
      And a copy of "Tape Hiss/Neon Rain" is added to the music folder as "zz New/Neon Rain"
      And I send Scan
      Then a Track list changed event before Scan finished lists exactly 74 tracks
      And every Track list changed event until Scan finished lists at least 71 tracks
      And the list has 77 tracks

    Scenario: Scan progress counts every file, read or not
      Given the music folder is the messy test library
      And the scan has finished
      When I send Scan
      Then the last Scan progress says the same done, total and failed as the first scan's last

  Rule: Quitting stops a running scan

    Scenario: The core stops during a scan of the big library
      Given the data folder "~/.local/share/calando" does not exist
      And the music folder is the big test library
      And the scan will be held after 100 files
      When I send Scan
      And the scan is held
      And the core is stopped
      And the hold is released
      Then it stopped within 1 s
      And no Scan finished event arrived
      And after 3 s the library database holds no tracks

  Rule: A scan that fails unexpectedly does not stop later scans

    Scenario: A scan stops with an unexpected error, and the next Scan works
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the next scan will fail unexpectedly after 1 files
      When I send Scan
      Then an error event starts with "The scan stopped because of an unexpected error"
      When I send Scan again
      Then within 2 s the list has 3 tracks

  Rule: A database from before fast rescans is upgraded

    Scenario: A database from schema version 2 reads every file once
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the library database was saved by schema version 2 after a scan
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And the core is restarted
      Then a Track list changed event lists 3 tracks
      And a track in it is called "Static Bloom"
      And the library database records schema version 14
      When I send Scan
      Then the list has 3 tracks
      And a track in it is called "Static Gloom"
