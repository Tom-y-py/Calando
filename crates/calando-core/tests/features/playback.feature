@audio
Feature: Playback in the core

  The core's player: play, pause, resume, stop, seek, and position updates.
  Going on to the next file without a gap is checked by recordings in
  tools/audio-check.py; volume comes in step 3.4.

  These scenarios play real sound, so they run outside the sandbox through
  "python3 tools/audio-check.py", which sends the sound to a silent test
  output. tools/check.sh skips them. Test sounds come from
  "python3 tools/make-test-sounds.py" (test-data/sounds/). "Sound starts"
  means the audio output has taken the first samples; the audio check also
  records the output and compares it with the source file.

  Rule: Playing, pausing, seeking and stopping

    Background:
      # 90 s of noise, 48 kHz, 16-bit.
      Given the test sound "seek/noise-48000-16.flac"

    Scenario: Play starts sound within half a second
      When I play it
      Then sound starts within 0.5 s
      And after 2 s the position is between 1.8 and 2.2 s

    Scenario: Pause and resume continue from the same position
      Given it has played for 2 s
      When I pause
      And I wait 1 s
      Then the position has not moved
      When I resume
      And I wait 1 s
      Then the position is about 1 s past where it was paused

    Scenario: Seek lands where asked
      Given it has played for 1 s
      When I seek to 1:00
      Then the position is within 0.1 s of 1:00

    Scenario: Stop ends playback
      Given it has played for 1 s
      When I stop
      Then no more position updates arrive

  Rule: The end of a file and files that cannot be played

    Scenario: The end of a file reports "finished"
      # 10 s of noise, 48 kHz, 24-bit.
      Given the test sound "seek/noise-48000-24.flac"
      When I play it
      And I seek to 0:08
      Then "finished" arrives within 3 s

    Scenario: A seek past the end reports "finished"
      # 10 s long
      Given the test sound "seek/noise-48000-24.flac"
      When I play it
      And I seek to 9:00
      Then "finished" arrives within 2 s

    Scenario: An Opus file plays
      Given the test sound "seek/noise-48000-16.opus"
      When I play it
      Then sound starts within 0.5 s

    Scenario: A file that cannot be played gives an error, then "finished"
      Given "Misc/broken.mp3" from the messy library
      When I play it
      Then an error names the file, and "finished" follows without sound

    Scenario: A file cut short plays what it has, then reports "finished"
      # The first half of a 10 s file: the FLAC reader stops with an error.
      Given the first half of the test sound "seek/noise-48000-24.flac"
      When I play it
      Then sound starts within 0.5 s
      And within 5 s an error says the rest of the file is damaged
      And "finished" arrives 4.5 to 5.6 s after the sound started

  Rule: Any sample rate and channel count

    The audio output stays open at the device's own rate, in stereo, and
    Calando converts each file to it, so a change of rate or channel count
    between tracks does not stop the sound. The recordings in
    tools/audio-check.py check the converted sound itself: no gap at a rate
    change, sample for sample at the device's rate, mono on both sides.

    Scenario Outline: The position counts in the file's own time
      # Counted at the output's rate instead, 6 s of 44.1 kHz would show 6.53 s.
      Given the test sound "<file>"
      When I play it
      Then sound starts within 0.5 s
      And after 6 s the position is between 5.7 and 6.3 s

      Examples:
        | file                           |
        | seek/noise-44100-16.flac       |
        | seek/noise-96000-24.flac       |
        | seek/noise-48000-16-mono.flac  |

    Scenario: Seek in a resampled file lands where asked
      Given the test sound "seek/noise-44100-16.flac"
      And it has played for 1 s
      When I seek to 1:00
      Then the position is within 0.1 s of 1:00

    Scenario Outline: A file with another rate or channel count follows without stopping
      # Both 10 s long; the first is 48 kHz stereo.
      Given the test sound "seek/noise-48000-24.flac"
      And "<next>" is next
      When I play it
      And I seek to 0:08
      Then it goes on to the next file within 3 s, without "finished"
      And the position is within 0.2 s of 0:00

      Examples:
        | next                           |
        | seek/noise-96000-24.flac       |
        | seek/noise-48000-16-mono.flac  |
