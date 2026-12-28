Feature: Play history

  A track counts as played once half of it, or 4 minutes, has been heard,
  whichever comes first (docs/build-plan.md, milestone 5). Time skipped over by
  seeking is not heard time. Plays are stored only in the library database,
  each with its time, and feed the History list, Home and the play counts.

  "I listen to ... for ..." plays a track and tells the core that so much of it
  was heard, so these rules need no sound. The audio rule at the end checks
  that the player measures heard time itself; it runs outside the sandbox
  through "python3 tools/audio-check.py".

  Rule: Half the track or 4 minutes, whichever comes first

    Scenario Outline: When a track counts as played
      Given a track of <length>
      When <heard> of it has been heard
      Then it <counts>

      Examples:
        | length  | heard | counts                |
        | 3:00    | 1:29  | does not count        |
        | 3:00    | 1:30  | counts as played      |
        | 8:00    | 3:59  | does not count        |
        | 8:00    | 4:00  | counts as played      |
        | 2:00:00 | 3:59  | does not count        |
        | 2:00:00 | 4:00  | counts as played      |
        | 0:00    | 0:00  | does not count        |
        | 0:00    | 3:59  | does not count        |
        | 0:00    | 4:00  | counts as played      |

  Rule: The history lists each played track once, at its last play, newest first

    Background:
      # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: A track joins the history once it is over, not while it plays
      When I listen to "Loud" for 3 s
      Then the play counts for all time are "Loud" 1
      And the history is empty
      When I listen to "Neon Rain" for 3 s
      Then the history is "Loud"
      When I listen to "Static Bloom" for 3 s
      Then the history is "Neon Rain", "Loud"

    Scenario: A skipped track is not in the history
      Given I listen to "Loud" for 1 s
      When I listen to "Neon Rain" for 3 s
      And I listen to "Static Bloom" for 1 s
      Then the history is "Neon Rain"
      And the play counts for all time are "Neon Rain" 1

    Scenario: Listening in parts adds up, and one listen counts once
      When I listen to "Loud" for 1 s
      And I listen on for 1.5 s
      And I listen on for 1.5 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1

    Scenario: A track played again is listed once and counted twice
      Given I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      When I listen to "Loud" for 3 s
      And I listen to "Static Bloom" for 1 s
      Then the history is "Loud", "Neon Rain"
      And the play counts for all time are "Loud" 2, "Neon Rain" 1
      When the core is restarted
      Then the history is "Loud", "Neon Rain"

    Scenario: While a track plays again, its earlier play stays where it was
      Given I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      When I listen to "Loud" for 3 s
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Loud" 2, "Neon Rain" 1

    Scenario: Many plays of one track push no other out, and all are counted
      Given I listen to "Loud" for 3 s
      When I listen to "Neon Rain" for 3 s 51 times
      And I listen to "Static Bloom" for 1 s
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Neon Rain" 51, "Loud" 1

  Rule: The history lists the last 50 tracks

    Scenario: The oldest go
      Given the music folder is the messy test library
      And the scan has finished
      When I listen to 53 different tracks
      Then the history is the 50 before the last, newest first

  Rule: Playing a track from the history leaves the queue as it was

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: The queue carries on where it was
      Given I play the album "Neon Rain" from track 1
      And I send Add to queue for "Loud"
      When I play "Static Bloom" from the history
      Then Calando plays "Static Bloom"
      And a Queue changed event has next in queue "Loud"
      And a Queue changed event has next from "Neon Rain" with "Static Bloom" and "Loud"
      When I send Next
      Then Calando plays "Loud"
      When I send Next
      Then Calando plays "Static Bloom"

    Scenario: With an empty queue the track plays on its own
      When I play "Loud" from the history
      Then Calando plays "Loud"
      And a Queue changed event has next up nothing

  Rule: Plays are counted for this month, this year and all time

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: Months and years begin at midnight, local time
      Given it is 2025-12-31 23:59
      And I listen to "Loud" for 3 s
      And it is 2026-01-01 00:00
      And I listen to "Neon Rain" for 3 s
      And it is 2026-06-30 23:59
      And I listen to "Neon Rain" for 3 s
      And it is 2026-07-01 00:00
      And I listen to "Static Bloom" for 3 s
      When it is 2026-07-15 12:00
      Then the play counts for this month are "Static Bloom" 1
      And the play counts for this year are "Neon Rain" 2, "Static Bloom" 1
      And the play counts for all time are "Neon Rain" 2, "Static Bloom" 1, "Loud" 1

    Scenario: With the same count, the track played last comes first
      Given I listen to "Neon Rain" for 3 s
      And I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      And I listen to "Loud" for 3 s
      Then the play counts for all time are "Loud" 2, "Neon Rain" 2

    Scenario: No plays, no counts
      Then the play counts for this month are empty

  Rule: Plays stay with their track

    Background:
      Given Calando does not watch the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      And I listen to "Static Bloom" for 1 s

    Scenario: A renamed file keeps its plays
      When "03 LOUD.MP3" is renamed to "Moved.mp3"
      And I scan
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Neon Rain" 1, "Loud" 1

    Scenario: A file renamed while it plays keeps the play
      Given I listen to "Loud" for 1 s
      When "03 LOUD.MP3" is renamed to "Moved.mp3"
      And I scan
      And I listen on for 2 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud", "Neon Rain"
      And the play counts for all time are "Loud" 2, "Neon Rain" 1

    Scenario: A deleted file leaves the history and is back with its plays when it returns
      When "01 Neon Rain.mp3" is moved out of the music folder
      And I scan
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1
      When "01 Neon Rain.mp3" is moved back
      And I scan
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Neon Rain" 1, "Loud" 1

    Scenario: A music folder that cannot be opened costs no plays
      When the music folder is renamed away
      And I scan
      And the music folder is renamed back
      And I scan
      Then the history is "Neon Rain", "Loud"

  Rule: Plays stay when a music folder is unplugged or removed

    Background:
      Given Calando does not watch the music folders
      And the music folders are copies of "Tape Hiss/Neon Rain" and "Test Pattern/Formats" from the messy library
      And the scan has finished

    Scenario: A file renamed and played while another folder is unplugged
      Given I listen to "Loud" for 3 s
      And the second music folder's read permission is removed
      And "03 LOUD.MP3" is renamed to "Moved.mp3"
      And I scan
      When I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 1 s
      And the second music folder's read permission is given back
      And I scan
      Then the library was saved
      And the history is "Loud"
      And the play counts for all time are "Loud" 2

    Scenario: A play while a folder is unplugged adds nothing to the track of the stored queue
      Given I listen to "Loud" for 1 s
      And the second music folder's read permission is removed
      And I scan
      When I listen to "Neon Rain" for 3 s
      And the second music folder's read permission is given back
      And the core is restarted
      And I listen to "Static Bloom" for 1 s
      Then the history is "Neon Rain"
      And the play counts for all time are "Neon Rain" 1

    Scenario: A listen that goes on while a folder is unplugged counts once
      Given I listen to "Loud" for 1 s
      And the second music folder's read permission is removed
      And I scan
      When I listen on for 2 s
      And the second music folder's read permission is given back
      And the core is restarted
      And I listen on for 3 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1

    Scenario: A removed music folder takes its plays along and brings them back
      Given I listen to "Flac" for 60 s
      And I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 1 s
      When the core is restarted with only the first music folder
      And I scan
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1
      When the core is restarted with both music folders
      And I scan
      Then the history is "Loud", "Flac"

  Rule: Plays survive a restart, an upgrade and a failed save

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: History and counts come back
      Given I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      And I listen to "Static Bloom" for 1 s
      When the core is restarted
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Neon Rain" 1, "Loud" 1

    Scenario: A listen that goes on after a restart counts once
      Given I listen to "Loud" for 3 s
      When the core is restarted
      Then the history is empty
      When I listen on for 3 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1

    Scenario: A listen that goes on after a crash counts once
      Given I listen to "Loud" for 3 s
      When the core is restarted as after a crash
      And I listen on for 3 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"
      And the play counts for all time are "Loud" 1

    Scenario: What was heard before a restart counts too
      Given I listen to "Loud" for 1.5 s
      When the core is restarted
      And I listen on for 1 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"

    Scenario: A play that could not be stored is stored with the next one
      Given the library database cannot be written
      And I listen to "Loud" for 3 s
      And the library database can be written again
      When I listen to "Neon Rain" for 3 s
      And I listen to "Static Bloom" for 1 s
      And the core is restarted
      Then the history is "Neon Rain", "Loud"
      And the play counts for all time are "Neon Rain" 1, "Loud" 1

    Scenario: A play that could not be stored is stored at quit, with its own time
      Given it is 2026-06-30 23:59
      And the library database cannot be written
      And I listen to "Loud" for 3 s
      And it is 2026-07-01 00:00
      And the library database can be written again
      When the core is restarted
      And it is 2026-07-01 00:00
      Then the play counts for this month are empty
      And the play counts for this year are "Loud" 1

    Scenario: With the database of a newer Calando the history is for this run only
      When the core is restarted on a database a newer Calando has used
      And I scan
      And I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 3 s
      And I listen to "Static Bloom" for 1 s
      Then the history is "Neon Rain", "Loud"
      And no error event is about plays
      And quitting leaves the library database file as the newer Calando left it

    Scenario: A database from before the history gets one
      When the core is restarted on its database as schema version 12 left it
      Then the library database records schema version 13
      When I listen to "Loud" for 3 s
      And I listen to "Neon Rain" for 1 s
      Then the history is "Loud"

  @audio
  Rule: Heard time is the sound that was played

    Background:
      # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: A track played to its end is in the history, also without a gap to the next
      When I send Play for "Static Bloom"
      Then within 6 s a Track changed event names "Loud"
      And the history is "Static Bloom"
      And within 6 s a Stopped event arrives
      And the history is "Loud", "Static Bloom"

    Scenario: Seeking to near the end is not hearing it
      When I send Play for "Neon Rain"
      And I send Seek to 0:04
      Then within 3 s a Track changed event names "Static Bloom"
      And the history stays empty for 1 s

    Scenario: Going back and hearing a part twice adds up
      When I send Play for "Neon Rain"
      And I wait 2 s
      And I send Seek to 0:00
      And I wait 2 s
      And I send Next
      Then the history is "Neon Rain"

    Scenario: Paused time is not heard time
      When I send Play for "Neon Rain"
      And I wait 1 s
      And I send Pause
      And I wait 3 s
      And I send Next
      Then the history stays empty for 1 s

    Scenario: Repeat One counts each round
      Given I send Repeat One
      When I send Play for "Loud"
      Then within 10 s "Loud" has started 3 times and playback has not stopped
      And the history is "Loud"
      And the play counts for all time are "Loud" 2

    Scenario: Previous starts a new listen
      # On the first track Previous always starts it again.
      When I send Play for "Neon Rain"
      And I wait 4 s
      And I send Previous
      And I wait 4 s
      And I send Next
      Then the history is "Neon Rain"
      And the play counts for all time are "Neon Rain" 2

    Scenario: Losing the output does not lose what was heard
      When I send Play for "Neon Rain"
      And I wait 2 s
      And the audio output disappears
      Then within 2 s a Paused event arrives
      When an audio output comes back
      Then within 3 s a Playing event arrives
      When I wait 2 s
      And I send Next
      Then the history is "Neon Rain"
