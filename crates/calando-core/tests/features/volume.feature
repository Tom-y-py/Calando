Feature: Volume and mute

  The core keeps the volume (0 to 100 percent) and whether sound is muted,
  and stores both in the library database, so they survive a restart
  (docs/config-format.md: app state is not in config.toml). Muting keeps the
  volume, so unmuting brings it back.

  "A Volume changed event says" looks only at events sent after the last
  command. What the listener hears is checked by recordings in
  tools/audio-check.py: sample for sample at 100% with levelling off, the
  volume curve, silence when muted, and ReplayGain levels within 0.1 dB.

  Rule: The core reports the volume at the start and after every change

    Background:
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library

    Scenario: A new library starts at 100%, not muted
      Then a Volume changed event says 100%, not muted

    Scenario: Set volume
      When I send Set volume 40
      Then a Volume changed event says 40%, not muted

    Scenario: Mute keeps the volume, unmute brings it back
      Given I send Set volume 40
      When I send Mute on
      Then a Volume changed event says 40%, muted
      When I send Mute off
      Then a Volume changed event says 40%, not muted

    Scenario: A volume over 100 is taken as 100
      Given I send Set volume 40
      When I send Set volume 150
      Then a Volume changed event says 100%, not muted

  Rule: Volume and mute survive a restart

    Scenario: Both come back after a restart
      Given the music folder is "Tape Hiss/Neon Rain" from the messy library
      And I send Set volume 60
      And I send Set volume 25
      And I send Mute on
      When the core is restarted
      Then a Volume changed event says 25%, muted
