Feature: .m3u import and export

  docs/design.md section 8. A playlist file is a plain text list of file paths
  that other players read. An imported file is not trusted: it only names files,
  and a file that is not in the library is never opened because a list names it.
  Files are written and read in the folder "Lists", which is outside the music
  folder, unless a step says "in the music folder". In a file's text MUSIC
  stands for the music folder's full path.

  Background:
    Given Calando does not watch the music folders
    And the music folder is a copy of "Tape Hiss/Neon Rain" from the messy library
    And the scan has finished

  Rule: A playlist is exported as UTF-8 text with names, lengths and paths

    Scenario: Inside a music folder the paths are relative
      Given a playlist "Road" with "Loud" and "Neon Rain"
      When I export "Road" as "Road.m3u8" in the music folder
      Then the file "Road.m3u8" in the music folder holds:
        """
        #EXTM3U
        #EXTINF:4,Tape Hiss - Loud
        03 LOUD.MP3
        #EXTINF:5,Tape Hiss - Neon Rain
        01 Neon Rain.mp3
        """
      And the core reports "Road" exported with 2 tracks

    Scenario: From a folder inside the music folder the paths lead up
      Given a playlist "Road" with "Loud"
      When I export "Road" as "My lists/Road.m3u" in the music folder
      Then the file "My lists/Road.m3u" in the music folder holds:
        """
        #EXTM3U
        #EXTINF:4,Tape Hiss - Loud
        ../03 LOUD.MP3
        """

    Scenario: Elsewhere the paths are full
      Given a playlist "Road" with "Loud"
      When I export "Road" as "Road.m3u8"
      Then the file "Road.m3u8" holds:
        """
        #EXTM3U
        #EXTINF:4,Tape Hiss - Loud
        MUSIC/03 LOUD.MP3
        """

    Scenario: A missing file is written with its last known path
      Given a playlist "Road" with "Loud" and "Neon Rain"
      When "03 LOUD.MP3" is deleted
      And I scan
      And I export "Road" as "Road.m3u8"
      Then the file "Road.m3u8" holds:
        """
        #EXTM3U
        #EXTINF:4,Tape Hiss - Loud
        MUSIC/03 LOUD.MP3
        #EXTINF:5,Tape Hiss - Neon Rain
        MUSIC/01 Neon Rain.mp3
        """
      And the core reports "Road" exported with 2 tracks

    Scenario: A file that cannot be written gives an error
      Given a playlist "Road" with "Loud"
      When I export "Road" as "No such folder/Road.m3u8"
      Then the change is refused: "Could not export Road"

  Rule: Export then import gives the same tracks in the same order

    Scenario Outline: The same playlist again, with a track twice
      Given a playlist "Road" with "Loud", "Neon Rain", "Static Bloom" and "Loud"
      When I export "Road" as "Road.m3u8" <where>
      And every track gets a copy in the folder "Copies"
      And I import "Road.m3u8" <where>
      Then the playlist "Road (2)" holds "Loud", "Neon Rain", "Static Bloom", "Loud"
      And "Road (2)" has the same files as "Road"
      And the import found 4 of 4 tracks, with 0 web addresses

      Examples:
        | where               |
        | in the music folder |
        | in Lists            |

    # A dot in the middle of a line stands for a space, which a table would drop at its ends.
    Scenario Outline: File names that a list could get wrong
      When "03 LOUD.MP3" gets the name <file>
      And I scan
      And I create the playlist "Road" with "Loud"
      And I export "Road" as "Road.m3u8" in the music folder
      And another track gets the same file name
      And I import "Road.m3u8" in the music folder
      Then the playlist "Road (2)" holds "Loud"

      Examples:
        | file                 |
        | 始発電車.mp3         |
        | #1 Loud.mp3          |
        | 100%25 Loud.mp3      |
        | Loud\\Louder.mp3     |
        | ·Loud·.mp3           |

    Scenario: A file name that is not valid text, or holds a line break
      When "03 LOUD.MP3" gets a name with a line break
      And "01 Neon Rain.mp3" gets a name that is not UTF-8
      And I scan
      And I create the playlist "Road" with "Loud" and "Neon Rain"
      And I export "Road" as "Road.m3u8" in the music folder
      And I import "Road.m3u8" in the music folder
      Then the playlist "Road (2)" holds "Loud", "Neon Rain"

    Scenario: The music folder is copied with its playlist to another place
      Given a playlist "Road" with "Loud" and "Neon Rain"
      When I export "Road" as "Road.m3u8" in the music folder
      And the core is restarted on a copy of the music folder with a new database
      And I import "Road.m3u8" in the music folder
      Then the playlist "Road" holds "Loud", "Neon Rain"

    Scenario: A missing track is still missing, with its title and length
      Given a playlist "Road" with "Loud"
      When "03 LOUD.MP3" is deleted
      And I scan
      And I export "Road" as "Road.m3u8"
      And the core is restarted on the same music folder with a new database
      And I import "Road.m3u8"
      Then the playlist "Road" holds "Loud (missing)"
      And track 1 of "Road" is by "Tape Hiss" and 4 seconds long

  Rule: Entries are matched by path, then by a file name only one track has

    # The copies have the same file names, so only a path can find a track.
    Scenario: Full paths, file addresses and paths with steps up
      Given every track gets a copy in the folder "Copies"
      When I import "Mix.m3u" with the text:
        """
        MUSIC/01 Neon Rain.mp3
        file://MUSIC/03%20LOUD.MP3
        file://localhostMUSIC/02%20Static%20Bloom.mp3
        ../Lists/.././Music/03 LOUD.MP3
        """
      Then the playlist "Mix" holds "Neon Rain", "Loud", "Static Bloom", "Loud"
      And track 1 of "Mix" is the file "01 Neon Rain.mp3"
      And track 2 of "Mix" is the file "03 LOUD.MP3"
      And track 3 of "Mix" is the file "02 Static Bloom.mp3"
      And track 4 of "Mix" is the file "03 LOUD.MP3"
      And the import found 4 of 4 tracks, with 0 web addresses

    Scenario: A list from Windows finds its tracks by file name
      When I import "Mix.m3u" with the text:
        """
        C:\Music\Tape Hiss\03 LOUD.MP3
        ..\Tape Hiss\01 Neon Rain.mp3
        """
      Then the playlist "Mix" holds "Loud", "Neon Rain"

    Scenario: A Windows path that fits from the list's folder is a path
      Given every track gets a copy in the folder "Copies"
      When I import "Mix.m3u" with the text:
        """
        ..\Music\Copies\03 LOUD.MP3
        """
      Then the playlist "Mix" holds "Loud"
      And track 1 of "Mix" is the file "Copies/03 LOUD.MP3"

    Scenario: A missing track is not swapped for another one with its file name
      Given a playlist "Road" with "Loud"
      When "03 LOUD.MP3" is deleted
      And "02 Static Bloom.mp3" is renamed to "Copies/03 LOUD.MP3"
      And I scan
      And I export "Road" as "Road.m3u8"
      And I import "Road.m3u8"
      Then the playlist "Road (2)" holds "Loud (missing)"
      And the import found 0 of 1 tracks, with 0 web addresses

    Scenario: A file name that two tracks have matches neither, but a path does
      Given a copy of "03 LOUD.MP3" is in the folder "Copies"
      And I scan
      When I import "Mix.m3u" with the text:
        """
        #EXTINF:4,Tape Hiss - Loud
        /elsewhere/03 LOUD.MP3
        MUSIC/Copies/03 LOUD.MP3
        """
      Then the playlist "Mix" holds "Loud (missing)", "Loud"
      And track 2 of "Mix" is the file "Copies/03 LOUD.MP3"
      And the import found 1 of 2 tracks, with 0 web addresses

  Rule: What does not match stays as a missing row

    Scenario: Unmatched entries keep their place and name
      When I import "Mix.m3u" with the text:
        """
        #EXTM3U
        #EXTINF:215,Nobody - Not here
        /elsewhere/not here.mp3
        MUSIC/03 LOUD.MP3
        /elsewhere/no info line.mp3
        """
      Then the playlist "Mix" holds "Not here (missing)", "Loud", "no info line (missing)"
      And track 1 of "Mix" is by "Nobody" and 215 seconds long
      And the import found 1 of 3 tracks, with 0 web addresses
      And the library holds 3 tracks

    Scenario: It works again when the file turns up
      When I import "Mix.m3u" with the text:
        """
        MUSIC/04 Later.mp3
        """
      Then the playlist "Mix" holds "04 Later (missing)"
      When "03 LOUD.MP3" is renamed to "04 Later.mp3"
      And I scan
      Then the playlist "Mix" holds "Loud"

    Scenario: A file that turns up was first seen then, not when a list named it
      When I import "Mix.m3u" with the text:
        """
        MUSIC/04 Later.mp3
        """
      And half a second later a copy of "03 LOUD.MP3" is added as "04 Later.mp3"
      And I scan
      Then the playlist "Mix" holds "Loud"
      And "04 Later.mp3" was first seen after that half second
      And the library database has a first seen date for every track

    Scenario: A missing file keeps the path the list gives it
      When I import "Mix.m3u" with the text:
        """
        /elsewhere/Back\slash.mp3
        C:\Music\No such.mp3
        """
      And I export "Mix" as "Out.m3u8"
      Then the file "Out.m3u8" holds:
        """
        #EXTM3U
        #EXTINF:0,Back\slash
        file:///elsewhere/Back%5Cslash.mp3
        #EXTINF:0,No such
        C:/Music/No such.mp3
        """

    Scenario: Missing rows come back after a restart
      When I import "Mix.m3u" with the text:
        """
        /elsewhere/not here.mp3
        """
      And the core is restarted
      Then the playlist "Mix" holds "not here (missing)"

    # Only entries with a library track can be played.
    Scenario: A file outside the library stays out of it
      Given a real track "Private.mp3" is in the folder "Lists"
      When I import "Mix.m3u" with the text:
        """
        Private.mp3
        """
      And I scan
      Then the playlist "Mix" holds "Private (missing)"
      And the library holds 3 tracks

  Rule: Web addresses are skipped and counted

    Scenario: Streams among files
      When I import "Mix.m3u" with the text:
        """
        #EXTINF:-1,Some radio
        http://radio.example/stream
        MUSIC/03 LOUD.MP3
        HTTPS://radio.example/03 LOUD.MP3
        """
      Then the playlist "Mix" holds "Loud"
      And the import found 1 of 1 tracks, with 2 web addresses

    Scenario: A web address may be longer than any path
      When a web address is imported with 5000 letters and "03 LOUD.MP3"
      Then the playlist "Long" holds "Loud"
      And the import found 1 of 1 tracks, with 1 web addresses

  Rule: Text is read as UTF-8, then as Windows-1252

    Scenario Outline: The same names in several encodings
      When "03 LOUD.MP3" is renamed to "Café Ñandú.mp3"
      And I scan
      And I import "Mix.m3u" written as <encoding>, with the text:
        """
        #EXTM3U
        #EXTINF:4,Señor – Ünknown
        /elsewhere/señor.mp3
        /elsewhere/Café Ñandú.mp3
        """
      Then the playlist "Mix" holds "Señor – Ünknown (missing)", "Loud"

      Examples:
        | encoding                    |
        | UTF-8                       |
        | UTF-8 with a mark           |
        | Windows-1252                |
        | UTF-8 with Windows line ends |

  Rule: The playlist is named after the file

    Scenario: A clash gets the next free number, in folders too
      Given I create the folder "Trips"
      And I create the playlist "Mix" in "Trips"
      When I import "Mix.m3u" with the text:
        """
        MUSIC/03 LOUD.MP3
        """
      And I import "Mix.m3u"
      Then the sidebar shows:
        | Trips   |
        | - Mix   |
        | Mix (2) |
        | Mix (3) |

    Scenario: Into a folder
      Given I create the folder "Trips"
      When I import "Mix.m3u" into "Trips" with the text:
        """
        MUSIC/03 LOUD.MP3
        """
      Then the sidebar shows:
        | Trips |
        | - Mix |

  Rule: A bad file gives an error and no playlist

    Scenario Outline: Files that are no playlist
      When I import <what>
      Then the change is refused: "Could not import Bad.m3u: <why>"
      And there are no playlists or folders

      Examples:
        | what                               | why                           |
        | a file that does not exist         | No such file                  |
        | a folder                           | it is not a file              |
        | a named pipe                       | it is not a file              |
        | a photo with the name of a list    | it is not a playlist          |
        | a line longer than any path        | it is not a playlist          |
        | a list of more than 10 MB          | it is larger than 10 MB       |
        | a list of 100,001 tracks           | it has more than 100,000 tracks |

    Scenario: The other files are still imported
      When three files are imported, the second one bad
      Then the sidebar shows:
        | One |
        | Two |
      And one report names "One" and "Two" as imported, and "Could not import Bad.m3u: No such file" as failed

    Scenario: While the first scan runs, an import has to wait
      When the core is started on a new database and its scan is held after 1 file
      And I import "Mix.m3u" with the text:
        """
        MUSIC/03 LOUD.MP3
        """
      Then the change is refused: "Could not import Mix.m3u: wait until the library is scanned"

    Scenario: Strange info lines are no problem
      When I import "Mix.m3u" with the text:
        """
        #EXTINF:
        #EXTINF:99999999999999999999,
        /elsewhere/one.mp3
        #EXTINF:-5 key="a,b",Two
        /elsewhere/two.mp3
        #EXTINF:nonsense
        /elsewhere/three.mp3
        file://%zz%
        """
      Then the playlist "Mix" holds "one (missing)", "Two (missing)", "three (missing)", "%zz% (missing)"
