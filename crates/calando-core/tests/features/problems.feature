Feature: Library problems

  The core knows what is wrong in the library and tells the front-end with a
  Problems changed event, which carries the whole list, sorted by group, then
  by path (docs/design.md section 9). There are five groups:

  - Failed: a file with an audio name that cannot be read, or a folder that
    cannot be opened (a music folder or any folder in it). A folder is listed
    here but not counted in the scan's "failed" numbers, which count files.
  - Tags: a file without a title, artist or album tag, and a folder whose old
    tag text was read in a guessed encoding (scanner spec rules 8 and 12).
  - Art: an album with no embedded art and no cover or folder image; "Unknown
    album" groups are left out (rule 8).
  - Duplicates: the same track artist and title, case and end spaces ignored,
    with lengths within 2 s (rule 11). One problem lists every copy.
  - Missing: a file that a playlist holds and that is gone. One problem per
    file and playlist, also when the playlist holds the file twice; the same
    file in several playlists comes in the order of the sidebar.

  Ignore hides one problem for good. The list still carries it, marked as
  ignored, so the screen can offer "Show ignored". An ignored problem is
  matched on its group, what it is about (the file, the folder, the album's
  title and artist, the set of copies, or the file and its playlist) and its
  reason, so a new reason or a new copy shows again. Stop ignoring undoes it. Both are stored in the
  library database.

  Failed files, failed folders and old-encoding problems are stored with the
  track list, so the problems are known at start, before any scan. The
  scanner spec is tests/messy-library.toml; paths below are relative to the
  music folder, and "." is the music folder itself. In the tables "what" is
  the path of a file or folder, or an album's title. "The next Problems
  changed event" is the first one after the last command was sent, or after
  the restart. A new or changed cover image counts as a change in its folder,
  as an audio file does.

  Rule: The problems are those the scanner spec lists

    Background:
      Given the music folder is the messy test library
      And the scan has finished

    Scenario Outline: Each group comes out as messy-library.toml says
      Then the <group> problems are exactly those in messy-library.toml, none ignored

      Examples:
        | group      | what it checks                                                     |
        | Failed     | broken, empty and locked files, and a folder that cannot be opened |
        | Tags       | missing title, artist or album; old text encodings, one per folder |
        | Art        | albums with no art, "Unknown album" left out                       |
        | Duplicates | two formats, and an album plus a compilation; 30 s longer is not   |

    Scenario: A folder that cannot be opened does not change the file counts
      When I send Scan
      Then a Scan finished event says 71 tracks, 3 failed
      And the Failed problems include the folder "Misc/Locked Folder" with "No permission to open the folder"

    Scenario: The list is sorted by group, then by path
      Then the last Problems changed event lists Failed, then Tags, then Art, then Duplicates, each sorted by path

  Rule: A music folder that cannot be opened is listed under Failed

    Scenario: A music folder without read permission
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the music folder's read permission is removed
      And the scan has finished
      Then the problems are:
        | group  | what | reason                           |
        | Failed | .    | No permission to open the folder |

  Rule: The problems are known at start, and an event comes only when they change

    Scenario: After a restart the problems come before any scan
      Given the music folder is the messy test library
      And the scan has finished
      When the core is restarted
      Then a Problems changed event arrives within 1 s, before any Scan is sent
      And it lists the same problems as before the restart

    Scenario: A rescan after a restart keeps the old-encoding problem
      Given the music folder is a copy of "Old/Jiri Kun" from the messy library
      And the scan has finished
      When the core is restarted
      And I send Scan
      Then the problems are:
        | group | what | reason                                                     |
        | Tags  | .    | Old text encoding, read as Central European (Windows-1250) |
        | Art   | Léto | No embedded art, no cover or folder image                  |

    Scenario: A file that fails while no track changes is known after a restart
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When the file "Misc/broken.mp3" from the messy library is copied in as "broken.mp3"
      And I send Scan
      And the core is restarted
      Then a Problems changed event arrives within 1 s, before any Scan is sent
      And the Failed problems include the file "broken.mp3" with "Not a valid audio file"

    Scenario: A scan that finds the same problems sends no event
      Given the music folder is the messy test library
      And the scan has finished
      When I send Scan
      Then no Problems changed event came after the Scan was sent

  Rule: Ignore hides one problem for good, and it is stored

    Scenario Outline: An ignored problem is marked and stays ignored after a restart
      Given the music folder is the messy test library
      And the scan has finished
      When I send Ignore for the <group> problem of <what>
      Then the next Problems changed event marks the <group> problem of <what> as ignored
      And no other problem is marked as ignored
      When the core is restarted
      Then the next Problems changed event marks the <group> problem of <what> as ignored
      And no other problem is marked as ignored

      Examples:
        | group      | what                                 |
        | Failed     | the file "Misc/broken.mp3"           |
        | Failed     | the folder "Misc/Locked Folder"      |
        | Tags       | the file "Unsorted/Loose Single.mp3" |
        | Tags       | the folder "Old/Jiri Kun"            |
        | Art        | the album "Heatwave" by "Mira Sol"   |
        | Duplicates | "Beacon" by "Kito"                   |

    Scenario: Stop ignoring brings it back, also after a restart
      Given the music folder is a copy of "Unsorted" from the messy library
      And the scan has finished
      When I send Ignore for the Tags problem of the file "Loose Single.mp3"
      And I send Stop ignoring for the Tags problem of the file "Loose Single.mp3"
      Then the next Problems changed event marks no problem as ignored
      When the core is restarted
      Then the next Problems changed event marks no problem as ignored

  Rule: An ignored problem stays ignored while it stays the same, and shows again when it changes

    Background:
      Given Calando watches the music folders
      And the music folder is a copy of "Unsorted" from the messy library
      And the scan has finished
      And I sent Ignore for the Tags problem of the file "Loose Single.mp3"

    Scenario: The file is read again with the same problem
      When the title of "Loose Single.mp3" is set to "Lone Single"
      Then within 2 s a track in the list is called "Lone Single"
      And the Tags problem of the file "Loose Single.mp3" says "No album" and is marked as ignored

    Scenario: A problem with a new reason shows again
      When the artist of "Loose Single.mp3" is removed
      Then within 2 s the Tags problem of the file "Loose Single.mp3" says "No artist or album"
      And it is not marked as ignored

  Rule: Ignoring duplicates is per set of copies

    Scenario: A third copy shows the duplicate again
      Given Calando watches the music folders
      And the music folder is a copy of "Kito/Signals" from the messy library
      And the scan has finished
      And I sent Ignore for the Duplicates problem of "Beacon" by "Kito"
      When the file "Kito/Signals/01 Beacon.mp3" from the messy library is copied in as "01 Beacon (copy).mp3"
      Then within 2 s the Duplicates problem of "Beacon" by "Kito" lists 3 copies
      And it is not marked as ignored

  Rule: Fixing a file makes its problem disappear, without asking for a scan

    Background:
      Given Calando watches the music folders

    Scenario: A file given its missing album
      Given the music folder is a copy of "Unsorted" from the messy library
      And the scan has finished
      When the album of "Loose Single.mp3" is set to "Singles"
      Then within 2 s there is no Tags problem of the file "Loose Single.mp3"
      And the other Tags problems are unchanged

    Scenario: An album given a cover image
      Given the music folder is a copy of "Mira Sol/Out of Order" from the messy library
      And the scan has finished
      When a cover image "cover.jpg" is added to the music folder
      Then within 2 s there is no Art problem of the album "Out of Order" by "Mira Sol"

  Rule: A playlist's track whose file is gone is listed under Missing

    Background:
      Given Calando does not watch the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Neon Rain", "Loud" and "Loud"
      And a playlist "Home" with "Loud"

    Scenario: A deleted file is listed once for each playlist, after the other groups
      When "03 LOUD.MP3" is moved out of the music folder
      And the file "Misc/broken.mp3" from the messy library is copied in as "broken.mp3"
      And I scan
      Then the Missing problems are "Loud" in "Road" and "Loud" in "Home"
      And the Missing problem of "Loud" in "Road" names the file "03 LOUD.MP3" and 2 entries
      And the Missing problems are the last of the list

    Scenario: It goes away when the file is back
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When "03 LOUD.MP3" is moved back
      And I scan
      Then there are no Missing problems

    Scenario: A renamed file is not missing, not even for a moment
      When "03 LOUD.MP3" is renamed to "Elsewhere.mp3"
      And I scan
      Then no Missing problem was ever listed

    Scenario: A music folder that is gone for a while keeps what was ignored
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      And I sent Ignore for the Missing problem of "Loud" in "Road"
      When the music folder is renamed away
      And I scan
      Then the Missing problems are "Neon Rain" in "Road" and "Loud" in "Road" and "Loud" in "Home"
      When the music folder is renamed back
      And I scan
      Then the Missing problems are "Loud" in "Road" and "Loud" in "Home"
      And the latest list marks the Missing problem of "Loud" in "Road" as ignored
      And no other problem is marked as ignored

    Scenario: It follows the playlist without a scan
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When I remove row 2 of "Road"
      Then the Missing problem of "Loud" in "Road" names the file "03 LOUD.MP3" and 1 entry
      When I remove row 2 of "Road"
      Then the Missing problems are "Loud" in "Home"
      When I undo the removal
      Then the Missing problems are "Loud" in "Road" and "Loud" in "Home"
      When I rename "Home" to "House"
      Then the Missing problems are "Loud" in "Road" and "Loud" in "House"
      When I delete "House"
      Then the Missing problems are "Loud" in "Road"

    Scenario: It is known at start, before any scan
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When the core is restarted
      Then a Problems changed event arrives within 1 s, before any Scan is sent
      And it lists the same problems as before the restart

    Scenario: Ignoring it is per playlist, and lasts through a restart and a new playlist name
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When I send Ignore for the Missing problem of "Loud" in "Road"
      Then the next Problems changed event marks the Missing problem of "Loud" in "Road" as ignored
      And no other problem is marked as ignored
      When the core is restarted
      Then the next Problems changed event marks the Missing problem of "Loud" in "Road" as ignored
      And no other problem is marked as ignored
      When I rename "Road" to "Street"
      Then the latest list marks the Missing problem of "Loud" in "Street" as ignored
      And no other problem is marked as ignored

    Scenario: A playlist edit that leaves the missing files alone sends no event
      Given "03 LOUD.MP3" is moved out of the music folder
      And I scan
      When I move row 1 of "Road" to place 2
      Then the edit sent no Problems changed event

  Rule: Missing follows the files and imports by itself

    Scenario: A file renamed while Calando watches is not missing, not even for a moment
      Given Calando watches the music folders
      And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      And a playlist "Road" with "Loud"
      When "03 LOUD.MP3" is renamed to "Elsewhere.mp3"
      Then within 2 s the track list holds the file "Elsewhere.mp3"
      And no Missing problem was ever listed
      And the playlist "Road" holds "Loud"

    Scenario: An imported entry whose file was never in the library
      Given the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
      And the scan has finished
      When I import "Trip.m3u8" with the text:
        """
        #EXTM3U
        #EXTINF:180,Somebody - Gone Song
        /elsewhere/gone.mp3
        MUSIC/01 Neon Rain.mp3
        """
      Then the Missing problems are "Gone Song" in "Trip"
