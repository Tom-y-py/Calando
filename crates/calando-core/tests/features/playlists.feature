Feature: Playlists and folders

  Playlists live in the library database (docs/design.md section 8). An entry
  points at the track's database id, not its path, so it follows a file that
  is renamed or moved, and keeps its last known title and path when the file
  is gone. The playlists arrive as one event with the whole tree after every
  change. In these scenarios "Road" holding "A", "B" is the playlist's name and
  its track titles in order; a missing file's title is followed by "(missing)".

  Rule: Playlists can be made, renamed and deleted

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished

    Scenario: A new playlist with tracks, as from "New playlist..." in a track's menu
      When I create the playlist "Road" with "Loud" and "Neon Rain"
      Then the playlist "Road" holds "Loud", "Neon Rain"
      And the core named "Road" as the new playlist

    Scenario: A new playlist can be empty
      When I create the playlist "Road"
      Then the playlist "Road" is empty

    Scenario: Rename keeps the tracks
      Given a playlist "Road" with "Loud"
      When I rename "Road" to "  Long road  "
      Then the playlist "Long road" holds "Loud"
      And there is no playlist "Road"

    Scenario: An empty name is refused and the old name stays
      Given a playlist "Road" with "Loud"
      When I rename "Road" to "   "
      Then the change is refused: "A playlist or folder needs a name"
      And the playlist "Road" holds "Loud"

    Scenario: A new playlist or folder without a name is refused
      When I create the playlist " "
      Then the change is refused: "A playlist or folder needs a name"
      When I create the folder " "
      Then the change is refused: "A playlist or folder needs a name"
      And there are no playlists or folders

    Scenario: Delete removes only that playlist
      Given a playlist "Road" with "Loud"
      And a playlist "Rain" with "Loud"
      When I delete "Road"
      Then the sidebar shows:
        | Rain |
      And the playlist "Rain" holds "Loud"

    Scenario: An edit of a playlist that is gone gives an error
      Given a playlist "Road" with "Loud"
      And I delete "Road"
      When I add "Neon Rain" to the deleted playlist "Road"
      Then the change is refused: "That playlist or folder no longer exists"
      And there are no playlists or folders

  Rule: Tracks can be added, removed and moved

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Neon Rain", "Static Bloom" and "Loud"

    Scenario: Added tracks go to the end, and the same track can be in it twice
      When I add "Loud" and "Neon Rain" to "Road"
      Then the playlist "Road" holds "Neon Rain", "Static Bloom", "Loud", "Loud", "Neon Rain"

    Scenario: Remove takes only the chosen one of two copies
      Given I add "Neon Rain" to "Road"
      When I remove row 1 of "Road"
      Then the playlist "Road" holds "Static Bloom", "Loud", "Neon Rain"

    Scenario Outline: Move a track
      When I move row <from> of "Road" to place <to>
      Then the playlist "Road" holds <order>

      Examples:
        | from | to | order                               |
        | 1    | 3  | "Static Bloom", "Loud", "Neon Rain" |
        | 3    | 1  | "Loud", "Neon Rain", "Static Bloom" |
        | 1    | 9  | "Static Bloom", "Loud", "Neon Rain" |

    Scenario: Undo puts the removed tracks back in their places, with their dates
      When I remove rows 1 and 3 of "Road"
      Then the playlist "Road" holds "Static Bloom"
      When I undo the removal
      Then the playlist "Road" holds "Neon Rain", "Static Bloom", "Loud"
      And every track of "Road" has the date it was first added

    Scenario: Only the last removal can be undone, once
      When I remove row 1 of "Road"
      And I remove row 1 of "Road"
      And I undo the removal
      Then the playlist "Road" holds "Static Bloom", "Loud"
      When I undo the removal
      Then the playlist "Road" holds "Static Bloom", "Loud"

    Scenario: An undo that cannot be stored can be tried again
      When I remove row 1 of "Road"
      And the library database cannot be written
      And I undo the removal
      Then the change is refused: "Could not save the playlists in the library database"
      When the library database can be written again
      And I undo the removal
      Then the playlist "Road" holds "Neon Rain", "Static Bloom", "Loud"

    Scenario: A chosen track stays the one chosen when the list changes before it is added
      Given "Loud" is chosen for "Road"
      When a copy of the file of "Loud" is added as "00 First"
      And I scan
      And the chosen track is added
      Then the last track of "Road" is the file "03 LOUD.MP3"

    Scenario: Undo after the playlist was deleted brings nothing back
      When I remove row 1 of "Road"
      And I delete "Road"
      And I undo the removal
      Then the change is refused: "That playlist or folder no longer exists"
      And there are no playlists or folders

  Rule: Entries follow their files

    Background:
      Given Calando does not watch the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Neon Rain", "Loud" and "Neon Rain"

    Scenario: A renamed file stays in the playlist
      When "03 LOUD.MP3" is renamed to "Elsewhere.mp3"
      And I scan
      Then the playlist "Road" holds "Neon Rain", "Loud", "Neon Rain"
      And track 2 of "Road" is the file "Elsewhere.mp3"
      And "Loud" was never shown as missing

    Scenario: A deleted file keeps its row with its last title and path, and works again when it is back
      When "03 LOUD.MP3" is moved out of the music folder
      And I scan
      Then the playlist "Road" holds "Neon Rain", "Loud (missing)", "Neon Rain"
      And track 2 of "Road" is the file "03 LOUD.MP3"
      When the core is restarted
      Then the playlist "Road" holds "Neon Rain", "Loud (missing)", "Neon Rain"
      When "03 LOUD.MP3" is moved back
      And I scan
      Then the playlist "Road" holds "Neon Rain", "Loud", "Neon Rain"

    Scenario: A missing track can be moved and removed
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When I move row 2 of "Road" to place 1
      Then the playlist "Road" holds "Loud (missing)", "Neon Rain", "Neon Rain"
      When I remove row 1 of "Road"
      Then the playlist "Road" holds "Neon Rain", "Neon Rain"

    Scenario: An unmounted disk can leave an empty folder, which empties nothing either
      When every file is taken out of the music folder
      And I scan
      And the core is restarted
      Then the playlist "Road" holds "Neon Rain (missing)", "Loud (missing)", "Neon Rain (missing)"
      When every file is put back
      And I scan
      Then the playlist "Road" holds "Neon Rain", "Loud", "Neon Rain"

    Scenario: A music folder that cannot be opened empties nothing
      When the music folder is renamed away
      And I scan
      Then the playlist "Road" holds "Neon Rain (missing)", "Loud (missing)", "Neon Rain (missing)"
      When the music folder is renamed back
      And I scan
      Then the playlist "Road" holds "Neon Rain", "Loud", "Neon Rain"

  Rule: While one music folder is gone, no scan is stored, and playlists still follow the others

    Background:
      Given Calando does not watch the music folders
      And the music folders are copies of "Tape Hiss/Neon Rain" and "Test Pattern/Formats" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      And the second music folder's read permission is removed

    Scenario: Adding a renamed track brings back the entry it had with the folder
      When "03 LOUD.MP3" is renamed to "Elsewhere.mp3"
      And I scan
      And I add "Loud" to "Road"
      Then the playlist "Road" holds "Loud (missing)", "Loud"
      When the second music folder's read permission is given back
      And I scan
      Then the playlist "Road" holds "Loud", "Loud"

    Scenario: A renamed track is followed when the folder that is gone holds a copy of it
      Given the second music folder's read permission is given back
      And a copy of "03 LOUD.MP3" with its modification time is in the second music folder
      And I scan
      And the second music folder's read permission is removed
      When "03 LOUD.MP3" is renamed to "Elsewhere.mp3"
      And I scan
      And the file "Elsewhere.mp3" is added to "Road"
      And I remove row 2 of "Road"
      And the second music folder's read permission is given back
      And I scan
      And I undo the removal
      Then the playlist "Road" holds "Loud", "Loud"
      And track 1 of "Road" is the file "Elsewhere.mp3"
      And track 2 of "Road" is the file "Elsewhere.mp3"

    Scenario: A copy added while the folder of the original is gone does not replace the original
      Given the second music folder's read permission is given back
      And a copy of "03 LOUD.MP3" with its modification time is in the second music folder
      And "03 LOUD.MP3" is deleted
      And I scan
      And the playlist "Disk" is made of the copy in the second music folder
      And the second music folder's read permission is removed
      When the copy is copied back as "Local.mp3"
      And I scan
      And the file "Local.mp3" is added to "Road"
      And the second music folder's read permission is given back
      And I scan
      Then track 1 of "Disk" is the copy in the second music folder

    Scenario: Adding a new file keeps it in the playlist once a scan is stored
      When a copy of the file of "Loud" is added as "04 Again"
      And I scan
      And the file "04 Again.MP3" is added to "Road"
      And the second music folder's read permission is given back
      And I scan
      And the core is restarted
      Then the last track of "Road" is the file "04 Again.MP3"
      And the library database has a first seen date for every track

  Rule: Folders hold playlists and other folders

    Background:
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I create the folder "Work"
      And I create the folder "Deep" in "Work"
      And I create the playlist "Focus" in "Work"
      And I create the playlist "Road"
      And I create the playlist "Rain"

    Scenario: The tree is kept in the order things were made
      Then the sidebar shows:
        | Work    |
        | - Deep  |
        | - Focus |
        | Road    |
        | Rain    |

    Scenario: Move a playlist into a folder and out again
      When I move "Rain" into "Deep"
      Then the sidebar shows:
        | Work     |
        | - Deep   |
        | -- Rain  |
        | - Focus  |
        | Road     |
      When I move "Rain" to the top level at place 1
      Then the sidebar shows:
        | Rain    |
        | Work    |
        | - Deep  |
        | - Focus |
        | Road    |

    Scenario: Reorder within a level
      When I move "Work" to the top level at place 3
      Then the sidebar shows:
        | Road    |
        | Rain    |
        | Work    |
        | - Deep  |
        | - Focus |

    Scenario Outline: A folder never goes into itself, and a playlist holds nothing
      When I move "<what>" into "<where>"
      Then the change is refused: "<message>"
      And the sidebar is as it was

      Examples:
        | what | where | message                               |
        | Work | Work  | A folder cannot be moved into itself  |
        | Work | Deep  | A folder cannot be moved into itself  |
        | Road | Rain  | Only a folder can hold playlists      |

    Scenario: Deleting a folder moves what it holds up one level, into its place
      Given I add "Loud" to "Focus"
      When I delete "Work"
      Then the sidebar shows:
        | Deep  |
        | Focus |
        | Road  |
        | Rain  |
      And the playlist "Focus" holds "Loud"

    Scenario: Deleting a folder inside another moves what it holds up one level, not to the top
      Given I move "Rain" into "Deep"
      When I delete "Deep"
      Then the sidebar shows:
        | Work    |
        | - Rain  |
        | - Focus |
        | Road    |

  Rule: Playlists survive a restart, an upgrade and a failed save

    Scenario: The tree, the order and the dates come back
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And I create the folder "Work"
      And I create the playlist "Focus" in "Work"
      And I create the playlist "Rain"
      And a playlist "Road" with "Loud", "Neon Rain" and "Static Bloom"
      When I move row 3 of "Road" to place 1
      And I remove row 2 of "Road"
      And I undo the removal
      And I rename "Focus" to "Focused"
      And I move "Rain" to the top level at place 1
      And the core is restarted
      Then the playlists are the same as before the restart

    Scenario: An edit waits while something else writes to the database
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      When another program writes to the database for 1 s
      And I add "Neon Rain" to "Road"
      Then the playlist "Road" holds "Loud", "Neon Rain"

    Scenario: Playlists come back when the database was locked at the start
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      When the core is restarted while another program locks the database
      Then the locked database is reported
      When the database is unlocked
      And I scan
      Then the playlist "Road" holds "Loud"

    Scenario: A database from before playlists gets them
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And the library database was saved by schema version 2 after a scan
      When I create the playlist "Road" with "Loud"
      And the core is restarted
      Then the playlist "Road" holds "Loud"

    Scenario: A database from the version just before playlists loses nothing
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the core is restarted on its database as schema version 10 left it
      Then a Track list changed event lists 3 tracks
      And the library database records schema version 13
      And the list equals the one from before the restart, every field and the order
      When I create the playlist "Road" with "Loud"
      Then the playlist "Road" holds "Loud"

    Scenario: An older Calando leaves the playlists of a newer one alone
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      When the core is restarted on a database a newer Calando has used
      And I scan
      And I scan
      Then only one error event arrived
      And the scanned list has 3 tracks
      When I create the playlist "Rain"
      Then the change is refused: "Could not save the playlists in the library database"
      And quitting leaves the library database file as the newer Calando left it
      When the core is restarted on its own version of the database
      Then the playlist "Road" holds "Loud"

    Scenario: A change that cannot be stored is not shown
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      And the library database cannot be written
      When I rename "Road" to "Rain"
      Then the change is refused: "Could not save the playlists in the library database"
      When the library database can be written again
      And the core is restarted
      Then the playlist "Road" holds "Loud"
