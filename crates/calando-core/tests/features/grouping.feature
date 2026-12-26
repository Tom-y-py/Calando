Feature: Albums and artists from messy tags

  The scanner groups tracks into albums and lists the album artists as
  crates/calando-core/tests/messy-library.toml says (its rules 4-9 and 14).
  The steps read the expected albums straight from that file, so the spec and
  the tests cannot drift apart. Which art an album gets is step 2.5, and the
  Tags, Art and Duplicates problems are step 2.6; both are left out here.

  An album is compared on its title, album artist, whether it is a
  compilation, and its tracks in order, each with disc, number, title and the
  track artist as shown (several artists joined with ", "). A track without a
  disc number counts as disc 1 when it has a track number. A spec album
  without "compilation" means not a compilation; "art" is not compared. An
  album is also compared on its year (rule 15): a spec album without "year"
  must come out without one.

  The per-case step is strict: a case id not in the file, or a case with no
  album entries, fails it, and each album the case lists must equal exactly one
  album that came out, compared on every field above.

  Background:
    Given the messy test library is the only music folder
    When Calando scans the music folders
    And Calando groups the tracks into albums

  Scenario Outline: Each case's albums come out as the spec says
    Then the albums of case "<case>" come out as written in messy-library.toml

    Examples:
      | case                 | what it checks                                                        |
      | clean-album          | the baseline                                                          |
      | formats              | one album across MP3, FLAC, M4A, OGG, Opus and WAV                    |
      | missing-album-artist | the track artist stands in for a missing album artist                 |
      | compilation-various  | album artist "Various Artists": a compilation; tracks keep their own artist |
      | compilation-flag     | the compilation flag alone makes a compilation                        |
      | compilation-guessed  | one folder, one album title, 3 or more artists: guessed compilation   |
      | same-album-title     | two albums called "Greatest Hits" by different artists stay apart     |
      | two-discs            | CD1 and CD2 folders join one album, ordered by disc then number       |
      | multiple-artists     | several artists joined with ", "; "feat." and "&" never split         |
      | artist-spelling      | spellings that differ only in case or end spaces join; the most common is shown |
      | the-prefix           | an album artist starting with "The"                                   |
      | non-latin            | Japanese, Cyrillic and Arabic names as tagged                         |
      | old-encodings        | album titles, and track artists standing in as album artist, read with their folder's encoding |
      | missing-tags         | "Unknown album" grouped by album artist, "Unknown artist", file name order |
      | art-sources          | its albums only, so the whole library adds up; art is step 2.5        |
      | duplicates           | its albums only, so the whole library adds up; duplicates are step 2.6 |
      | track-order          | "3/10" means 3; a track with no number comes last                     |
      | years-genres-sort    | the year from each tag format; the year most tracks have              |

  Scenario: Tracks with several artists are listed under each of them
    Then each track_artists entry's title names exactly one track of its case, listed under exactly those artists

  Scenario: The whole library has exactly the spec's albums
    Then there are 37 albums holding 71 tracks, as the spec's library section says
    And every album the spec lists comes out exactly once, and no other album comes out

  Scenario: Album artists in sort order
    Then the album artists in sort order are the spec's artist_order
