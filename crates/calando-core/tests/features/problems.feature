Feature: Library problems

  The core knows what is wrong in the library and tells the front-end with a
  Problems changed event, which carries the whole list, sorted by group, then
  by path. The screen comes in milestone 5 (docs/design.md section 9). There
  are four groups now:

  - Failed: a file with an audio name that cannot be read, or a folder that
    cannot be opened (a music folder or any folder in it). A folder is listed
    here but not counted in the scan's "failed" numbers, which count files.
  - Tags: a file without a title, artist or album tag, and a folder whose old
    tag text was read in a guessed encoding (scanner spec rules 8 and 12).
  - Art: an album with no embedded art and no cover or folder image; "Unknown
    album" groups are left out (rule 8).
  - Duplicates: the same track artist and title, case and end spaces ignored,
    with lengths within 2 s (rule 11). One problem lists every copy.

  The Missing group (playlist entries whose file is gone) comes with playlists
  in milestone 5.

  Ignore hides one problem for good. The list still carries it, marked as
  ignored, so the screen can offer "Show ignored". An ignored problem is
  matched on its group, what it is about (the file, the folder, the album's
  title and artist, or the set of copies) and its reason, so a new reason or
  a new copy shows again. Stop ignoring undoes it. Both are stored in the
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
