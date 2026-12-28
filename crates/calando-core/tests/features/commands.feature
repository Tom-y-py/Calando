Feature: Commands and events

  A front-end drives the core only by sending commands (Scan, Play, Pause,
  Resume, Next, Seek) and reading the events the core sends back. Tracks are
  named by their number in the latest track list; the steps look a title up
  in that list. Database ids replace the numbers in milestone 2.

  The audio rule plays real sound: it runs outside the sandbox through
  "python3 tools/audio-check.py", and tools/check.sh skips it.

  Rule: Scanning

    Scenario: A scan reports progress and a final count
      Given the music folder is the messy test library
      When I send Scan
      Then the first progress event says 0 of 74 files
      And the last progress event says 74 of 74 files, 3 failed
      And a Scan finished event says 71 tracks, 3 failed
      And a Track list changed event lists 71 tracks

  Rule: A command for a track that does not exist gives an error

    Scenario: Play for a track number past the end of the list
      Given the music folder is the messy test library
      And the scan has finished
      When I send Play for track 999
      Then an error event says "There is no track 999"
      And the core still answers: Scan sends Scan finished again

  @audio
  Rule: Playing tracks

    Background:
      # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: Play names the track
      When I send Play for "Static Bloom"
      Then a Track changed event names "Static Bloom"
      And a Playing event follows

    Scenario: Position about once a second, none while paused
      When I send Play for "Neon Rain"
      Then over the next 3 s position events arrive 0.8 to 1.2 s apart
      When I send Pause
      Then a Paused event arrives
      And no position events arrive for 2 s
      When I send Resume
      Then position events arrive again within 1.5 s

    Scenario: Pause while the next track is starting
      # The sound starts some 10s of ms after Next, and the core hears of it a moment later.
      Given I send Repeat All
      When I send Play for "Neon Rain"
      Then a Playing event follows
      And it stays paused when I send Next and then Pause, 0 to 200 ms later

    Scenario: Seek
      When I send Play for "Neon Rain"
      And I send Seek to 0:03
      Then within 1.5 s a position event says between 3 and 4.5 s

    Scenario: Next plays the next track in the list
      When I send Play for "Neon Rain"
      And I send Next
      Then a Track changed event names "Static Bloom"

    Scenario: Next on the last track does nothing
      When I send Play for "Loud"
      And I send Next
      Then no Track changed event arrives within 1 s

    Scenario: At the end of a track the next one starts
      When I send Play for "Static Bloom"
      Then within 6 s a Track changed event names "Loud"

    Scenario: At the end of the last track playback stops
      When I send Play for "Loud"
      Then within 6 s a Stopped event arrives
