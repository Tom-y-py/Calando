@audio
Feature: Errors and audio devices

  Playback never stops silently (docs/design.md, "Playback errors"). A file
  that cannot be played is skipped and an error event names it for the
  status strip; a file that breaks partway plays what it can and then goes
  on. When no audio output is left, playback pauses and goes on where it was
  once an output comes back.

  These scenarios play real sound, so they run outside the sandbox through
  "python3 tools/audio-check.py", which sends the sound to a silent test
  output. With every real output gone, PipeWire plays into a "Dummy Output"
  that nobody hears. No test can remove the machine's real outputs, so "the
  audio output disappears" makes Calando's output check see no real output,
  through the same path a PipeWire device change takes; the owner's hand
  check unplugs real headphones.

  Background:
    # Three tracks: Neon Rain (5 s), Static Bloom (4 s), Loud (4 s)
    Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
    And the scan has finished

  Rule: A file that cannot be played is skipped with a message

    Scenario: A file deleted while queued is skipped
      Given the file of "Static Bloom" is deleted
      When I send Play for "Neon Rain"
      Then within 7 s the next error event says "Skipped 02 Static Bloom.mp3: file is missing"
      And a Track changed event names "Loud"
      And position events arrive again within 2 s

    Scenario: Playing a deleted track goes on with the next one
      Given the file of "Neon Rain" is deleted
      When I send Play for "Neon Rain"
      Then within 2 s the next error event says "Skipped 01 Neon Rain.mp3: file is missing"
      And a Track changed event names "Static Bloom"
      And position events arrive again within 2 s

    Scenario: A file that is not audio any more is skipped
      Given the file of "Neon Rain" is replaced with text
      When I send Play for "Neon Rain"
      Then within 2 s the next error event says "Skipped 01 Neon Rain.mp3: file could not be read"
      And a Track changed event names "Static Bloom"

    Scenario: A file that breaks partway plays what it has, then the next one follows
      # The first half (5 s) of a 10 s FLAC file, under the MP3 file's name.
      Given the file of "Neon Rain" is replaced with the first half of the test sound "seek/noise-48000-24.flac"
      When I send Play for "Neon Rain"
      Then within 5 s the next error event says "Skipped the rest of 01 Neon Rain.mp3: file is damaged"
      And within 4 s a Track changed event names "Static Bloom"

    Scenario: When no track in the queue can be played, playback stops with a message
      Given the files of "Neon Rain", "Static Bloom" and "Loud" are deleted
      And I send Repeat All
      When I send Play for "Neon Rain"
      Then within 3 s these error events arrive in order:
        | Skipped 01 Neon Rain.mp3: file is missing        |
        | Skipped 02 Static Bloom.mp3: file is missing     |
        | Skipped 03 LOUD.MP3: file is missing             |
        | Stopped: no track in the queue could be played   |
      And no Playing event has arrived
      And no error event arrives within 2 s

    Scenario: Repeat One on a file that cannot be played stops instead of trying again
      Given the file of "Neon Rain" is deleted
      And I send Repeat One
      When I send Play for "Neon Rain"
      Then within 3 s these error events arrive in order:
        | Skipped 01 Neon Rain.mp3: file is missing        |
        | Stopped: no track in the queue could be played   |
      And no error event arrives within 2 s

    Scenario: Repeat One plays a file that breaks partway again
      Given the file of "Neon Rain" is replaced with the first half of the test sound "seek/noise-48000-24.flac"
      And I send Repeat One
      When I send Play for "Neon Rain"
      Then within 12 s these error events arrive in order:
        | Skipped the rest of 01 Neon Rain.mp3: file is damaged |
        | Skipped the rest of 01 Neon Rain.mp3: file is damaged |

  Rule: A lost audio output pauses playback until an output comes back

    Scenario: Losing the audio output pauses playback with a message
      When I send Play for "Neon Rain"
      And I wait 2 s
      And the audio output disappears
      Then within 2 s a Paused event arrives
      And the next error event says "No audio output: paused until one comes back"
      And no position events arrive for 2 s

    Scenario: Playback goes on where it was when an output comes back
      When I send Play for "Neon Rain"
      And I wait 2 s
      And the audio output disappears
      Then within 2 s a Paused event arrives
      When I wait 1 s
      And an audio output comes back
      Then within 2 s a Playing event arrives
      # Lost at about 2 s; the first position comes about 1 s after the sound starts again.
      And within 2 s the first position event says between 2.5 and 3.7 s

    Scenario: A track paused by hand stays paused, without a message, and resumes where it was
      When I send Play for "Neon Rain"
      And I wait 1 s
      And I send Pause
      Then a Paused event arrives
      When the audio output disappears
      Then no error event arrives within 1 s
      When an audio output comes back
      Then no Playing event arrives within 2 s
      When I send Resume
      Then within 2 s the first position event says between 1.5 and 2.7 s

    Scenario: Pause while the output is gone keeps the track paused when it comes back
      When I send Play for "Neon Rain"
      And I wait 1 s
      And the audio output disappears
      Then within 2 s a Paused event arrives
      When I send Pause
      And an audio output comes back
      Then no Playing event arrives within 2 s
      When I send Resume
      Then within 2 s the first position event says between 1.5 and 2.7 s

    Scenario: Resume while no output is left still plays
      When I send Play for "Neon Rain"
      And I wait 1 s
      And the audio output disappears
      Then within 2 s a Paused event arrives
      When I send Resume
      Then within 2 s a Playing event arrives
      And position events arrive again within 2 s
      And no error event arrives within 1 s

    Scenario: Switching to another output keeps playing without a message
      # Neon Rain is 5 s long: switching takes about 1 s, so all of this fits in it.
      When I send Play for "Neon Rain"
      And the default output switches to the second test output and back
      Then no error or Paused event arrives within 2 s
      And within 1.5 s a position event says between 2.5 and 4.5 s
