Feature: Watching folders

  While the core runs it watches the music folders and their subfolders, so
  new, changed, removed and renamed files show up without a Scan being sent.
  A change starts a rescan (step 2.3: only changed folders are read) once
  the folders have been quiet for half a second, so a copy in progress is
  read when it ends, not half-way. A scan started this way sends the same
  events as a Scan sent by hand. Reading files, by a scan or by playback, is
  not a change.

  A Scan asked for while a scan runs, by hand or by the watcher, is not an
  error: one more scan runs after the current one.

  Changes made while Calando is closed are found by the scan the window sends
  at start. Scan stays as a manual backup.

  A file that moved, by a rename, a move to another folder, or while Calando
  was closed, keeps its database id (and so, later, its play count and
  playlist entries). On saving, a stored row that is no longer at its path is
  taken over by a new path when they have the same modification time, size
  and length, and neither matches anything else. A move keeps the
  modification time and size.

  Linux limits how many folders one user can watch (fs.inotify.max_user_watches;
  124,838 on the owner's machine; the big test library needs 2,396). If the
  limit is reached, some folders may go unwatched: an error says so, gives the
  sysctl command to raise the limit (the user runs it; Calando never changes
  system settings), and says changes then show up after a rescan. Config
  changes, such as a new music folder, apply after a restart.

  In these scenarios "within N s the list ..." waits up to N s for a Scan
  finished event and checks the last Track list changed event before it.
  The other features run their scenarios with watching off, so their file
  changes start no scans.

  Background:
    Given Calando watches the music folders

  Rule: Changes show up without a Scan

    Scenario: A file copied in appears within 2 s
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When "Test Pattern/Formats/01 Flac.flac" from the messy library is copied into the music folder
      Then within 2 s the list has 4 tracks
      And a track in it is called "Flac"

    Scenario: A retagged file is updated within 2 s
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the title in "02 Static Bloom.mp3" is changed to "Static Gloom" in place, keeping its modification time
      And the modification time of "02 Static Bloom.mp3" is moved 10 s later
      Then within 2 s the list has 3 tracks
      And a track in it is called "Static Gloom"

    Scenario: A deleted file disappears within 2 s
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the file of "Static Bloom" is deleted
      Then within 2 s the list has 2 tracks
      And no track in it is called "Static Bloom"

    Scenario: A whole album folder copied in is read after the copy ends, not half-way
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When "Test Pattern/Formats" from the messy library is copied into the music folder slowly, in 64 KB pieces with 100 ms pauses between pieces and between files
      Then no event came while the copy was running
      And within 2 s the list has 10 tracks

    Scenario: A file added during a scan is picked up by one more scan
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan will be held after 1 files
      When I send Scan
      And the scan is held
      And "Test Pattern/Formats/01 Flac.flac" from the messy library is copied into the music folder
      And 1 s passes
      And the hold is released
      Then within 3 s the list has 4 tracks
      And no error event arrived

    Scenario: A Scan sent during a scan runs after it, without an error
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan will be held after 1 files
      When I send Scan
      And the scan is held
      And I send Scan again
      And the hold is released
      Then 2 Scan finished events arrive within 3 s
      And no error event arrived

    Scenario: Reading files is not a change
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When every file in the music folder is read from start to end
      Then no event arrives within 2 s

  Rule: A moved file keeps its database id

    Scenario: A file renamed in its folder
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When "02 Static Bloom.mp3" is renamed to "02 Static Bloom (remaster).mp3"
      Then within 2 s the list has 3 tracks
      And "Static Bloom" has the same database id it had after the first scan
      And the library database marks nothing as gone

    Scenario: A file moved to another folder inside the music folder
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When "02 Static Bloom.mp3" is renamed to "Singles/02 Static Bloom.mp3"
      Then within 2 s the list has 3 tracks
      And "Static Bloom" has the same database id it had after the first scan
      And the library database marks nothing as gone

    Scenario: An album folder renamed
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      When "Tape Hiss/Neon Rain" is renamed to "Tape Hiss/Neon Rain (2024)"
      Then within 2 s the list has 62 tracks
      And "Static Bloom" has the same database id it had after the first scan
      And "Loud" has the same database id it had after the first scan
      And the library database marks nothing as gone

    Scenario: A file moved while Calando was closed
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the core is stopped for good
      And "02 Static Bloom.mp3" is renamed to "Singles/02 Static Bloom.mp3"
      And the core is started again
      And I send Scan
      Then the list has 3 tracks
      And "Static Bloom" has the same database id it had after the first scan

    Scenario: Two gone files that look the same are not mixed up
      Given Calando does not watch the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And a copy of "02 Static Bloom.mp3" with the same modification time is added as "Copy/02 Static Bloom.mp3"
      And the scan has finished
      When the core is stopped for good
      And "02 Static Bloom.mp3" is renamed to "Singles/02 Static Bloom.mp3"
      And "Copy/02 Static Bloom.mp3" is deleted
      And the core is started again
      And I send Scan
      Then the list has 3 tracks
      And "Singles/02 Static Bloom.mp3" has a database id no file had after the first scan

    Scenario: Two new files that look the same do not share one id
      Given Calando does not watch the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the core is stopped for good
      And a copy of "02 Static Bloom.mp3" with the same modification time is added as "A/02 Static Bloom.mp3"
      And a copy of "02 Static Bloom.mp3" with the same modification time is added as "B/02 Static Bloom.mp3"
      And "02 Static Bloom.mp3" is deleted
      And the core is started again
      And I send Scan
      Then the list has 4 tracks
      And "A/02 Static Bloom.mp3" has a database id no file had after the first scan
      And "B/02 Static Bloom.mp3" has a database id no file had after the first scan

  Rule: Music folders added or removed in the config apply after a restart

    Scenario: A folder added to music_folders is scanned and watched
      Given the music folders are copies of "Tape Hiss/Neon Rain" and "Test Pattern/Formats" from the messy library
      And the core is restarted with only the first music folder
      And the scan has finished
      When the core is restarted with both music folders
      And I send Scan
      Then the list has 10 tracks
      When "Old/Jiri Kun/01 Reka.mp3" from the messy library is copied into the second music folder
      Then within 2 s the list has 11 tracks

    Scenario: A folder removed from music_folders leaves the list and comes back with its ids
      Given the music folders are copies of "Tape Hiss/Neon Rain" and "Test Pattern/Formats" from the messy library
      And the scan has finished
      When the core is restarted with only the first music folder
      And I send Scan
      Then the list has 3 tracks
      And the library database still holds "Flac", marked as gone
      When the core is restarted with both music folders
      And I send Scan
      Then the list has 10 tracks
      And "Flac" has the same database id it had after the first scan

  Rule: The watch limit is reported, and scanning still works

    Scenario: The system limit on watched folders is reached
      Given watching will fail as if the system limit were reached
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      Then an error event starts with "Calando cannot watch all music folders for changes: the system limit on watched folders was reached"
      And the error mentions "sysctl fs.inotify.max_user_watches="
      And the error mentions "changes show up after a rescan"
      When I send Scan
      Then a Scan finished event says 3 tracks, 0 failed
