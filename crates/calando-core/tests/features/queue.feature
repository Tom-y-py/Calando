Feature: The queue

  The queue has two parts, as in docs/design.md section 6. "Next in queue"
  holds tracks added by hand; they play first and leave the queue when they
  play. "Next from" holds the rest of what was started (a list with a name);
  the list keeps the tracks already played, so repeat All can start it again,
  but a track removed from it is gone for good.

  The first rules check the queue on its own, with made-up track names. The
  last rules drive the core with commands; the audio one plays real sound and
  runs outside the sandbox through "python3 tools/audio-check.py".

  Rule: Playing a track from a list fills "Next from" with the rest of the list

    Scenario: Play the second track of a list
      Given a list "Night Drive" with the tracks A, B, C, D
      When I play B from it
      Then the queue plays B
      And next in queue is empty
      And next from "Night Drive" is C, D

    Scenario: Playing from a new list replaces "Next from" but keeps the hand-added tracks
      Given a list "Night Drive" with the tracks A, B, C
      And I play A from it
      And I add X to the queue
      When I play Q from a list "Rain Songs" with the tracks P, Q, R
      Then the queue plays Q
      And next in queue is X
      And next from "Rain Songs" is R

  Rule: Hand-added tracks play before "Next from" and leave the queue when they play

    Background:
      Given a list "Night Drive" with the tracks A, B, C
      And I play A from it
      And I add X, Y to the queue

    Scenario: Next plays the hand-added tracks first, in order
      Then next in queue is X, Y
      When I press Next
      Then the queue plays X
      And next in queue is Y
      And next from "Night Drive" is B, C
      When I press Next
      And I press Next
      Then the queue plays B
      And next in queue is empty

    Scenario: The end of a track also plays the hand-added tracks first
      When the track ends
      Then the queue plays X

    Scenario: Adding more puts them before the ones already added, in their own order
      When I add Z, W to the queue
      Then next in queue is Z, W, X, Y
      When I press Next
      Then the queue plays Z

  Rule: The queue can be edited

    Background:
      Given a list "Night Drive" with the tracks A, B, C, D, E
      And I play A from it
      And I add X, Y, Z to the queue

    Scenario: Remove a hand-added track
      When I remove track 2 of "Next in queue"
      Then next in queue is X, Z

    Scenario: Remove a track from "Next from"
      When I remove track 1 of "Next from"
      Then next from "Night Drive" is C, D, E

    Scenario: Move a hand-added track
      When I move track 3 of "Next in queue" to place 1
      Then next in queue is Z, X, Y

    Scenario: Move a track in "Next from"
      When I move track 1 of "Next from" to place 4
      Then next from "Night Drive" is C, D, E, B

    Scenario: A track moved from "Next from" to the end of "Next in queue" is hand-added
      When I move track 1 of "Next from" to place 4 of "Next in queue"
      Then next in queue is X, Y, Z, B
      And next from "Night Drive" is C, D, E

    Scenario: A track moved from "Next from" can go anywhere in "Next in queue"
      When I move track 2 of "Next from" to place 1 of "Next in queue"
      Then next in queue is C, X, Y, Z
      And next from "Night Drive" is B, D, E

    Scenario: After a moved track plays, the list goes on without it
      When I move track 2 of "Next from" to place 1 of "Next in queue"
      And I press Next
      Then the queue plays C
      When I press Next
      And I press Next
      And I press Next
      Then the queue plays Z
      When I press Next
      Then the queue plays B
      When I press Next
      Then the queue plays D

    Scenario: A move to past the end of "Next in queue" changes nothing
      When I move track 1 of "Next from" to place 5 of "Next in queue"
      And I move track 9 of "Next from" to place 1 of "Next in queue"
      Then next in queue is X, Y, Z
      And next from "Night Drive" is B, C, D, E

    Scenario: Clear empties only the hand-added part
      When I clear the queue
      Then next in queue is empty
      And next from "Night Drive" is B, C, D, E

    Scenario: Jump to a hand-added track skips the ones before it
      When I jump to track 2 of "Next in queue"
      Then the queue plays Y
      And next in queue is Z
      And next from "Night Drive" is B, C, D, E

    Scenario: Jump to a track in "Next from" skips the ones before it
      When I jump to track 3 of "Next from"
      Then the queue plays D
      And next in queue is X, Y, Z
      And next from "Night Drive" is E

    Scenario: Edits past the end of a part change nothing
      When I remove track 9 of "Next in queue"
      And I move track 9 of "Next from" to place 1
      And I jump to track 9 of "Next in queue"
      Then the queue plays A
      And next in queue is X, Y, Z
      And next from "Night Drive" is B, C, D, E

  Rule: Repeat Off, All and One

    Background:
      Given a list "Night Drive" with the tracks A, B, C

    Scenario: With repeat off, the end of the last track ends the queue
      Given I play C from it
      When the track ends
      Then nothing is playing

    Scenario: With repeat off, Next on the last track does nothing
      Given I play C from it
      When I press Next
      Then the queue still plays C, without starting it again

    Scenario: Repeat All starts the list again after the last track
      Given repeat is All
      And I play C from it
      When the track ends
      Then the queue plays A
      And next from "Night Drive" is B, C

    Scenario: Repeat All plays the hand-added tracks before starting again
      Given repeat is All
      And I play C from it
      And I add X to the queue
      When the track ends
      Then the queue plays X
      When the track ends
      Then the queue plays A

    Scenario: Repeat One plays the track again at its end
      Given repeat is One
      And I play B from it
      When the track ends
      Then the queue plays B again

    Scenario: Repeat One plays the track again even with hand-added tracks waiting
      Given repeat is One
      And I play B from it
      And I add X to the queue
      When the track ends
      Then the queue plays B again
      And next in queue is X

    Scenario: Repeat One still lets Next go on
      Given repeat is One
      And I play B from it
      When I press Next
      Then the queue plays C

    Scenario: Next up is the track Next goes to, hand-added first, even under Repeat One
      Given repeat is One
      And I play B from it
      And I add X to the queue
      Then next up is X
      When I press Next
      Then the queue plays X

    Scenario: Under Repeat All, Next up on the last track is the list's first
      Given repeat is All
      And I play C from it
      Then next up is A

    Scenario: With repeat off, the last track has nothing up next
      Given I play C from it
      Then next up is nothing

  Rule: Previous restarts the track after 3 s and goes back before that

    Background:
      Given a list "Night Drive" with the tracks A, B, C
      And I play B from it

    Scenario: After 3 s Previous restarts the track
      When I press Previous after 5 s of play
      Then the queue plays B again

    Scenario: Before 3 s Previous goes back one track
      When I press Previous after 2 s of play
      Then the queue plays A
      And next from "Night Drive" is B, C

    Scenario: Before 3 s on the first track Previous restarts it
      Given I play A from it
      When I press Previous after 1 s of play
      Then the queue plays A again

    Scenario: Previous from a hand-added track goes back to the list track and puts it back
      Given I add X to the queue
      And I press Next
      When I press Previous after 1 s of play
      Then the queue plays B
      And next in queue is X
      And next from "Night Drive" is C

    Scenario: Previous after the end of the queue plays the last track again
      Given I play C from it
      And the track ends
      When I press Previous after 0 s of play
      Then the queue plays C

    Scenario: Previous after a jump goes to the list track before the one playing
      Given a list "Night Drive" with the tracks A, B, C, D, E
      And I play B from it
      And I jump to track 2 of "Next from"
      When I press Previous after 1 s of play
      Then the queue plays C
      And next from "Night Drive" is D, E

  Rule: Tracks that leave the library leave the queue

    Scenario: A rescan without some tracks drops them from both parts
      Given a list "Night Drive" with the tracks A, B, C, D
      And I play A from it
      And I add X, Y to the queue
      When the library no longer holds C and X
      Then next in queue is Y
      And next from "Night Drive" is B, D
      And the queue plays A

    Scenario: The playing track stays when the library no longer holds it
      Given a list "Night Drive" with the tracks A, B, C
      And I play B from it
      When the library no longer holds B
      Then the queue plays B
      And next from "Night Drive" is C

  Rule: The core sends the whole queue after every change

    Scenario: Add to queue sends a Queue changed event
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When I send Add to queue for "Loud" and "Neon Rain"
      Then a Queue changed event has next in queue "Loud" and "Neon Rain"

    Scenario: Clear sends a Queue changed event
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I send Add to queue for "Loud" and "Neon Rain"
      When I send Clear queue
      Then a Queue changed event has next in queue empty

    Scenario: Moving a "Next from" track into "Next in queue" sends the queue and keeps it
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When I play track 1 of the album "Neon Rain" by "Tape Hiss"
      And I send Move track 2 of "Next from" to place 1 of "Next in queue"
      Then a Queue changed event has next in queue "Loud"
      And a Queue changed event has next from "Neon Rain" with "Static Bloom"
      When the core is restarted
      Then a Queue changed event has next in queue "Loud"

    Scenario: The Queue changed event says which track Next goes to
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When I play track 3 of the album "Neon Rain" by "Tape Hiss"
      Then a Queue changed event has next up nothing
      When I send Repeat All
      Then a Queue changed event has next up "Neon Rain"

    Scenario: Repeat is part of the queue
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When I send Repeat All
      Then a Queue changed event has repeat All

    Scenario: A queued track the track list lacks is not shown, and edits still reach the tracks shown
      Given the music folders are copies of "Tape Hiss/Neon Rain" and "Test Pattern/Formats" from the messy library
      And the scan has finished
      And I send Add to queue for "Neon Rain", "Flac" and "Loud"
      And the second music folder's read permission is removed
      When I send Scan
      And the scan has finished
      Then a Queue changed event shows next in queue "Neon Rain" and "Loud" at places 1 and 3
      When I send Remove for "Loud" of "Next in queue", at the place that event gives
      And the second music folder's read permission is given back
      And I send Scan
      And the scan has finished
      Then a Queue changed event has next in queue "Neon Rain" and "Flac"

  Rule: Play starts a waiting queue when nothing is playing

    Background:
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: A track added with nothing playing starts with Play
      Given I send Add to queue for "Loud"
      When I send Resume
      Then within 2 s a Track changed event names "Loud"

    Scenario: With an empty queue Play does nothing
      When I send Resume
      Then nothing starts within 1 s

  Rule: The queue survives a restart

    Scenario: A scan that cannot open the music folder keeps its tracks in the queue
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I send Add to queue for "Loud"
      And the music folder's read permission is removed
      When I send Scan
      And the scan has finished
      And the music folder's read permission is given back
      And the core is restarted
      Then a Queue changed event has next in queue "Loud"

    Scenario: Hand-added tracks and repeat come back after a restart
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I send Add to queue for "Loud" and "Neon Rain"
      And I send Repeat One
      When the core is restarted
      Then a Queue changed event has next in queue "Loud" and "Neon Rain"
      And it has repeat One

  @audio
  Rule: Playback follows the queue

    Background:
      # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: A hand-added track plays when the current one ends
      When I send Play for "Neon Rain"
      And I send Add to queue for "Loud"
      Then within 7 s a Track changed event names "Loud"

    Scenario: Previous after 3 s restarts the track
      When I send Play for "Static Bloom"
      And I send Add to queue for "Neon Rain"
      And I send Next
      And I wait 4 s
      And I send Previous
      Then within 1.5 s a position event says between 0 and 1.5 s
      And no Track changed event arrives within 1 s

    Scenario: Previous before 3 s goes back a track
      When I send Play for "Static Bloom"
      And I send Next
      And I wait 1 s
      And I send Previous
      Then within 2 s a Track changed event names "Static Bloom"

    Scenario: A seek just after the player went on to the next file stays in the playing track
      # Near the end, Neon Rain is decoded to its end and Static Bloom is already being read.
      When I send Play for "Neon Rain"
      And I send Seek to 0:03
      And I wait 1 s
      And I send Seek to 0:01
      Then within 1.5 s a position event says between 1 and 2.5 s
      And no Track changed event arrives within 2 s

    Scenario: The playing track and its position come back after a restart, paused
      When I send Play for "Neon Rain"
      And I wait 3 s
      And I send Pause
      And the core is restarted
      Then a Track list changed event lists 3 tracks
      And a Track changed event names "Neon Rain"
      And a Paused event follows
      And a Queue changed event has next from "Tracks" with "Static Bloom" and "Loud"
      When I send Resume
      Then within 1.5 s a position event says between 2 and 4.5 s
