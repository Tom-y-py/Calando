Feature: Home

  What the Home page shows (docs/design.md section 3), all of it from the plays
  in the library database, so a skipped track changes nothing here.

  Every play is stored with what it came from: an album or a playlist that was
  started, a choice by hand, or neither: the shuffled library that follows an
  album, or the rest of a list that a picked track was in. "I listen on for ..." is the playing track being heard, as in
  history.feature.

  Rule: The quick tiles are the 6 albums and playlists played last

    Background:
      # Low Tide: Undertow, Breakwater. Summer Mix: Heatwave, Lido, Parasol, Sunburn.
      Given the music folder is the messy test library
      And the scan has finished

    Scenario: Albums and playlists that were started, the last first
      Given a playlist "Mix" with "Whistle" and "Crossing"
      When I play the album "Low Tide"
      And I listen on for 60 s
      And I play the playlist "Mix"
      And I listen on for 60 s
      And I play the album "Summer Mix"
      And I listen on for 60 s
      Then the quick tiles are the album "Summer Mix", the playlist "Mix", the album "Low Tide"

    Scenario: One tile each, at the last play
      When I play the album "Low Tide"
      And I listen on for 60 s
      And I play the album "Summer Mix"
      And I listen on for 60 s
      And I play the album "Low Tide" from track 2
      And I listen on for 60 s
      Then the quick tiles are the album "Low Tide", the album "Summer Mix"

    Scenario: An album that was started and skipped has none
      When I play the album "Low Tide"
      And I listen on for 0.1 s
      And I play the album "Summer Mix"
      And I listen on for 60 s
      Then the quick tiles are the album "Summer Mix"

    Scenario: A track played on its own, an artist or a folder makes no tile
      Given I create the folder "Work"
      And I create the playlist "Deep" in "Work"
      And I add "Whistle" to "Deep"
      When I listen to "Undertow" for 60 s
      And I play "Heatwave" as the artist "Mira Sol"
      And I listen on for 60 s
      And I play "Whistle" as all of the folder "Work"
      And I listen on for 60 s
      Then there are no quick tiles
      And Recently played shows "Greatest Hits", "Summer Mix", "Low Tide"

    Scenario: A track added to the queue by hand is not the album's
      When I play the album "Low Tide"
      And I send Add to queue for "Heatwave"
      And I send Next
      And I listen on for 60 s
      Then there are no quick tiles
      And Recently played shows "Summer Mix"
      When I send Next
      And I listen on for 60 s
      Then the quick tiles are the album "Low Tide"

    Scenario: No more than 6
      When I play and hear 7 different albums
      Then the quick tiles are the last 6 of them

    Scenario: A renamed playlist keeps its tile, a deleted one loses it
      Given a playlist "Mix" with "Whistle"
      And a playlist "Rest" with "Crossing"
      When I play the playlist "Mix"
      And I listen on for 60 s
      And I play the playlist "Rest"
      And I listen on for 60 s
      And I rename "Mix" to "Morning"
      And I delete "Rest"
      Then the quick tiles are the playlist "Morning"

    Scenario: One played over and over pushes no other out
      When I play the album "Low Tide"
      And I listen on for 60 s
      And I listen to "Heatwave" for 60 s 60 times
      And I play the album "Summer Mix"
      And I listen on for 60 s
      Then the quick tiles are the album "Summer Mix", the album "Low Tide"
      And Recently played shows "Summer Mix", "Low Tide"

    Scenario: A playlist deleted while it plays
      Given a playlist "Mix" with "Whistle"
      When I play the playlist "Mix"
      And I delete "Mix"
      And I listen on for 60 s
      Then there are no quick tiles
      And 1 tracks have play counts for all time
      And no error event is about plays

    Scenario: A playlist that goes on after a restart
      Given a playlist "Mix" with "Whistle"
      When I play the playlist "Mix"
      And the core is restarted
      And I listen on for 60 s
      Then the quick tiles are the playlist "Mix"

    Scenario: A play that could not be stored makes its tile later
      Given the library database cannot be written
      When I play the album "Low Tide"
      And I listen on for 60 s
      And the library database can be written again
      And I listen to "Heatwave" for 60 s
      Then the quick tiles are the album "Low Tide"

    Scenario: A playlist called like an album is not that album
      Given a playlist "Low Tide" with "Whistle"
      When I play the playlist "Low Tide"
      And I listen on for 60 s
      Then the quick tiles are the playlist "Low Tide"

  Rule: Recently played shows the albums that were chosen, the last first

    Background:
      Given the music folder is the messy test library
      And the scan has finished

    Scenario: Albums that were started, and those of tracks picked by hand, from a playlist and from the queue
      Given a playlist "Mix" with "Drizzle"
      When I play the album "Low Tide"
      And I listen on for 60 s
      And I listen to "Heatwave" for 60 s
      And I play the playlist "Mix"
      And I listen on for 60 s
      And I send Add to queue for "Departure"
      And I send Next
      And I listen on for 60 s
      Then Recently played shows "Long Way Round", "Rain Songs", "Summer Mix", "Low Tide"

    Scenario: The shuffled library after an album does not count, but its plays are counted
      When I play the album "Low Tide" from track 2
      And I listen on for 60 s
      And I send Next
      And I listen on for 60 s
      Then Recently played shows "Low Tide"
      And 2 tracks have play counts for all time

    Scenario: That is still so after a restart
      When I play the album "Low Tide" from track 2
      And I listen on for 60 s
      And I send Next
      And the core is restarted
      And I listen on for 60 s
      Then Recently played shows "Low Tide"
      And 2 tracks have play counts for all time

    Scenario: An album going on after a restart is still the album
      When I play the album "Low Tide"
      And the core is restarted
      And I listen on for 60 s
      Then the quick tiles are the album "Low Tide"
      And Recently played shows "Low Tide"

    Scenario: A track of that shuffled library counts once it is picked in the queue
      When I play the album "Low Tide" from track 2
      And I send Next
      And I listen on for 60 s
      Then Recently played is empty
      When I send Jump to track 1 of "Next from"
      And I listen on for 60 s
      Then 1 album is in Recently played

    Scenario: A track picked from the track list counts, the ones after it do not
      # Splashdown is the last track of its album.
      When I listen to "Splashdown" for 60 s
      And I send Next
      And I listen on for 60 s
      Then Recently played shows "Long Way Round"
      And 2 tracks have play counts for all time

    Scenario: The picked track is still the picked one after a restart
      When I listen to "Splashdown" for 0.1 s
      And the core is restarted
      And I listen on for 60 s
      Then Recently played shows "Long Way Round"

    Scenario: Nothing played yet
      Then Recently played is empty
      And there are no quick tiles

  Rule: Most played albums go by the plays of their tracks together

    Background:
      Given the music folder is the messy test library
      And the scan has finished

    Scenario: Most plays first; with as many, in the order of their most played tracks
      Given I listen to "Undertow" for 60 s
      And I listen to "Heatwave" for 60 s
      And I listen to "Lido" for 60 s
      And I listen to "Departure" for 60 s
      Then the most played albums of all time are "Summer Mix", "Long Way Round", "Low Tide"

    Scenario: Only plays in the time span
      Given it is 2026-06-30 12:00
      And I listen to "Undertow" for 60 s
      And it is 2026-07-01 12:00
      And I listen to "Heatwave" for 60 s
      Then the most played albums of this month are "Summer Mix"
      And the most played albums of this year are "Summer Mix", "Low Tide"

  Rule: Plays from before Calando stored where they came from

    Scenario: They count as chosen, and make no tiles
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I listen to "Loud" for 3 s
      When the core is restarted on its database as schema version 14 left it
      Then the library database records schema version 15
      And Recently played shows "Neon Rain"
      And there are no quick tiles

    Scenario: The shuffled library that was playing then still does not count
      Given the music folder is the messy test library
      And the scan has finished
      When I play the album "Low Tide" from track 2
      And I send Next
      And the core is restarted on its database as schema version 14 left it
      And I listen on for 60 s
      Then Recently played is empty
      And 1 tracks have play counts for all time

  Rule: Tiles and albums stay with their files

    Background:
      Given Calando does not watch the music folders

    Scenario: An album with a new title keeps its tile
      Given the music folder is a copy of "Harbour Lights/Low Tide" from the messy library
      And the scan has finished
      When I play the album "Low Tide"
      And I listen on for 60 s
      And the album tag of "01 Undertow.flac" is changed to "High Tide"
      And the album tag of "02 Breakwater.flac" is changed to "High Tide"
      And I scan
      Then the quick tiles are the album "High Tide"

    Scenario: A file that is gone takes its album along, not its playlist, and brings it back
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Mix" with "Neon Rain"
      When I play the album "Neon Rain"
      And I listen on for 60 s
      And I play the playlist "Mix"
      And I listen on for 60 s
      And "01 Neon Rain.mp3" is moved out of the music folder
      And I scan
      Then the quick tiles are the playlist "Mix"
      And Recently played is empty
      When "01 Neon Rain.mp3" is moved back
      And I scan
      Then the quick tiles are the playlist "Mix", the album "Neon Rain"
      And Recently played shows "Neon Rain"

  Rule: The time spans of Home are kept, one for each list

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: This month to begin with
      Then Home counts albums over this month and tracks over this month

    Scenario: They come back after a restart, apart from the artist pages' one
      When I choose for Home: albums over this year, tracks over all time
      Then Home counts albums over this year and tracks over all time
      When the core is restarted
      Then the artist page choices are: not in order, this month, Newest
      When the core is restarted
      Then Home counts albums over this year and tracks over all time

  Rule: With the database of a newer Calando there is nothing to show

    Scenario: No error, and the file is left alone
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I listen to "Loud" for 3 s
      When the core is restarted on a database a newer Calando has used
      And I scan
      And I listen to "Loud" for 3 s
      Then Recently played is empty
      And there are no quick tiles
      And no error event is about plays
      And quitting leaves the library database file as the newer Calando left it
