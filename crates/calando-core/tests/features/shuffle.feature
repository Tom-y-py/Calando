Feature: Shuffle

  Shuffle changes the order of "Next from", so the queue always shows what is
  really coming. The list's own order is remembered, and comes back when
  shuffle is turned off. The order is random, so these scenarios use a list of
  30 tracks named T1 to T30: the chance of it staying in order is nil.

  The first rules check the queue on its own. The last ones drive the core;
  the audio one plays real sound through "python3 tools/audio-check.py".

  Rule: Turning shuffle on shuffles what is still to come

    Background:
      Given a list "Long" with 30 tracks

    Scenario: The current track plays on and the rest is shuffled
      Given I play T10 from it
      When I turn shuffle on
      Then the queue still plays T10
      And next from holds T11 to T30, out of order

    Scenario: Hand-added tracks keep their order and still play first
      Given I play T1 from it
      And I add X, Y to the queue
      When I turn shuffle on
      Then next in queue is X, Y
      When I press Next
      Then the queue plays X

    Scenario: Turning it on twice does not shuffle again
      Given I play T1 from it
      And I turn shuffle on
      When I turn shuffle on again
      Then next from is as it was

  Rule: Playing with shuffle on

    Background:
      Given a list "Long" with 30 tracks
      And I turn shuffle on

    Scenario: A chosen track plays first, then every other track once
      When I play T10 from it
      Then the queue plays T10
      And next from holds every track but T10, out of order
      When every track has played to its end
      Then each of the 30 tracks played once
      And nothing is playing

    Scenario: Playing the whole list starts anywhere in it
      When I play the whole list 20 times
      Then it did not start with the same track every time
      And next from holds every track but the playing one, out of order

    Scenario: With shuffle off, playing the whole list starts at its first track
      Given I turn shuffle off
      When I play the whole list
      Then the queue plays T1

    Scenario: Previous goes back to the track played before
      Given I play T10 from it
      And I press Next
      When I press Previous after 1 s of play
      Then the queue plays T10

    Scenario: The same track twice in a list plays twice
      When I play A from a list "Twice" with the tracks A, B, A, C
      And every track has played to its end
      Then A played 2 times

  Rule: Turning shuffle off brings the list's own order back

    Background:
      Given a list "Long" with 30 tracks

    Scenario: Turned off later on, the list goes on after the track playing then
      Given I turn shuffle on
      And I play T10 from it
      And I jump to T20 in "Next from"
      When I turn shuffle off
      Then the queue still plays T20
      And next from holds T21 to T30, in order

    Scenario: Turned off in a later round, the list's own order still comes back
      Given repeat is All
      And I turn shuffle on
      And I play T10 from it
      When every track has played to its end
      And I turn shuffle off
      Then next from holds the tracks after the playing one in the list, in order

    Scenario: The list goes on after the current track in its own order
      Given I turn shuffle on
      And I play T10 from it
      When I turn shuffle off
      Then the queue still plays T10
      And next from holds T11 to T30, in order

    Scenario: The list goes on from the last list track while a hand-added one plays
      Given I turn shuffle on
      And I play T10 from it
      And I add X to the queue
      And I press Next
      When I turn shuffle off
      Then the queue still plays X
      And next from holds T11 to T30, in order

    Scenario: A track removed while shuffled stays away
      Given I turn shuffle on
      And I play T27 from it
      And I remove T29 from "Next from"
      When I turn shuffle off
      Then next from "Long" is T28, T30

    Scenario: A track moved to "Next in queue" while shuffled does not come back to the list
      Given I turn shuffle on
      And I play T27 from it
      And I move T29 from "Next from" to "Next in queue"
      When I turn shuffle off
      Then next in queue is T29
      And next from "Long" is T28, T30

    Scenario: A track that left the library while shuffled stays away
      Given I turn shuffle on
      And I play T27 from it
      When the library no longer holds T29
      And I turn shuffle off
      Then next from "Long" is T28, T30

    Scenario: Moves made while shuffled are forgotten
      Given I turn shuffle on
      And I play T27 from it
      When I move track 1 of "Next from" to place 5
      And I turn shuffle off
      Then next from "Long" is T28, T29, T30

  Rule: Repeat with shuffle

    Background:
      Given a list "Long" with 30 tracks
      And I turn shuffle on

    Scenario: Repeat All shuffles again for each round
      Given repeat is All
      And I play T1 from it
      When every track has played to its end
      Then a new round of all 30 tracks starts, in another order

    Scenario: A new round never starts with the track that just ended
      Given repeat is All
      When I play A from a list "Short" with the tracks A, B, C
      Then for 100 rounds, no track plays twice in a row and each round holds A, B, C

    Scenario: Shuffle turned on partway, the next round holds the whole list
      Given I turn shuffle off
      And repeat is All
      And I play T10 from it
      And I turn shuffle on
      When T10 and every track in "Next from" have played to their end
      Then a new round of all 30 tracks starts, in another order

    Scenario: A list of one track plays again under repeat All
      Given repeat is All
      When I play A from a list "Single" with the tracks A
      Then for 10 tracks, next up is the track that then plays

    Scenario: A list holding only the same track twice goes on under repeat All
      Given repeat is All
      When I play A from a list "Same" with the tracks A, A
      Then for 10 tracks, next up is the track that then plays

    Scenario: Next up stays right when the queue changes on the last track of a round
      Given repeat is All
      And I play T1 from it
      And I play on to the last track of the round
      When I add X to the queue
      Then next up is X
      When the track ends
      And the library no longer holds T5
      Then for 1 track, next up is the track that then plays
      And next from holds every track but the playing one and T5

    Scenario: The track named as next is the one that plays, across rounds
      Given repeat is All
      And I play T1 from it
      Then for 100 tracks, next up is the track that then plays

    Scenario: On the first track of the list, Previous starts it again even with repeat All
      Given repeat is All
      And I play T1 from it
      When I press Previous after 1 s of play
      Then the queue plays T1 again

  Rule: The core reports and keeps shuffle

    Background:
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: Set shuffle sends a Queue changed event
      When I send Shuffle on
      Then a Queue changed event has shuffle on
      When I send Shuffle off
      Then a Queue changed event has shuffle off

    Scenario: Shuffle stays on after a restart with nothing in the queue
      Given I send Shuffle on
      When the core is restarted
      Then a Queue changed event has shuffle on

    Scenario: Playing a whole album does not always start at its first track
      Given I send Shuffle on
      When I play the whole album "Neon Rain" by "Tape Hiss" 20 times
      Then it did not start with the same track every time

    Scenario: The list's own order survives a restart
      Given I send Shuffle on
      When I play track 1 of the album "Neon Rain" by "Tape Hiss"
      And the core is restarted
      Then a Queue changed event has shuffle on
      When I send Shuffle off
      Then a Queue changed event has next from "Neon Rain" with "Static Bloom" and "Loud"

  Rule: The shuffled order survives a restart

    Scenario: The tracks coming next are the same after a restart, in the same order
      Given the music folder is a copy of the whole messy library
      And the scan has finished
      And I send Shuffle on
      When I send Play for "Static Bloom"
      And I note the tracks coming next
      And the core is restarted
      Then a Queue changed event has the noted tracks next, in the same order
      And it has shuffle on
      When I send Shuffle off
      Then a Queue changed event has the rest of the library next, in its own order

  @audio
  Rule: Playback follows the shuffled order

    Background:
      # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: The track shown as next is the one that plays, across the end of a round
      Given I send Repeat All
      And I send Shuffle on
      When I send Play for "Neon Rain"
      Then for the next 5 tracks, the track that was next up starts within 7 s

    Scenario: Shuffle turned on and off near the end of a track still plays what is shown as next
      When I send Play for "Neon Rain"
      And I send Seek to 0:03
      And I wait 1 s
      And I send Shuffle on
      And I send Shuffle off
      Then within 4 s a Track changed event names "Static Bloom"

    Scenario: Missing files either side of a new round do not stop playback
      Given the file of "Static Bloom" is deleted
      And the file of "Loud" is deleted
      And I send Repeat All
      And I send Shuffle on
      When I send Play for "Neon Rain"
      Then within 40 s "Neon Rain" has started 6 times and playback has not stopped

    Scenario: When no track can be played, playback stops with shuffle on too
      Given the files of "Neon Rain", "Static Bloom" and "Loud" are deleted
      And I send Repeat All
      And I send Shuffle on
      When I send Play for "Neon Rain"
      Then within 5 s an error event says "Stopped: no track in the queue could be played" after the skipped files
      And no error event arrives within 2 s
