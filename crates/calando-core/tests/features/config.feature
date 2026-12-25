Feature: Reading the config

  Calando reads its settings from config.toml in its config folder. A missing
  or broken file never stops it from starting: each problem becomes a warning,
  and the default is used for whatever could not be read.

  In these scenarios "~" is the home folder of a test user, a fresh empty
  folder for each scenario. A warning reads "file:line:column: message"; the
  line and column point at the value that is wrong. Calando prints warnings to
  error output; the status strip and settings page show them from milestone 6.

  Step 1.1 reads music_folders, step 3.4 volume_levelling. The other settings
  already designed (theme, [keys], [eq]) are known names, so they never give
  an "unknown setting" warning; their values are checked when they are built.

  Rule: The config folder is $XDG_CONFIG_HOME/calando, else ~/.config/calando

    Scenario: XDG_CONFIG_HOME is not set
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Rock" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Rock"]
        """
      When Calando reads its config
      Then the music folders are "~/Rock"
      And there are no warnings

    Scenario: XDG_CONFIG_HOME is set
      Given XDG_CONFIG_HOME is "~/custom"
      And the folder "~/Jazz" exists
      And the folder "~/Rock" exists
      And "~/custom/calando/config.toml" contains:
        """
        music_folders = ["~/Jazz"]
        """
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Rock"]
        """
      When Calando reads its config
      Then the music folders are "~/Jazz"

    Scenario: XDG_CONFIG_HOME is empty
      Given XDG_CONFIG_HOME is ""
      And the folder "~/Rock" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Rock"]
        """
      When Calando reads its config
      Then the music folders are "~/Rock"

    Scenario: XDG_CONFIG_HOME is a relative path, which the standard says to ignore
      Given XDG_CONFIG_HOME is "relative/config"
      And the folder "~/Rock" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Rock"]
        """
      When Calando reads its config
      Then the music folders are "~/Rock"

  Rule: A missing or empty file means the defaults, with no warning

    Scenario: No config file
      Given XDG_CONFIG_HOME is not set
      And there is no config file
      When Calando reads its config
      Then there are no music folders
      And there are no warnings
      And "~/.config/calando/config.toml" still does not exist

    Scenario: Empty config file
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        """
      When Calando reads its config
      Then there are no music folders
      And there are no warnings

  Rule: Music folders are full paths; "~" means the home folder

    Scenario: Two music folders
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        # My music
        music_folders = ["~/Music", "/tmp"]
        """
      When Calando reads its config
      Then the music folders are "~/Music" and "/tmp"
      And there are no warnings

    Scenario: A music folder that does not exist is skipped, with a warning
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Music", "~/Gone"]
        """
      When Calando reads its config
      Then the music folders are "~/Music"
      And the only warning is:
        """
        ~/.config/calando/config.toml:1:29: music folder "~/Gone" does not exist; skipped
        """

    Scenario: A relative music folder is skipped, with a warning
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["Music"]
        """
      When Calando reads its config
      Then there are no music folders
      And the only warning is:
        """
        ~/.config/calando/config.toml:1:18: music folder "Music" is not a full path (start it with / or ~); skipped
        """

  Rule: A bad value gives a warning, and the default is used

    Scenario: music_folders is not a list
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = "~/Music"
        """
      When Calando reads its config
      Then there are no music folders
      And the only warning is:
        """
        ~/.config/calando/config.toml:1:17: music_folders must be a list, like music_folders = ["~/Music"]; no music folders are used
        """

    Scenario: One item in music_folders is not text; the others still count
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Music", 42]
        """
      When Calando reads its config
      Then the music folders are "~/Music"
      And the only warning is:
        """
        ~/.config/calando/config.toml:1:29: music folder 42 is not text in quotes; skipped
        """

  Rule: An unknown setting name gives a warning; known names never do

    Scenario: A misspelt setting name
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Music"]
        volum_levelling = "album"
        """
      When Calando reads its config
      Then the music folders are "~/Music"
      And the only warning is:
        """
        ~/.config/calando/config.toml:2:1: unknown setting "volum_levelling"; ignored
        """

    Scenario: Settings designed for later milestones are known names
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        theme = "dark"
        volume_levelling = "album"

        [keys]
        mute = []

        [eq]
        on = false
        """
      When Calando reads its config
      Then there are no warnings

  Rule: A file that cannot be read means all defaults, with one warning

    Scenario: A syntax error
      Given XDG_CONFIG_HOME is not set
      And the folder "~/Music" exists
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Music"]
        theme = dark
        """
      When Calando reads its config
      Then there are no music folders
      And there is one warning
      And it starts with "~/.config/calando/config.toml:2:9: "
      And it ends with "All settings use their defaults until this is fixed."

    Scenario: The file cannot be opened
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = ["~/Music"]
        """
      And "~/.config/calando/config.toml" has no read permission
      When Calando reads its config
      Then there are no music folders
      And the only warning is:
        """
        ~/.config/calando/config.toml: cannot be read (permission denied). All settings use their defaults.
        """

  Rule: volume_levelling is "off", "track" or "album"; album when unset or wrong

    Scenario: Album is the default
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        music_folders = []
        """
      When Calando reads its config
      Then volume levelling is album
      And there are no warnings

    Scenario Outline: Each value is read
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        volume_levelling = "<value>"
        """
      When Calando reads its config
      Then volume levelling is <value>
      And there are no warnings

      Examples:
        | value |
        | off   |
        | track |
        | album |

    Scenario Outline: A wrong value gives a warning and album
      Given XDG_CONFIG_HOME is not set
      And "~/.config/calando/config.toml" contains:
        """
        volume_levelling = <value>
        """
      When Calando reads its config
      Then volume levelling is album
      And the only warning is:
        """
        ~/.config/calando/config.toml:1:20: volume_levelling must be "off", "track" or "album"; "album" is used
        """

      Examples:
        | value   |
        | "loud"  |
        | "Album" |
        | 3       |
