Feature: Search in the core

  Step 4.2, as in docs/design.md sections 5 and 14. The window builds a search
  index from the track list and asks it on every key press. Recent searches are
  in recent-searches.feature.

  A track matches when every word of the search is found in one of its title,
  artists, album artist, album or genres, or, for a file with no title tag, its
  file name (the name only, not its folders). Words come in any order. Case
  and Latin accents do not matter ("bjork" finds "Björk", also when the name is
  stored with the accent as a separate character); in other scripts every mark
  counts, so "и" does not find "й". A word is found anywhere inside a name, not
  only at its start, so names written without spaces (Japanese) match too; short
  words therefore match widely ("so" finds "Songs"). The placeholders "Unknown
  artist", "Unknown album" and "Various artists" are not searched. An album matches when every
  word is found in its title, its artist, or its tracks' genres or decades.

  A decade word matches the year tag, as a whole word only: "80s", "1980s",
  "'80s" and "eighties" mean 1980 to 1989. Two digits from 30s to 90s are the
  1900s, 00s to 20s the 2000s; "thirties" to "nineties" are the 1900s and
  "twenties" the 2020s. A decade word is also searched as text. A bare year
  such as "1985" is searched as text only, never against the year tag.

  Results: tracks, albums, artists and playlists, each in the library's own
  order: tracks by album artist, album, disc and number, albums by Artist sort,
  artists by name in the order of rule 14 (an album artist's sort tag counts, a
  guest's does not), playlists as in the sidebar. Every artist who has a page is
  found, also a guest, who is only on others' albums. Under an artist's name
  stand the numbers of their own albums and singles, or a guest's tracks. An artist and a
  playlist match by their name alone; folders are not searched. The top result
  is the best match: a result whose whole title or whole artist name is the
  search comes first; among equals an artist comes before an album, that before
  a playlist, and that before a track; then the library order. Each result marks the parts of its title and artist (and of
  the file name it was found by) that matched, as byte ranges of the UTF-8
  text shown.

  Background:
    Given a library of these tracks:
      | title                  | artist           | album                        | album artist     | genre      | year | n | file                              |
      | So What                | Miles Davis      | Kind of Blue                 | Miles Davis      | Jazz       | 1959 | 1 | Miles Davis/Kind of Blue/01.flac  |
      | Blue in Green          | Miles Davis      | Kind of Blue                 | Miles Davis      | Jazz       | 1959 | 3 | Miles Davis/Kind of Blue/03.flac  |
      | Freddie Freeloader     | Wynton Kelly     | Sessions                     | Miles Davis      | Jazz       | 1959 | 2 | Miles Davis/Sessions/02.flac      |
      | Softly                 | Jazz Trio        | The Wynton Kelly Songbook    | Jazz Trio        | Jazz       | 2012 | 1 | Jazz Trio/Songbook/01.flac        |
      | Davis Cup              | The Racquets     | Sports Songs                 | The Racquets     | Pop        | 1985 | 1 | The Racquets/Sports Songs/01.mp3  |
      | Hyperballad            | Björk            | Post                         | Björk            | Electronic | 1995 | 4 | Bjork/Post/04.flac                |
      | Take On Me             | a-ha             | Hunting High and Low         | a-ha             | Pop        | 1985 | 1 | a-ha/Hunting High and Low/01.mp3  |
      | 1985                   | Bowling for Soup | A Hangover You Don't Deserve | Bowling for Soup | Rock       | 2004 | 5 | Bowling for Soup/Hangover/05.mp3  |
      | 戦場のメリークリスマス | 坂本龍一         | 戦場のメリークリスマス       | 坂本龍一         | Soundtrack | 1983 | 1 | Sakamoto/Merry Christmas/01.flac  |
      | Группа крови           | Кино             | Группа крови                 | Кино             | Rock       | 1988 | 1 | Kino/Gruppa krovi/01.flac         |
      | Пойдём                 | Кино             | Группа крови                 | Кино             | Rock       | 1988 | 2 | Kino/Gruppa krovi/02.flac         |
      | Li Beirut              | فيروز            | Maarifti Feek                | فيروز            |            | 1987 | 2 | Fairuz/Maarifti Feek/02.flac      |
      | Post                   | Post Office      | Letters                      | Post Office      | Indie      |      | 1 | Post Office/Letters/01.ogg        |
      | Blue                   | Joni Mitchell    | Blue Hour Sessions           | Joni Mitchell    | Folk       | 1971 | 1 | Joni Mitchell/Blue Hour/01.flac   |
      |                        |                  |                              |                  |            |      |   | Rips/track07_final_mix.mp3        |

  Rule: Case and Latin accents do not matter; other scripts match as typed

    Scenario Outline: A search finds the track
      When I search for "<search>"
      Then the track results are <tracks>

      Examples:
        | search      | tracks                     |
        | bjork       | "Hyperballad"              |
        | BJÖRK       | "Hyperballad"              |
        | hyperbállad | "Hyperballad"              |
        | 坂本        | "戦場のメリークリスマス"   |
        | メリー      | "戦場のメリークリスマス"   |
        | кино        | "Группа крови", "Пойдём"   |
        | пойдём      | "Пойдём"                   |
        | فيروز       | "Li Beirut"                |

    Scenario: A mark in another script is part of the letter
      When I search for "поидем"
      Then there are no results

    Scenario: A name stored with its accent as a separate character
      Given a track "Joga" by "Björk" whose artist is stored decomposed, "o" followed by a combining diaeresis
      When I search for "bjork joga"
      Then the track results are "Joga"
      And the result "Joga" marks "Björk" in its artist, the accent included

  Rule: Every word must match, in any order and in any field

    Scenario: Two words in different fields
      When I search for "davis blue"
      Then the track results are "So What", "Blue in Green"

    Scenario: Words in reverse order
      When I search for "blue davis"
      Then the track results are "So What", "Blue in Green"

    Scenario: A word found nowhere leaves no result
      When I search for "davis polka"
      Then there are no results

    Scenario: The album and genre are searched
      When I search for "kind jazz"
      Then the track results are "So What", "Blue in Green"
      And the album results are "Kind of Blue"

    Scenario: The album artist is searched
      When I search for "miles freeloader"
      Then the track results are "Freddie Freeloader"

    Scenario: The placeholders are not searched
      When I search for "unknown"
      Then there are no results

  Rule: Decades match the year; a bare year does not

    Scenario Outline: A decade word
      When I search for "<search>"
      Then the track results are <tracks>

      Examples:
        | search   | tracks                                                                                    |
        | 80s      | "Take On Me", "Davis Cup", "Группа крови", "Пойдём", "Li Beirut", "戦場のメリークリスマス" |
        | 1980s    | "Take On Me", "Davis Cup", "Группа крови", "Пойдём", "Li Beirut", "戦場のメリークリスマス" |
        | '80s     | "Take On Me", "Davis Cup", "Группа крови", "Пойдём", "Li Beirut", "戦場のメリークリスマス" |
        | eighties | "Take On Me", "Davis Cup", "Группа крови", "Пойдём", "Li Beirut", "戦場のメリークリスマス" |
        | 50s      | "So What", "Blue in Green", "Freddie Freeloader"                                          |
        | 70s      | "Blue"                                                                                    |
        | 00s      | "1985"                                                                                    |
        | 2010s    | "Softly"                                                                                  |

    Scenario: Part of a decade word is not a decade
      When I search for "198"
      Then the track results are "1985"

    Scenario: A decade and another word
      When I search for "pop 80s"
      Then the track results are "Take On Me", "Davis Cup"
      And the album results are "Hunting High and Low", "Sports Songs"

    Scenario: A bare year is text, not the year tag
      When I search for "1985"
      Then the track results are "1985"

  Rule: A file with no title tag is found by its file name

    Scenario: An untagged file
      When I search for "final mix"
      Then the track results are "track07_final_mix"
      And the result "track07_final_mix" says it was found by its file name "track07_final_mix.mp3", marking "final" and "mix"

    Scenario: The folders of an untagged file are not searched
      When I search for "rips"
      Then there are no results

    Scenario: A tagged file is not searched by its file name
      When I search for "01.flac"
      Then there are no results

  Rule: Nothing found

    Scenario: No results
      When I search for "xyz"
      Then there are no results
      And there is no top result

    Scenario: An empty search finds nothing
      When I search for "   "
      Then there are no results

  Rule: The top result is the best match

    Scenario: With no whole name, an artist comes before an album and a track
      When I search for "davis"
      Then the top result is the artist "Miles Davis"
      And the track results are "So What", "Blue in Green", "Freddie Freeloader", "Davis Cup"
      And the album results are "Kind of Blue", "Sessions"

    Scenario: With no whole name and no artist, an album comes before a track
      When I search for "blu"
      Then the top result is the album "Blue Hour Sessions"

    Scenario: Album and track with the same whole name: the album comes first
      When I search for "post"
      Then the top result is the album "Post"
      And the album results are "Post", "Letters"
      And the track results are "Hyperballad", "Post"

    Scenario: A whole title comes before part of a name, even an album's
      When I search for "blue"
      Then the top result is the track "Blue"
      And the album results are "Blue Hour Sessions", "Kind of Blue"
      And the track results are "Blue", "So What", "Blue in Green"

    Scenario: A whole artist name comes before part of an album title
      When I search for "wynton kelly"
      Then the top result is the artist "Wynton Kelly"
      And the album results are "The Wynton Kelly Songbook"

  Rule: The matching part is marked

    Scenario: Marks in the title and the artist
      When I search for "blue davis"
      Then the result "Blue in Green" marks "Blue" in its title and "Davis" in its artist

    Scenario: Marks follow the shown text, accents included
      When I search for "bjork"
      Then the result "Hyperballad" marks "Björk" in its artist

    Scenario: Marks on an album
      When I search for "kind"
      Then the album result "Kind of Blue" marks "Kind" in its title and nothing in its artist

  Rule: Artists are found by name

    Scenario Outline: A search finds the artist
      When I search for "<search>"
      Then the artist results are <artists>

      Examples:
        | search      | artists                                                                       |
        | miles       | "Miles Davis"                                                                 |
        | davis miles | "Miles Davis"                                                                 |
        | bjork       | "Björk"                                                                       |
        | wynton      | "Wynton Kelly"                                                                |
        | t           | "Jazz Trio", "Joni Mitchell", "Post Office", "The Racquets", "Wynton Kelly"   |
        | davis blue  | nothing                                                                       |
        | electronic  | nothing                                                                       |

    Scenario: What stands under the name
      When I search for "miles"
      Then the artist result "Miles Davis" says "2 albums"
      When I search for "wynton"
      Then the artist result "Wynton Kelly" says "1 track"

    Scenario Outline: "Various artists" and joined names are no artists, two spellings are one
      Given these tracks too:
        | title | artist   | album | album artist    | file       |
        | Swim  | Ann, Bob | Sea   |                 | sea/1.flac |
        | Dive  | ANN      | Hits  | Various Artists | va/1.flac  |
        | Float | Ann      | Hits  | Various Artists | va/2.flac  |
      When I search for "<search>"
      Then the artist results are <artists>

      Examples:
        | search  | artists |
        | ann     | "Ann"   |
        | ann bob | nothing |
        | various | nothing |

    Scenario: An artist with an album of the same name comes first
      Given a track "Song" by "Post" on an album
      When I search for "post"
      Then the top result is the artist "Post"

    Scenario: Marks in an artist's name, accents included
      When I search for "bjork"
      Then the artist result "Björk" marks "Björk"

  Rule: Playlists are found by name

    Background:
      Given these playlists:
        | name           | folder |
        | Road trip      |        |
        | Work           | yes    |
        | Björk for work |        |
        | Post           |        |
        | Davis          |        |

    Scenario Outline: A search finds the playlist
      When I search for "<search>"
      Then the playlist results are <playlists>

      Examples:
        | search    | playlists        |
        | road      | "Road trip"      |
        | trip road | "Road trip"      |
        | bjork     | "Björk for work" |
        | road jazz | nothing          |

    Scenario: Folders are not found
      When I search for "work"
      Then the playlist results are "Björk for work"

    Scenario: A playlist is not found by its tracks' names
      Given the playlist "Road trip" holds "Hyperballad"
      When I search for "hyperballad"
      Then the playlist results are nothing
      And the track results are "Hyperballad"

    Scenario: Only a playlist is found
      When I search for "road trip"
      Then the top result is the playlist "Road trip"

    Scenario: An album comes before a playlist with the same whole name
      When I search for "post"
      Then the top result is the album "Post"

    Scenario: A playlist's whole name comes before parts of other names
      When I search for "davis"
      Then the top result is the playlist "Davis"

    Scenario: With no whole name, a playlist comes before a track
      Given these playlists:
        | name        | folder |
        | Loader list |        |
      When I search for "loader"
      Then the top result is the playlist "Loader list"

    Scenario: Marks in a playlist's name, accents included
      When I search for "bjork"
      Then the playlist result "Björk for work" marks "Björk"
