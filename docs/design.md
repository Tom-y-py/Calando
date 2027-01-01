# Calando: design

Design pass 1 (Phase 2, step 5), done 2026-12-22. Rough layout of the main screens plus a colour, font and spacing list. The toolkit spike (step 6) rebuilds the Library screen from it. Pass 2 adds detail once the toolkit and theme format are chosen.

## How this was made

In the CLI, not Claude Design. Layouts are text wireframes and the look is a plain table, so no toolkit gets an edge in the spike (HTML/CSS would favour GTK, which styles widgets with CSS). An optional SVG preview checks the colours and fonts together; it is not the target the spike has to match.

## Base decisions

Decided 2026-12-22.

| Decision | Choice | Why |
|---|---|---|
| Themes | Dark by default, light theme included | The owner wants both. The colour list is written for both side by side. |
| Layout | Spotify-like: sidebar, main area, side panel, bottom bar | Familiar to people switching from Spotify. Full layout theming stays "later", so this is the fixed default for a while. |
| Font | System font, for now | Looks native and adds nothing to install. Can change later. |

## Screens in pass 1

1. Window frame (done)
2. Library: album grid and album detail (the spike screen) (done)
3. Home: recently played, recently added, most played (done)
4. Artist page: discography and top tracks (done)
5. Search results (done)
6. Queue panel (done)
7. Now playing view (done)
8. Playlists and playlist folders (done)
9. Library problems view (done)
10. States across screens: missing art, long and non-Latin names, compilations and multiple artists, empty library and first start, scan in progress, failed files (done)
11. Colour, font and spacing list (done)

Settings, the EQ and the sleep timer waited for pass 2 (section 13): settings are mostly text files, and the other two are small dialogs that don't shape the layout.

## 1. Window frame

```
+--------------------------------------------------------------------------------------------+
| [<] [>]    [ Search your library...                           / ]                    [=]   |
+-------------------+-----------------------------------------------------+------------------+
| Home              |                                                     | [Queue] Playing  |
| Library           |                                                     |              [x] |
| Problems     12   |                                                     | Now playing      |
|                   |                                                     |  > Track title   |
| PLAYLISTS     [+] |                   MAIN AREA                         |    Artist        |
|   Road trip       |                                                     |                  |
| v Work            |   Home, Library, Album, Artist, Search results,     | Next up          |
|     Focus         |   Playlist, Problems                                |    Track B       |
|     Coding        |                                                     |    Track C       |
|   Running         |                                                     |    Track D       |
|                   |                                                     |    ...           |
+-------------------+-----------------------------------------------------+------------------+
| Scanning 4,210 / 20,000  [##########..........]   3 files failed (show)                    |
+--------------------------------------------------------------------------------------------+
| [art]  Track title that may be long...   shuffle  |<   ||   >|  repeat    playing queue EQ  |
|        Artist - Album                    1:23 [=========o-----------] 4:56   vol [====o-]  |
+--------------------------------------------------------------------------------------------+
```

**Top bar.** Back and forward, the search field, and a menu (`[=]`) for settings, the sleep timer and the keyboard shortcuts. Typing in the search field shows results in the main area; there is no separate Search page. The search field is one key away (`/` or Ctrl+L).

**Sidebar.** Home, Library, Problems (with a count; hidden when there are none, but not while there are ignored ones, so "Show ignored" stays in reach) and the playlist tree with folders that open and close.

**Status strip.** A thin line above the bottom bar, only while a scan runs or when the last scan had failed files. It shows scan progress and the failed-file count; "show" opens those files in the Problems view. The problems count lives in the sidebar instead, because a messy library always has some problems and the strip would then never go away.

**Main area.** One page at a time, with back and forward history like a browser.

**Side panel.** On the right, opened and closed from the bottom bar. Two tabs: Queue and Now playing (big art and track details), as in Spotify. A side panel rather than a page, so you can browse and see the queue at the same time.

**Bottom bar.** Always visible. Art and track info on the left (click goes to the album), transport controls and seek bar in the middle, Now playing, Queue, EQ and volume on the right. Long titles end in "..." and the full text shows on hover and to screen readers.

**Keyboard.** F6 moves focus between regions: top bar, sidebar, main area, side panel, status strip (while shown), bottom bar. Tab moves within a region; arrow keys move through lists and grids. Focus is an accent-coloured outline, always visible, never only a colour change. Shortcut hints show inside fields where they fit (`/` in the search field), in tooltips, and in a full list on `?` (section 12).

**Back and forward.** Alt+Left goes back, Alt+Right goes forward, as in browsers and Thunar. They work everywhere, the search field included: text editing uses Ctrl+Left, not Alt+Left. The back and forward side buttons of a mouse do the same (checked in Slint, section 14). Every clickable area passes them on, because Slint gives a click only to the area under the pointer. Escape never moves through history: it only cancels the latest temporary thing (a menu, a dialog, the search). Why: one meaning everywhere is easier to learn than an Escape that goes back on some pages and not on others. History lasts only while Calando is open.

**Starting focus.** Every page has a start item.

- Opened from inside the main area (for example Enter on an album card): focus goes to the page's start item.
- Opened from the sidebar, top bar or bottom bar: focus stays where it was, so you can arrow through the sidebar trying pages. F6 then enters the main area on the start item.
- Back and forward put focus back on the item that had it when you left, at the same scroll position.
- Opening the Queue or Now playing panel does not move focus into it; F6 reaches it. Why: the panel is for glancing at while browsing.

| Page | Start item |
|---|---|
| Home | First quick tile |
| Library, Albums and Artists tabs | First card |
| Library, Tracks tab | First row |
| Album, artist and playlist pages | Play button (one Enter plays it all; Down or Tab reaches the tracks) |
| Playlist folder page | First playlist card |
| Search results | Focus stays in the search field; Down moves into the results |
| Problems view | First problem row |
| Dialogs (Album info, Track info) | First control; Escape closes and focus returns to what opened the dialog |
| Confirmation dialogs | The safe button (Cancel, Skip) |
| Settings page | Add folder |
| EQ popup | On switch |
| Shortcut list (`?`) | The list |
| First start | Use ~/Music, or Add a folder... |

The focus outline shows only after a key press, not after a mouse click (checked in Slint, section 14). Text fields show it whenever they have focus, since that is where typing goes.

**Narrow window.** The sidebar shrinks to icons and the side panel slides over the main area instead of taking space. The minimum size comes with the look list.

In the bottom bar, the art and the album name open the album page; the artist name opens the artist page (as in Spotify).

States, keys and screen-reader names for the frame: section 14.

## 2. Library

The spike screen. Opens on the tab that was open last.

**Album grid**

```
+-----------------------------------------------------+
| Library                                             |
| [Albums] Artists  Tracks         Sort: Artist  v    |
|                                                     |
| +--------+  +--------+  +--------+  +--------+      |
| |  art   |  |  art   |  |   ?    |  |  art   |      |
| |        |  |        |  | no art |  |        |      |
| +--------+  +--------+  +--------+  +--------+      |
| Abbey Road  Kind of B.. Untitled    Best of the     |
| The Beatles Miles Davis Unknown     80s             |
| 1969        1959        artist      Various artists |
|                                     1998            |
| +--------+  +--------+  +--------+  +--------+      |
| |  art   |  ...                                     |
+-----------------------------------------------------+
```

- **Tabs:** Albums, Artists, Tracks. Artists is the same grid with round photos, or initials when there is no photo. Tracks is a plain list with sortable columns.
- **Sort:** Artist, Album, Year, Recently added. No filter box: the search field in the top bar does that.
- **Card:** art, album title, album artist, year. Long names are cut at two lines with "...". With no art, a plain tile with a note icon, never an empty hole. With no album artist, the track artist, then "Unknown artist". Compilations show "Various artists".
- **Grid size** follows the window width; card size is in the look list.

**Album detail**

Opens in the main area. Back returns to the grid at the same scroll position.

```
+-----------------------------------------------------+
| +-----------+                                       |
| |           |  ALBUM                                |
| |    art    |  Best of the 80s                      |
| |           |  Various artists - 1998               |
| +-----------+  2 discs, 32 tracks, 2 h 4 min        |
|                                                     |
| [ Play ]  [ Shuffle ]  [ Add to queue ]   [...]     |
|                                                     |
|  #   Title                        Artist      Time  |
|  Disc 1 ------------------------------------------- |
|  1   Take On Me                   a-ha        3:48  |
|  2 > Don't You (Forget About Me)  Simple M..  4:23  |  <- playing
|  3   99 Luftballons               Nena        3:53  |
|  Disc 2 ------------------------------------------- |
|  1   ...                                            |
+-----------------------------------------------------+
```

- **Artist column** only when the tracks have different artists (compilations, featured artists).
- **Disc headers** only on albums with more than one disc.
- **Playing track:** marked with `>` and the accent colour, never colour alone.
- **Menus:** `[...]` and right-click open the same menu: go to artist, add to playlist, Album info. On a track: go to artist, add to queue, add to playlist, Track info.
- **Album info and Track info:** a small dialog with the technical details, kept out of the main page: format, bit depth and sample rate (for example FLAC 16-bit / 44.1 kHz, or "Mixed formats"), bitrate, ReplayGain values, and for a track its file path. The file path helps find a messy file to fix in Picard.
- **Keyboard:** Enter plays the selected track, `q` adds it to the queue, the menu key or Shift+F10 opens its menu.

## 3. Home

```
+-----------------------------------------------------+
| Home                                                |
|                                                     |
| +--------------------+ +--------------------+       |
| |[art] Abbey Road    | |[art] Road trip     |       |
| +--------------------+ +--------------------+       |
| |[art] Kind of Blue  | |[art] Best of 80s   |       |
| +--------------------+ +--------------------+       |
| |[art] Discovery     | |[ ? ] Untitled      |       |
| +--------------------+ +--------------------+       |
|                                                     |
| Recently played                         Show all >  |
| +------+ +------+ +------+ +------+ +------+        |
| | art  | | art  | | art  | | art  | | art  |        |
| +------+ +------+ +------+ +------+ +------+        |
| Title    Title    Title    Title    Title           |
|                                                     |
| Recently added                          Show all >  |
| +------+ +------+ ...                               |
|                                                     |
| Most played albums              [This month] v      |
|                                         Show all >  |
| +------+ +------+ ...                               |
|                                                     |
| Most played tracks              [This month] v      |
|  1  [art] Track title - Artist              3:48    |
|  2  [art] Track title - Artist              4:23    |
|  ...                                    Show all >  |
+-----------------------------------------------------+
```

- **Quick tiles:** the 6 albums or playlists played last, as small wide tiles, the way Spotify's home starts. One click opens; a play button on hover plays.
- **Recently played** (decided by the owner, 2026-12-30): albums that were chosen: started as an album, or holding a track picked by hand, from a playlist or from search. Tracks nobody picked do not count here, or they would fill the row with random albums: the shuffled library that follows an album (section 6), and the rest of the list after a track picked in the Tracks tab or in search. Picking a track in the queue does count. All these plays count in Most played.
- **Rows:** as many cards as fit the width, plus "Show all" for the full list. No sideways scrolling: it is awkward with a mouse wheel.
- **Most played:** two rows, albums as cards and tracks as a short list (5 tracks). Each has its own time span: this month (default), this year, all time. Counted from the local play history.
- **Empty states:** with an empty library, one message, "Add a music folder to get started", with a button that opens the folder setting. With music but no plays yet, the played rows are hidden and only Recently added shows.
- **Keyboard:** each row is one Tab stop; arrow keys move within it, Enter opens.

## 4. Artist page

```
+-----------------------------------------------------+
|  +-------+                                          |
|  |  ( )  |  ARTIST                                  |
|  | photo |  Miles Davis                             |
|  +-------+  12 albums, 148 tracks                   |
|                                                     |
| [ Play ]  [ Shuffle ]   Albums in order [ o  ]      |
|                                           [...]     |
|                                                     |
| Top tracks                         [This month] v   |
|  1  [art] So What               Kind of Blue  9:22  |
|  2  [art] Blue in Green         Kind of Blue  5:37  |
|  3  [art] Freddie Freeloader    Kind of Blue  9:46  |
|  4  ...                                             |
|  5  ...                                 Show 10 >   |
|                                                     |
| Albums                          Sort: Newest v      |
| +------+ +------+ +------+ +------+                 |
| | art  | | art  | | art  | | art  |                 |
| +------+ +------+ +------+ +------+                 |
| Doo-Bop  Tutu     Bitches  ...                      |
|          Brew                                       |
| 1992     1986     1970                              |
|                                                     |
| Singles and EPs                                     |
| +------+ ...                                        |
|                                                     |
| Appears on                                          |
| +------+ ...                                        |
+-----------------------------------------------------+
```

- **Photo:** a local `artist.jpg` if there is one, otherwise a round tile with initials. Online photos come later, when switched on.
- **Play:** the top tracks first (as shown, for the chosen time span), then everything else by the artist shuffled, without repeating the top tracks. With no plays yet, it goes straight to the shuffle.
- **Albums in order:** a switch next to Play. When on, Play goes album by album instead, newest first, matching the album list, without shuffling. The switch is remembered and applies on every artist page.
- **Shuffle:** everything by the artist shuffled from the start.
- **Top tracks:** 5 by local play count, "Show 10" to expand. Same time span choice as Home. Hidden when there are no plays yet.
- **Albums, Singles and EPs:** split by the release type tag, if the files have it (Picard writes it). Files without the tag go under Albums. A section with nothing in it is hidden. Sorted newest first by default.
- **Appears on:** compilations and other artists' albums that include one of their tracks.
- **Keyboard:** each section is one Tab stop; arrow keys move within it.

Noted for Phase 3, not design: whether a track tagged "a-ha feat. Someone", or with two artists in one tag, shows on both artists' pages is a scanner rule. It goes into the scanner tests and the messy test library.

## 5. Search results

Typing in the top bar replaces the main area with results as you type.

```
+-----------------------------------------------------+
| Results for "davis"                                 |
| [All] Tracks  Albums  Artists  Playlists            |
|                                                     |
| Top result          Tracks                          |
| +----------------+   [art] So What - M. Davis  9:22 |
| |  ( photo )     |   [art] Blue in Green ...   5:37 |
| |  Miles Davis   |   [art] Davis Cup - ...     3:10 |
| |  Artist        |   [art] ...                      |
| +----------------+                     Show all >   |
|                                                     |
| Artists                                             |
|  ( ) Miles Davis   ( ) Davis Sisters  ...           |
|                                                     |
| Albums                                              |
| +------+ +------+ ...                               |
|                                                     |
| Playlists                                           |
| +------+ ...                                        |
+-----------------------------------------------------+
```

- **Tabs:** All shows a few of each kind; a tab shows the full list of one kind.
- **What it searches:** title, artist, album artist, album, genre, decade, and the file name for files with no tags, so untagged files can still be found.
- **Decades, not single years:** "80s", "1980s" or "eighties" match years 1980–1989. A single year such as "1985" is not matched against the year tag.
- **Matching:** case and accents don't matter ("bjork" finds "Björk"); non-Latin names match as typed. Words can come in any order and all must match, so "jazz 60s" finds jazz from the sixties and "davis blue" finds "Blue in Green" by Miles Davis.
- **Top result:** the best match, shown big, as in Spotify.
- **Recent searches:** the last 10, stored only on this PC, shown when the empty field is clicked, with a "Clear" link.
- **No results:** "Nothing found for 'xyz'", with the hint "Files without tags are searched by file name".
- **Keyboard:** `/` jumps to the field, Down moves into the results, Enter plays or opens, Esc clears the search and returns to the previous page.
- Advanced syntax (`artist=Bach year<1990`) stays on the later list; plain typing must keep working when it comes.

## 6. Queue panel

A tab in the right side panel.

```
+------------------------+
| [Queue] Now playing [x]|
|              History ^ |
| Now playing            |
|  [art] Take On Me      |
|        a-ha            |
|                        |
| Next in queue   Clear  |
|  [art] So What         |
|        Miles Davis     |
|  [art] Blue in Green   |
|        Miles Davis     |
|                        |
| Next from:             |
| Best of the 80s        |
|  [art] Don't You (F... |
|        Simple Minds    |
|  [art] 99 Luftballons  |
|        Nena            |
|  ...                   |
+------------------------+
```

- **Two parts, as in Spotify:** "Next in queue" holds tracks added by hand (`q` or the menu); they play first, and what was added last plays next, before what was added earlier; an album added at once keeps its order (owner's choice, 2026-12-28). "Next from" holds the rest of what was started: the album, artist, playlist or search results.
- **Play on an album, playlist or folder** plays it whole and nothing else: "Next in queue" is emptied, shuffle goes off, and it starts at track 1. Its Shuffle button plays it shuffled and keeps the queued tracks. Starting one of its tracks plays on from there to its end, in order, and also keeps them (owner's choice, 2026-12-28).
- **After its last track** the whole library follows, shuffled, as "Next from: All tracks", with Shuffle on in the bottom bar. With repeat on, the album or track repeats instead. The first library track is never one of the album's own; an album that is the whole library just ends. Lists started from the Tracks tab or search results still end where they end.
- **History:** hidden by default, so scrolling up by mistake never lands in it. A small "History" button at the top of the panel shows the last 50 played tracks above Now playing, each once, at its last play (owner's choice, 2026-12-28; every play still counts in Most played); only then can you scroll up into them. Clicking it again, or closing the panel, hides them.
- **Editing:** drag to reorder, or Alt+Up and Alt+Down. Delete removes a track. "Clear" empties only the hand-added part.
- **Shuffle and repeat** stay in the bottom bar. With shuffle on, "Next from" shows the shuffled order, so you see what is really coming.
- Double-click or Enter jumps to that track.
- **Restored on restart:** the queue, the current track and the position in it are saved on this PC and come back the next time Calando opens.

## 7. Now playing view

The other tab in the right side panel.

```
+------------------------+
| Queue [Now playing] [x]|
|                        |
| +--------------------+ |
| |                    | |
| |     big art        | |
| |                    | |
| +--------------------+ |
|                        |
| Take On Me             |
| a-ha                   |
| Best of the 80s - 1998 |
|                        |
| Next up                |
|  [art] So What         |
|        Miles Davis     |
|                        |
| Lyrics (later)         |
+------------------------+
```

- Big art, title, artist and album; artist and album open their pages.
- "Next up" shows one track, with a link to the full queue.
- Room for lyrics and artist info later. Format details stay in Track info.
- With missing art, the same note-icon tile as everywhere, larger.

## 8. Playlists and folders

**Playlist page**

```
+-----------------------------------------------------+
| +-----------+                                       |
| | art | art |  PLAYLIST                             |
| |-----+-----|  Road trip                            |
| | art | art |  42 tracks, 2 h 51 min                |
| +-----------+                                       |
|                                                     |
| [ Play ]  [ Shuffle ]                     [...]     |
|                                                     |
|  #  Title             Artist      Album       Time  |
|  1  [art] Take On Me  a-ha        Best of ..  3:48  |
|  2  [art] So What     Miles D..   Kind of ..  9:22  |
|  3  [art] Old song    (file missing)          --:-- |  <- muted text
|  ...                                                |
+-----------------------------------------------------+
```

- **Cover:** a 2x2 grid of the first four album covers in the playlist, as in Spotify. With fewer than four albums, the first cover fills the tile.
- **Columns:** title, artist, album, time. "Date added" is in the column menu, hidden by default.
- **Missing files:** a moved or deleted file keeps its row, in muted text and marked "file missing", and is skipped when playing. It also shows in the Problems view. If the file comes back, the row works again. Why: deleting rows silently would empty playlists whenever a disk is not mounted.
- **Editing:** drag or Alt+Up/Down to reorder, Delete removes, F2 renames the playlist. Tracks are added with "Add songs" on the playlist's page, from any track menu ("Add to playlist") or by dragging onto a playlist in the sidebar.
- **Duplicates:** adding a track that is already in the playlist asks "Already in Road trip. Add anyway?"
- **Deleting a playlist** asks first, because there is no undo for a whole playlist.

**Folders**

- `[+]` in the sidebar offers "New playlist", "New folder" and "Import .m3u...". Playlists are dragged into folders; folders can hold folders.
- A folder opens a page with its playlists as cards. Play on a folder plays its playlists one after another.

Decided in step 7 (`docs/config-format.md`): playlists live in Calando's database; `.m3u` files (plain text lists of file paths that other players read) are imported and exported on request.

**.m3u export** (pass 2)

- "Export as .m3u" in the playlist menu opens the system save dialog with "Road trip.m3u8".
- **UTF-8, `.m3u8` by default.** Why: plain `.m3u` has no fixed encoding, so non-Latin names break in other players. Typing `.m3u` keeps the same content.
- **Extended M3U:** each entry has an info line with the length and "Artist - Title", so other players show names before scanning.
- **Paths** are relative to the playlist file when it is saved inside a music folder, full paths otherwise. Why: the music folder can then be copied with its playlists to another device (the phone, later) and still work.
- **Missing files** are written too, with their last known path.
- Single playlists only; folder export can come later.
- The status strip confirms "Exported Road trip, 42 tracks".

**.m3u import** (pass 2)

- "Import .m3u..." in the sidebar `[+]` menu; the system file picker allows several files, one playlist each.
- **Name** from the file name; a clash becomes "Road trip (2)".
- **Matching:** by path first (relative paths from the playlist file's folder, `file://` addresses decoded), then by file name when exactly one library track has it.
- **Unmatched entries stay as "file missing" rows**, never dropped. They show in Problems under Missing and work again if the file turns up.
- **Web addresses** (streams) are skipped and counted.
- **Encoding:** UTF-8 first, then Windows-1252 (older Windows players such as Winamp).
- **Afterwards** the new playlist's page opens and the status strip says "Imported Road trip: 40 of 42 tracks found, 2 missing", with "show" leading to Problems.
- **Importing again creates a new playlist**; the database is the master copy, so nothing is synced.
- No options or dialogs beyond the file picker.

## 9. Library problems view

Opened from "Problems" in the sidebar, or "show" in the status strip. Read-only: it reports problems and never changes files. Fixing is done in a tag editor such as MusicBrainz Picard.

```
+-----------------------------------------------------+
| Library problems                                    |
| Fix these in a tag editor such as Picard. This list |
| updates by itself when files change.                |
|                                                     |
| [All 12] Failed 3  Tags 5  Art 2  Duplicates 1      |
|          Missing 1                                  |
|                                                     |
| Failed to read (3)                                  |
|  ! broken.mp3        Not a valid audio file         |
|    ~/Music/Misc/broken.mp3                          |
|  ! empty.flac        File is empty                  |
|    ~/Music/Rips/empty.flac                          |
|                                                     |
| Tag problems (5)                                    |
|    track01.mp3       No artist, no album            |
|    ~/Music/Unsorted/track01.mp3                     |
|  ...                                                |
|                                                     |
| Missing art (2)                                     |
|    Untitled - Unknown artist   No embedded art,     |
|                                no cover.jpg         |
| Duplicates (1)                                      |
|    So What - Miles Davis       2 copies             |
| Missing files (1)                                   |
|    Old song                    In playlist Road trip|
+-----------------------------------------------------+
```

- **Groups:** Failed (files that could not be read), Tags (missing title, artist or album), Art (no embedded art and no `cover.jpg` or `folder.jpg`), Duplicates (the same track more than once), Missing (playlist entries whose file is gone).
- **Each row** shows what is wrong and the full file path.
- **Row menu:** Open containing folder (in the file manager), Copy path, Ignore. No "Open in Picard" for now: the first two already reach the file, and a launcher would need to handle Picard being missing, a Flatpak or a Debian package. Easy to add later.
- **Ignore** hides one problem for good. Why: a messy library has duplicates on purpose, most often the same song on its own album and on a compilation; without Ignore they would stay forever and the sidebar count would never reach zero. "Show ignored" brings them back.
- **Fixing:** when a file changes, Calando notices through inotify and the row disappears. No rescan needed.
- **Empty:** "No problems found", with the date and time of the last scan and how many problems are ignored.

Noted for Phase 3, not design: what counts as a duplicate (same artist, title and length, or the same audio) is a scanner rule.

## 10. States across screens

**Settled on the screens above**

- Missing art: a plain tile with a note icon, at every size.
- Missing album artist: the track artist, then "Unknown artist". Compilations show "Various artists".
- Long names: cut with "..." (two lines on cards), full text on hover and for screen readers.
- Empty Home, empty search, empty Problems, missing playlist files, failed files in the status strip.

**First start**

```
+-----------------------------------------------------+
|                                                     |
|            Welcome to Calando                       |
|                                                     |
|   Calando plays music files from folders on this    |
|   PC. Nothing about what you play leaves it.        |
|                                                     |
|            [ Use ~/Music ]                          |
|            [ Add another folder... ]                |
|                                                     |
+-----------------------------------------------------+
```

- If `~/Music` exists it is offered as the main button; "Add another folder" opens a folder picker. Without `~/Music`, only the folder picker shows. The choice is written to the config file like any setting.

**First scan.** The library fills in while the scan runs, so the first albums can be played after a few seconds instead of after 20,000 files. The status strip shows progress.

**Playback errors.** A file that cannot be played (deleted while queued, broken halfway) is skipped, and the status strip shows a short message such as "Skipped broken.mp3: file could not be read". Playback never stops silently and no dialog has to be clicked away. If the audio device disappears, playback pauses and resumes when a device comes back.

**Non-Latin and right-to-left names.** Japanese, Cyrillic and similar text must show correctly with the system font. Arabic and Hebrew run right to left, which is mostly the toolkit's job. Checked in the toolkit spike (see below).

## Input for the toolkit spike

Decided 2026-12-22, to go into the step 6 criteria:

- The spike rebuilds the Library screen (album grid, album detail, bottom bar) with this document's colours, fonts and spacing.
- Its sample data includes messy names: a Japanese name, an Arabic (right-to-left) name, a very long title, an album with no art and a compilation. Each toolkit must show them correctly.

## 11. Colours, fonts and spacing

Starting values for the theme file. Easy to change later: the theme format (step 7) exists so these can be tweaked without code changes. Numbers in brackets are contrast ratios against the base background; the accessibility guideline WCAG AA asks for at least 4.5 for normal text and 3 for large text and outlines.

**Colours**

| Role | Dark (default) | Light | Used for |
|---|---|---|---|
| Base background | `#121214` | `#FAFAFB` | main area |
| Raised background | `#1B1B1F` | `#F0F0F3` | sidebar, side panel, bars |
| Hover | `#26262B` | `#E5E5EA` | row or card under the mouse |
| Selected | `#313138` | `#DADAE1` | selected row |
| Text | `#ECECEF` (15.9) | `#18181B` (17.0) | main text |
| Muted text | `#A6A6B0` (7.8) | `#55555F` (7.1) | artist under title, times, hints, placeholders |
| Faint text | `#74747E` (4.0) | `#85858F` (3.5) | disabled items only (exempt from the contrast rule) |
| Accent | `#A98BFA` (6.9) | `#6340CC` (6.4) | playing track, Play button, focus outline, links |
| Text on accent | `#121214` | `#FFFFFF` | label on the Play button |
| Error | `#FF7A7A` (7.4) | `#B71C1C` (6.3) | failed files |
| Warning | `#E8B44A` (9.9) | `#805500` (6.3) | problems count |
| Popup background | `#232328` | `#FFFFFF` | popups, dialogs, menus, tooltips |
| Line | `#34343B` | `#D4D4DB` | edges of popups and dialogs, dividers (decorative) |
| Control edge | `#70707A` (3.8) | `#80808A` (3.8) | search field outline, empty part of sliders (seek bar, volume, EQ) |
| Dim | `#00000080` | `#00000040` | darkens the window behind a dialog that blocks it |

- **Accent: violet.** Not Spotify's green, so Calando does not look like their brand, and distinct from the error red and the warning amber. Teal (`#3CC8B6`) and blue (`#6AA8FF`) also passed; amber was ruled out because it reads as a warning.
- The playing track is shown in bold accent.
- **Checked on every background** (pass 2, item 9, 2026-12-24), not only the base one: text, muted text, accent, error and warning are at least 4.5 on base, raised, hover, selected and popup backgrounds in both themes; control edges are at least 3 against the backgrounds they sit on. For that, the light accent, error and warning were darkened (were `#6A45D6`, `#C62828`, `#8F5F00`; the light accent on the selected row was 4.4).
- "File missing" rows use muted text plus the "(file missing)" label and `--:--`, not faint text: they take focus, so they are not disabled, and faint text fails the contrast rule.
- Art tiles (loading and no art) use the hover colour; the note icon uses muted text.

**Fonts**

- System font.
- Sizes in px at 100% scaling: 12 small (times, hints), 14 body, 16 subtitles, 20 section titles, 28 page titles, 36 album and artist names in page headers.
- Regular and bold only.
- Track times: Slint 1.19 cannot turn on tabular figures (a font setting that gives all digits the same width). This is accepted: the system font, DejaVu Sans, already has equal-width digits in regular and bold. As a guard for any font, time labels in track rows and both seek bar times get a fixed width and are right-aligned, so times line up and never shift sideways as they change. No font is bundled. Revisit if Slint adds font-feature settings. Checked: Slint uses DejaVu Sans (section 14).

**Spacing and shapes**

- Spacing steps: 4, 8, 12, 16, 24, 32, 48.
- Corner radius: 4 for buttons and fields, 8 for cards and art, round for artist photos.
- Focus outline: 2 px in the accent colour, 2 px away from the item.

**Sizes**

- Art: 40 in lists, 56 in the bottom bar, 160 in grid cards, 220 in album headers, 280 in Now playing.
- Rows: 56 with art (40 px art, 8 above and below), 36 without (playlist tree, settings, shortcut list). A problem row is 50, as it has two lines of text, and 18 more for each further copy of a duplicate.
- Icons: 20 in buttons, 16 inline (`!` mark, speaker mark, sort triangle).
- Buttons: Play 40 round, other bottom bar buttons 32.
- Top bar 48 high, status strip 28, bottom bar 80.
- Sidebar 240 wide (64 when shrunk to icons), side panel 320.
- Window: opens at 1280 x 800 the first time, then remembers its size. Minimum 800 x 560; below 1000 wide the sidebar shrinks to icons. The owner's screen is 1920 x 1080.

No SVG preview was made: the owner chose to tweak colours later in the theme file instead.

The theme file keys for all of these values are listed in `docs/config-format.md`, "Theme file keys". Window size, minimum size and the 1000 px sidebar point are not theme values: they are layout, and layout theming is later.

## 12. Keyboard shortcuts

Pass 2, decided 2026-12-24. This is the list `?` shows. Key bindings live in `[keys]` in `config.toml` (`docs/config-format.md`).

**Rules**

- **Text field first.** While the search field has focus, editing keys (Space, Ctrl+Left/Right, Home/End, Delete, Ctrl+A) edit text and the shortcuts on them pause. Alt+Left/Right still work there.
- **Space** plays and pauses everywhere except on buttons, switches and the search field, where it keeps its normal job of pressing or typing. Why: keyboard and screen-reader users rely on Space to press buttons; most of the time focus is on a grid or list, where Space is free.
- **Player toggles use Ctrl, not single letters.** Why: typing a search while focus is not in the search field would otherwise fire them ("miles" would mute, then toggle shuffle). `q`, `/` and `?` stay single keys: a stray press is harmless and visible.
- **Fixed keys**, not in `[keys]`: Tab, Shift+Tab, arrows, Enter, Escape, F6, Home/End, Page Up/Down, the menu key and Shift+F10. Why: screen readers and keyboard users expect them, and the toolkit's own controls depend on them.
- **Tabs:** Ctrl+Page Up/Down switch the tabs of the area that has focus: the Library tabs in the main area, Queue and Now playing in the side panel.
- **Media keys** on the keyboard go through MPRIS (the desktop's standard player control), so they are not in `[keys]`.

**Shortcuts that can be changed**

| Action name | Default | What it does |
|---|---|---|
| `play_pause` | Space | Play or pause |
| `next` | Ctrl+Right | Next track |
| `previous` | Ctrl+Left | Previous track; past 3 s it restarts the current track |
| `seek_forward` | Shift+Right | Forward 5 s |
| `seek_back` | Shift+Left | Back 5 s |
| `volume_up` | Ctrl+Up | Volume up |
| `volume_down` | Ctrl+Down | Volume down |
| `mute` | Ctrl+M | Mute on or off |
| `shuffle` | Ctrl+S | Shuffle on or off |
| `repeat` | Ctrl+R | Next repeat mode, as the button |
| `back` | Alt+Left | Back in page history (section 1) |
| `forward` | Alt+Right | Forward in page history (section 1) |
| `go_home` | Alt+Home | Home page |
| `focus_search` | `/`, Ctrl+L, Ctrl+F | Jump to the search field |
| `toggle_side_panel` | F9 | Open or close the side panel |
| `add_to_queue` | `q` | Add the focused track or album to the queue, to play next |
| `info` | Ctrl+I | Album info or Track info for the focused item |
| `remove` | Delete | Remove from the queue or a playlist |
| `move_up` | Alt+Up | Move up in the queue or a playlist |
| `move_down` | Alt+Down | Move down in the queue or a playlist |
| `rename` | F2 | Rename a playlist or folder |
| `new_playlist` | Ctrl+N | New playlist |
| `new_folder` | Ctrl+Shift+N | New playlist folder |
| `open_menu` | F10 | Open the top bar menu |
| `open_settings` | Ctrl+Comma | Open settings |
| `show_shortcuts` | `?` | Show this list |
| `open_eq` | Ctrl+E | Open the EQ popup (section 13) |
| `sleep_timer` | Ctrl+T | Open the sleep timer choices (section 13) |
| `quit` | Ctrl+Q | Quit |

**In the config file**

```toml
[keys]
play_pause = ["Space"]
focus_search = ["/", "Ctrl+L"]
mute = []            # an empty list turns the shortcut off
```

- Only changed actions are listed; the rest keep their defaults.
- An unknown key name, or one key given to two actions, gives a warning; the action that could not be set keeps its default and the app still starts (the same rule as bad theme values).
- An empty list turns a shortcut off. With remapping this meets WCAG 2.1.4, which asks that single-letter shortcuts (`q`, `/`, `?`) can be remapped or turned off.

## 13. Settings, EQ and sleep timer

Pass 2, decided 2026-12-24.

**Settings page**

A page in the main area, so Back works as anywhere. Opened from the top bar menu or Ctrl+Comma.

```
+-----------------------------------------------------+
| Settings                                            |
|                                                     |
| Library                                             |
|  Music folders                                      |
|   ~/Music                                [Remove]   |
|   /mnt/data/Rips                         [Remove]   |
|   [ Add folder ]              [ Rescan now ]        |
|                                                     |
| Playback                                            |
|  Volume levelling (ReplayGain)  [ Album      v ]    |
|                                                     |
| Look                                                |
|  Theme                          [ Dark       v ]    |
|  Theme changes apply after a restart.               |
|                                                     |
| Files                                               |
|  [ Open config file ]  [ Open themes folder ]       |
|  [ Keyboard shortcuts ]                             |
|                                                     |
| About                                               |
|  Calando <version> - GPL-3.0 - no data leaves this PC |
+-----------------------------------------------------+
```

- **On screen** only what someone needs without opening a file: music folders, volume levelling, theme. Key bindings and theme values are file-only; "Open config file" opens `config.toml` in the text editor, "Keyboard shortcuts" shows the section 12 list. Why: core rule 2 puts settings in text files; the page covers the basics instead of repeating every option twice.
- **Volume levelling** uses the ReplayGain tags: Off, Track or Album. Album is the default and falls back to track values when an album has none. Why Album: it keeps an album's quiet and loud songs as the artist meant them.
- **Removing a folder** never touches files. Its tracks leave the library, but play counts and playlist entries stay in the database, so adding the folder again brings everything back. No confirmation dialog for that reason.
- **Theme** lists Dark, Light and the theme files in the themes folder. Applies after a restart (step 7: live reload later).
- **Not settings:** gapless is always on. Sound goes to the system's default output, changed in the desktop's sound settings as for any app. No online features in v1, so no privacy section yet.
- **What `config.toml` holds:** only choices the user makes, by hand or on this page. Volume, window size, last tab and scroll position go into the database with the queue (`docs/config-format.md`).

**EQ**

A popup above the EQ button in the bottom bar. Escape or a click outside closes it.

```
+-------------------------------------------------------+
| Equalizer        [ On ]        Preset [ Custom   v ]  |
|  +6 |  .    .    o    .    .    .    .    .    .    .  |
|   0 |  o    o    |    o    o    o    o    o    o    o  |
|  -6 |                                                 |
|      31   62  125  250  500   1k   2k   4k   8k  16k  |
|                                    [ Reset to flat ]  |
+-------------------------------------------------------+
```

- **10 bands**, 31 Hz to 16 kHz, -12 to +12 dB. Changes apply while dragging.
- **Presets:** Flat, Bass boost, Treble boost, Vocal, and Custom, which keeps the last edits. Named user presets later.
- **No preamp slider.** Calando lowers the overall level by the biggest boost, so boosted bands never clip (distort past the maximum). One control less to understand.
- **A popup, not a window.** Why: the EQ is set once and left alone, and a second window would add Slint multi-window and Flatpak checks for no gain.
- **Saved** in `config.toml` under `[eq]` when the popup closes, not on every drag.
- **On or off shows in the bottom bar:** the EQ button carries a small "on" mark, not only a colour; screen readers hear "Equalizer, on".

**Sleep timer**

In the top bar menu, or Ctrl+T.

- **Choices:** 15, 30, 45, 60 or 90 minutes, End of current track, Off.
- **At the end** the music fades out over 10 seconds and pauses. Calando does not quit, so the queue and position stay. Why the fade: a hard stop wakes you up.
- **While it runs** a small "Sleep 23 min" countdown (minutes only, "under 1 min" at the end; section 14) sits in the bottom bar next to the volume; clicking it changes or cancels the timer. Gone when the timer is off.
- **Not remembered** after a restart.

## 14. States, keys and screen-reader names

Pass 2, item 4, one screen at a time in pass 1 order. Started 2026-12-24.

### General rules

| State | Look | Notes |
|---|---|---|
| Hover | Hover background on rows, cards and buttons; text links get an underline | Hover never holds anything only the mouse can reach: every hover button also has a key |
| Focus | 2 px accent outline (section 1) | Shown only after a key press; a click hides it again |
| Selected | Selected background | There is no multi-select, so in a list the selected row is the focused row. When focus leaves the list the row keeps its selected background, showing where focus will return |
| Playing | Bold accent plus `>` (section 2) | |
| Disabled | Faint text, no hover | Skipped by Tab. Screen readers still find it and hear "unavailable" |
| Pressed | Selected background while held | |

- **Tooltips** after half a second of hover, and on keyboard focus. They give the name and the shortcut: "Next (Ctrl+Right)".
- **Screen-reader names:** icon buttons are named for their action ("Next", not "arrow"); toggles say their state ("Shuffle, on"); sliders say their value in words ("1:23 of 4:56", "Volume 60 percent").
- **Cards and track rows are list items, not buttons.** Enter opens or plays them, screen readers open them through their action, and Space stays play/pause on them. Checked in the Slint spike 2026-12-24: as list items the AT-SPI check still passes 10/10 and screen readers get a "click" action; with focus on a card, Space toggles play and pause without opening the album, and Enter opens it.
- **Confirmation dialogs:** the button names the action ("Delete playlist" and "Cancel", never "OK"). Focus starts on the safe button; Enter presses the focused button, Escape cancels. Why: a quick Enter must never delete something. They block the window until answered, and focus then returns to what opened them.
- **Window title:** "Take On Me - a-ha - Calando" while playing, otherwise "Calando". The taskbar and screen readers then show what is playing.

### Window frame

**Top bar**

- **Back and Forward:** named "Back" and "Forward", tooltips show Alt+Left and Alt+Right. Disabled when there is no history that way. No history dropdown.
- **Search field:** placeholder "Search your library...", with a `/` hint at the right while empty. Once text is typed, a "Clear search" button replaces the hint. Screen reader: "Search your library, edit text".
- **Menu `[=]`** ("Main menu", F10): Settings (Ctrl+Comma), Sleep timer (with its choices), Keyboard shortcuts (`?`), Quit (Ctrl+Q); each item shows its key on the right. No Help item: with no help pages, the shortcut list is the help.

**Sidebar**

- **Current page:** bold text and a 3 px accent bar on the left; screen reader: "Library, current page".
- **Problems** reads "Problems, 12".
- **Keys:** Up and Down move, Enter opens, Right and Left open and close a playlist folder. The menu key opens a playlist's menu: Play, Add to queue, Rename (F2), Move to folder, Export as .m3u, Delete (the same menu as the playlist page's `[...]`).
- **Deleting a playlist asks first:** "Delete playlist Road trip? 42 tracks. Your music files are not touched." Why: the track order is lost and there is no undo.
- **Dragging tracks onto a playlist** gives it an accent outline and the hint "Add to Road trip". Keyboard users use "Add to playlist" in the track menu.
- **Long sidebar:** the playlist tree scrolls; Home, Library and Problems stay at the top.
- **Shrunk to icons:** Home, Library and Problems as icons with tooltips; one Playlists icon opens the tree as a popup, since a tree cannot shrink to icons.

**Status strip**

- **In the F6 cycle while shown**, so the "show" link is reachable by keyboard.
- **Progress bar** reads "Scanning, 4,210 of 20,000 files" when focus reaches it. The changing number is not announced: it would be noise.
- **Messages** such as "Skipped broken.mp3" stay 10 seconds or until closed with their `[x]`; hovering pauses the countdown.

**Side panel**

- **Tabs** Queue and Now playing: the open tab in bold with an accent underline. Ctrl+Page Up/Down switch.
- **`[x]`** is named "Close side panel", tooltip shows F9.
- **Narrow window:** the panel slides over the main area, and Escape also closes it there. Why: in that mode it covers the page like a menu, so Escape fits the "cancel the temporary thing" rule. Escape closes it only while focus is in the panel; on the page Escape keeps its own meaning, such as clearing the search, and F9 closes the panel from anywhere (owner's choice, 2026-12-27). Known gap: focus on the page can rest on an item under the panel.
- The contents follow with sections 6 and 7.

**Bottom bar**

- **Track info:** the art and album name open the album, the artist opens the artist page. A cut-off title shows the full text in a tooltip. Screen reader: one group, "Now playing: Take On Me by a-ha, from Best of the 80s", holding the links "Go to album Best of the 80s" and "Go to artist a-ha". With nothing playing: "Nothing playing" in muted text.
- **Order:** Shuffle, Previous, Play/Pause, Next, Repeat, so Play stands in the middle over the seek bar (owner's choice, 2026-12-28).
- **Previous, Play/Pause, Next:** the play icon turns into pause and its name changes with it. All three are disabled with an empty queue. With nothing playing but tracks waiting in the queue, Play starts them (owner's choice, 2026-12-28). Next is disabled at the end of the queue with repeat off.
- **Shuffle:** on shows the accent colour and a small dot underneath; "Shuffle, on".
- **Repeat:** a click cycles Off, All, One; One adds a "1" badge to the icon. A button rather than a toggle because it has three states: "Repeat: all".
- **Seek bar:** a click jumps there; hover shows the time under the mouse. While dragging, the time label follows and the jump happens on release. Why: seeking on every pixel of a drag stutters. Keys: Left and Right 5 s, Home and End to start and end. Screen reader: "1:23 of 4:56". The mouse wheel does not seek, so scrolling past it never jumps in a song.
- **Now playing and Queue buttons** open the panel on their tab and look pressed while it is open; clicking the open tab's button closes the panel.
- **EQ** and **sleep countdown:** section 13.
- **Volume:** the speaker icon mutes and is then named "Unmute". The slider moves 5 % per arrow key, and the mouse wheel over it changes the volume. "Volume 60 percent".

**Checked in Slint 1.19 (look checks, 2026-12-24)**, in the throwaway spike (e0e3b9f), software renderer, driven over AT-SPI:

- **Tooltip:** Slint has a ready-made one (`Tooltip`, shown after 0.5 s); it takes our own content, so it uses the popup background, line and small font from the theme. Seen on Back ("Back (Alt+Left)") and on the cut-off bottom-bar title.
- **Announcements without a focus change:** a status text marked as a live region sends an announcement event each time it changes ("Skipped broken.mp3"); focus stays where it was. Seen as AT-SPI events and heard through Orca (owner's check).
- **Landmarks:** Top bar, Sidebar, Main area and Player show as named landmarks. The side panel and status strip use the same roles.
- **Focus outline only after a key press:** one shared flag, set by any key press (caught before the focused item gets it) and cleared by any click.
- **Mouse side buttons:** buttons 8 and 9 go back and forward over the sidebar, the top bar, the grid and an album's track list. Sent as simulated X11 button events (XTest) and confirmed with the owner's real mouse.
- **System font:** Slint uses DejaVu Sans, the system default (`fc-match`), and loads its files.
- **Font family from the theme:** `family` set to "DejaVu Serif" changes the whole window at startup. Changing it without a restart was not tried; themes apply after a restart anyway.

All of these work in Slint 1.19 with no workaround. The existing AT-SPI check still passes 10/10. On paper Slint 1.19 has the landmark roles (banner, main, complementary, content info); not yet tried with a screen reader.

**Found in step 4.3 (2026-12-26):** AT-SPI's "grab focus" request (used by some screen-reader commands and by test tools) always moves focus to the window's first focusable item in Slint 1.19, whatever item is asked for. Focus moved by keys and clicks is reported correctly. The UI check therefore moves focus with F6 and Tab. Revisit when Slint is upgraded.

### Library (section 2)

**Album grid**

- **Card hover:** hover background and a round Play button on the art, as on the Home tiles. Its key is Shift+Enter: play the album without opening it.
- **Keys:** arrows move in both directions; Home and End to the first and last card; Page Up and Down a screen at a time. Enter opens, the menu key opens the card menu.
- **Card menu** (also right-click): Play, Shuffle, Add to queue, Add to playlist, Go to artist, Album info.
- **Playing album:** a small speaker mark on its art; screen readers add "playing".
- **Screen reader:** "Abbey Road, The Beatles, 1969".
- **Tabs** Albums, Artists, Tracks: Left and Right switch when the tab bar has focus, Ctrl+Page Up/Down from anywhere in the main area. Each tab keeps its own scroll position and focus.
- **Sort:** Artist (A-Z), Album (A-Z), Year (newest first), Recently added (newest first); no reverse switch. Kept per tab. Screen reader: "Sort by: Artist".
- **Artist order** uses the artist sort tag when the file has one, otherwise a leading "The" is ignored, so The Beatles sorts under B. Why: what every music shop and player does.
- **Artists tab:** the same card behaviour; Enter opens the artist page, the hover Play plays the artist as the artist page's Play does. Screen reader: "Miles Davis, 12 albums".
- **Tracks tab:** no Sort dropdown. A click on a column header sorts by it, a second click reverses; the order shows as a triangle, not only colour ("Title, sorted ascending"). Enter or double-click plays the track and goes on through the list in its current order; the queue shows "Next from: Tracks".

**Album page**

- **Play** starts at track 1 and plays the whole album in order, then the library (section 6). While this album is playing it turns into Pause, and its name changes with it. A track of it that plays from another list, such as the library, does not count: Play then starts the album.
- **Shuffle** turns shuffle on and starts playing. Spotify's model, known to people switching.
- **Add to queue** adds the whole album to the start of "Next in queue"; the status strip confirms "Added 32 tracks to queue" (10-second message).
- **Track rows:** on hover the number turns into a play icon. One click selects, double-click or Enter plays. Artist names in rows link to the artist page; "Various artists" is plain text.
- **Missing file:** the row is in muted text, marked "file missing" and cannot be played, as in playlists.
- **Screen reader, track row:** "2, Don't You (Forget About Me), Simple Minds, 4 minutes 23, playing".
- **Disc headers** cannot take focus; screen readers read them as text.
- **Tab order:** the artist link, Play, Shuffle, Add to queue, `[...]`, then the track list as one stop. Start item: Play.
- **Album info and Track info:** a small dialog that blocks the page until closed; Close button and Escape, focus returns to what opened it. A "Copy path" button next to the file path, for pasting into Picard.
- **Long album title:** wraps to two lines, then "...", full text on hover.

### Home (section 3)

- **Home does not change while it is on screen.** It refreshes when opened. Why: every play reorders Recently played and the quick tiles; live updates would move cards under the mouse or focus, and a click landing on the wrong album is worse than slightly old information.
- **Only the library changes it while open:** after a rescan or a change to the playlists, what is gone goes, the rest keeps its order, and new albums wait at the end of Recently added until Home is next opened.
- **Coming Back** refreshes Home too. Focus goes to the same album, playlist or track as before, wherever it is now.

**Quick tiles**

- **As cards:** list items; Enter opens, Shift+Enter plays without opening; the hover Play button sits at the right end of the tile.
- **Keys:** arrows move through the 2 x 3 block; one Tab stop.
- **Menu:** album tiles get the album card menu; playlist tiles the sidebar's playlist menu (Play, Rename, Export as .m3u, Delete).
- **Playing tile:** the speaker mark; screen readers add "playing".
- **Screen reader:** "Abbey Road, album, The Beatles" or "Road trip, playlist, 42 tracks". The type is read because albums and playlists sit side by side.

**Card rows** (Recently played, Recently added, Most played albums)

- **Keys:** Left and Right within a row; Up and Down to the nearest card in the row above or below; Tab to the next row.
- **Row names:** each row is a list named after its heading ("Recently played, list"). Slint has no heading role, so the list name does that job.
- **Show all** opens a page of its own: Recently played, Recently added, Most played albums (with the row's time span). Back returns to Home where you were. Why not the Library sorted by Recently added: it would change the sort chosen there, which is kept per tab.
- **Time span dropdown:** "Most played albums, time span: This month". The choice is kept with the app state in the database.

**Most played tracks**

- **Rows** behave like album track rows; the number is the rank. Enter or double-click plays and goes on down the list; the queue shows "Next from: Most played tracks".
- **Screen reader:** "1, So What, Miles Davis, 9 minutes 22".
- **Show all** opens the top 50 for the chosen time span.

**Empty states**

- **Empty library:** "Add a music folder" opens the folder picker directly, as on first start; the choice is saved to the config.
- **Music but no plays:** only Recently added shows, and its first card is the start item instead of a quick tile.

### Artist page (section 4)

**Play and Shuffle**

- **Play** keeps the pass 1 order (top tracks, then the rest shuffled). It turns shuffle off and empties "Next in queue", as Play on an album does (section 6). While this artist is playing it turns into Pause.
- **Shuffle** turns shuffle on and plays everything shuffled, as on albums.
- **Albums in order:** Space or a click flips it (switches keep Space). Screen reader: "Albums in order, off". Tooltip: "Play goes album by album, in the order shown".
- **In-order Play follows the chosen album sort.** Sorted Oldest, it goes oldest first. Why: "matching the album list" then holds for every sort.
- **`[...]` menu:** Add to queue (all tracks, in Play order), Add to playlist.

**Header**

- The photo is decoration; screen readers skip it.
- **Screen reader:** "Miles Davis, artist, 12 albums, 148 tracks".
- **Long names** wrap to two lines.

**Top tracks**

- **Rows** behave like album track rows, with the album name as a link; the row's menu has "Go to album" for the keyboard. Enter plays that track and goes on as Play would; the queue shows "Next from: Miles Davis".
- **No plays in the time span** shows "No plays this month" and keeps the time span; an artist never played has no Top tracks part.
- **The order does not change while the page is on screen.** Plays are counted again when it is opened, as on Home and for the same reason.
- **Show 10** becomes "Show 5" once open; focus stays on it. Screen reader: "Show 10 top tracks".
- **Time span:** one choice for all artist pages, separate from Home's, kept with the app state. Why: per artist it would be tedious and easy to forget.

**Album sections** (Albums, Singles and EPs, Appears on)

- **Cards** follow the Library card rules.
- **Each section is a list named after its heading** ("Singles and EPs, list"), one Tab stop. Arrows move both ways inside it; at its top or bottom edge, Up and Down carry on into the section above or below, as on Home.
- **Sort:** Newest, Oldest, A-Z. One choice for all artist pages.
- **Appears on** cards show the album's own artist underneath (often "Various artists").
- An artist who only appears on others' albums shows only "Appears on"; Play plays their tracks from those albums.

**Tab order:** Play, Shuffle, Albums in order, `[...]`, time span, top tracks, Show 10, album sort, then each album section. Start item: Play.

### Search results (section 5)

**Back and forward**

- **One history entry per search**, updated while typing, not one per letter. Why: Back would otherwise step through "d", "da", "dav".
- **Opening a result** adds a normal history entry; Back returns to the results with the same text, tab, scroll position and focus.
- **Leaving the results page** (Back, or the sidebar) clears the search field, so the field always matches the page. Forward brings the search back with its text.
- **Escape** clears the search and returns to the previous page wherever focus is on the results page; an open menu takes the Escape first.

**Typing and keys**

- **Focus stays in the field** while results update.
- **Enter in the field moves into the results, like Down; it never plays.** Why: Enter to "finish" a search must not start music by accident.
- **Down** goes to the first result (the top result on All); Up from there returns to the field.

**Results**

- **Top result:** a list item; Enter opens, Shift+Enter plays. Screen reader: "Top result: Miles Davis, artist".
- **Track rows:** Enter plays the track and goes on through the other track results; the queue shows "Next from: Search results".
- **Sections** (Artists, Albums, Playlists) are lists named after their heading, with the arrow rules of Home and the artist page.
- **Why it matched:** the matching part is bold. An untagged file found by its file name shows the file name underneath in muted text.
- **Heading:** "Results for "davis", 42 results", read when focus enters the results.

**Tabs**

- Each tab shows its count: "Tracks 23"; screen reader "Tracks, 23 results".
- **Tabs with no results are disabled, not hidden**, so the tab bar does not jump while typing.
- The chosen tab stays while the search text changes.

**Recent searches**

- A list under the empty field when it gets focus ("Recent searches, list"). Down moves into it, Enter runs a search, Delete removes one, "Clear" removes all, Escape closes the list.

### Queue panel (section 6)

**Structure and keys**

- **One scrolling column:** "Next in queue" and "Next from" scroll together under their headings, as in the wireframe; the Now playing row stays above them. Why one list and not two: Slint's list makes only the rows on screen (a "Next from" can hold the whole library), and two such lists cannot share one scroll; two separate scroll boxes looked wrong (owner's choice, 2026-12-27).
- **Tab order:** History button, Now playing row, the queue list (one stop), Clear. Down from the last hand-added track goes on into "Next from" over its heading (the edge rule of Home).
- **Screen reader:** one list, "Queue"; the headings "Next in queue" and "Next from: Best of the 80s" with "148 tracks" are read as text; each row names its part, "So What, Miles Davis, next in queue, 1 of 2", since the list holds both.
- **Now playing row:** Enter or a click opens the album, as in the bottom bar.

**Jumping to a track** (Enter or double-click)

- **In "Next in queue"** the hand-added tracks above it are skipped, as in "Next from"; the ones below it stay. Why: jumping down a list means "play from here" (owner's choice, 2026-12-27).
- **In "Next from"** the tracks above it are skipped; hand-added tracks still play next.

**Editing**

- **Hover** shows a remove `[x]` ("Remove So What from queue"); Delete does the same. Focus then moves to the next row, or the previous one at the end.
- **Dragging** shows a 2 px accent line where the track will land.
- **Alt+Up and Alt+Down:** focus stays on the moved track and its new position is read ("3 of 5"). Alt+Up on the first "Next from" track moves it to the end of "Next in queue", making it hand-added: the keyboard version of dragging it across.
- **Removing from "Next from"** drops it from this play-through only; the album or playlist is unchanged.
- **Clear** has no confirmation and no undo. Why: it removes only hand-added tracks, which are easy to add again.

**History**

- The History button is a toggle: "Show history, off". It is there once something has played.
- A track joins the history once it is over, so the one playing is never in both places. Skipped tracks (less than half and less than 4 minutes heard) do not join.
- Showing it brings the last three played tracks into view, newest just above Now playing; the older ones are above them. All of it is the one scrolling column; Now playing stays at the top once scrolled past.
- Up and Down go from the played tracks over the Now playing row into the queue. A row reads "So What, Miles Davis, played, 50 of 50". Delete and Alt+Up/Down do nothing there.
- History rows are muted. Enter plays that track now; the queue then carries on where it was.

**Live updates**

- The queue updates live, unlike Home. Focus stays on the same track as the list changes; if that track starts playing and leaves the list, focus moves to the Now playing row.
- The panel does not scroll by itself while focus or the mouse is in it; otherwise Now playing stays at the top.

**Empty queue:** "Nothing in the queue. Play an album, or press q on any track."

### Now playing view (section 7)

- **Big art:** a click opens the album, as the bottom bar art does. Skipped by Tab and screen readers, since the album link does the same job. It fills the panel width (288 px); how much art stays in memory is item 8 of pass 2.
- **Title, artist, album:** artist and album are links, the title is plain text. Long titles wrap up to three lines, then "...". Screen reader: one group, "Now playing: Take On Me by a-ha, from Best of the 80s, 1998", holding "Go to artist a-ha" and "Go to album Best of the 80s".
- **Next up:** the track is a list item; Enter jumps to it, as in the queue ("Next up: So What, Miles Davis"). "Show queue" switches to the Queue tab. Next up is the track Next goes to: under Repeat All the list's first track after its last, under Repeat One the next track, not the one repeating (Next goes on there too).
- **Track change:** the view updates and focus stays on the same link, now for the new track.
- **Nothing playing:** the note-icon tile and "Nothing playing" in muted text.
- **Lyrics:** nothing in v1; the space is only kept free.
- **Tab order:** artist, album, Next up, Show queue. Slint 1.19 has no link role, so "Go to artist" and "Go to album" are buttons that look like links.

### Playlists and folders (section 8)

**Playlist page**

- **Play, Shuffle, `[...]`** as on the album page. The menu: Add to queue, Rename, Move to folder, Export as .m3u, Delete.
- **No sorting by column.** The user's order is the point of a playlist; sorting is for the Tracks tab.
- **Column menu:** right-click on the header row, or the menu key on it. One option for now: "Date added".
- **Rows** behave like album track rows; `#` is the position in the playlist.

**Missing files**

- The row still takes focus, unlike a disabled item, so it can be moved or removed.
- Enter opens Track info with the last known path, the clue for finding the file.
- Screen reader: "3, Old song, file missing".

**Editing**

- **Delete removes without asking.** The status strip shows "Removed Take On Me from Road trip" with Undo for 10 seconds; only the last removal can be undone. Why Undo here and not in the queue: a playlist is kept, and a stray Delete in a long list may go unnoticed for a long time.
- **Reordering** as in the queue: a drop line when dragging; Alt+Up/Down read the new position.
- **Rename (F2):** the name in the header becomes editable in place. Enter saves, Escape cancels; an empty name is refused and the old name stays.
- **New playlist (Ctrl+N):** created in the folder that has focus in the sidebar or whose page has it, or at the top level; its page opens with the name in rename mode. Empty page: "This playlist is empty. Choose "Add songs" to fill it, or drag songs onto it in the sidebar."
- **Add songs (2027-01-01):** a button beside Play and Shuffle opens a window over the page with its own search field, which has focus. Songs show while typing (title, artist, album, time); Down or Enter goes from the field to the first one, Up from it goes back. Enter or a click on a song adds it to the end and the window stays open for the next; the song is marked "Added" and the status strip says "Added Take On Me to Road trip". Songs the playlist held before say "In playlist"; choosing any song it holds asks as under Duplicates. Escape or Done closes it, focus back on the button. Why not the search page: Enter plays there, and the same key must not sometimes add. Songs only: an album goes in through its own menu.
- **"Add to playlist" submenu:** "New playlist..." first, then the playlists, with each folder's name as a heading over its playlists. Why not sub-lists: a flat list needs fewer keys. The list opens in the menu's place. The status strip confirms "Added to Road trip".
- **Duplicates:** one track: "Already in Road trip. Add anyway?" with Skip (focused) and Add anyway. An album with some duplicates: "3 of 12 tracks are already in Road trip" with Skip duplicates (focused) and Add all.

**Folders**

- **Folder page:** header "FOLDER, Work, 3 playlists" ("1 folder, 3 playlists" when it holds folders too). Play plays its playlists one after another; Shuffle shuffles all their tracks together. Subfolders first as cards with a folder icon, then playlist cards, all with the card rules. F2 on a card opens its page with the name editable, as in the sidebar.
- **Move to folder** in the playlist menu is the keyboard version of dragging into a folder.
- **Deleting a folder never deletes playlists:** they move up one level, so there is no confirmation.
- **Sidebar:** "Work, folder, expanded, 3 playlists". Dragging onto a folder highlights it; between items shows the drop line.

### Library problems view (section 9)

**Filter tabs**

- Counts are read: "Failed, 3 problems". Tabs with no problems are disabled, as in search.
- "show" in the status strip opens the view on the Failed tab, with focus on its first row. The strip counts failed files that are not ignored, or it would never go away.
- With "Show ignored" on, the tabs and headings count ignored problems too; the sidebar never does.
- When a tab's last problem goes, the view shows All.

**Rows**

- **Sorted by file path within each group**, so one album's problems sit together. Why: fixing in Picard goes album by album.
- **Groups on All** are lists named after their heading ("Failed to read, 3, list"); arrows cross from group to group.
- **Failed rows** keep the `!` icon as well as the red colour.
- **Screen reader:** "broken.mp3, Not a valid audio file, in ~/Music/Misc".
- **Enter or double-click opens the row menu.** Rows have no single obvious action, and Enter must not launch the file manager by accident.
- **Duplicate rows** list every copy's path, one per line; Open containing folder and Copy path ask which copy.
- **Missing rows** add "Go to playlist" and "Remove from playlist" to the menu.

**Ignore**

- The row goes away and focus moves to the next row. No Undo: "Show ignored" brings it back.
- "Show ignored" is a switch at the top right. Ignored rows then show muted, marked "Ignored", with "Stop ignoring" in their menu.

**Live updates**

- The view updates live, unlike Home: a row disappearing once its file is fixed is the point.
- Focus stays on the same row, or moves to the next if its row goes away.
- Problems found during a scan are added at the end of their group, so visible rows do not shift.
- The sidebar count updates with the list.

### First start (section 10)

- The normal frame shows, with the welcome in the main area; Home and Library show their empty states.
- **Start item:** "Use ~/Music", or "Add a folder..." without `~/Music`. The welcome text is that button's screen-reader description, read with it.
- **The folder picker** is the system's, with the desktop's keys and screen-reader support.
- **After choosing,** the Library opens and the scan starts. Focus goes to the Albums tab, not the first card. Why: during the first scan cards keep arriving and moving.

### Settings page (section 13)

- **Start item: Add folder.** Why: starting focus on a Remove button invites accidents.
- **Tab order:** Add folder, Rescan now, the folders' Remove buttons, Volume levelling, Theme, Open config file, Open themes folder, Keyboard shortcuts.
- **Remove buttons** are named "Remove ~/Music". Afterwards focus moves to the next Remove button, or to Add folder when none is left; the status strip confirms "Removed ~/Music from the library".
- **Rescan now** shows "Scanning..." and is disabled while a scan runs.
- **Folder already covered** (inside `~/Music`, say): "Already in the library through ~/Music"; nothing is added. **Folder that cannot be read:** "Calando cannot read this folder"; nothing is added.
- **Volume levelling** applies at once. Screen reader: "Volume levelling, Album".
- **Theme:** after a change, the "applies after a restart" note is also the dropdown's screen-reader description.

### Shortcut list (`?`)

- A dialog that blocks the window until closed, grouped as Playback, Pages, Lists and playlists, App. Rows read "Play or pause, Space".
- **It shows the user's current keys** from `config.toml`, not the defaults, so it stays true after a change.
- Focus starts on the list; Escape closes.

### EQ popup (section 13)

- **Start item:** the On switch. **Tab order:** On, Preset, the 10 sliders, Reset to flat.
- **Slider keys:** Up and Down 1 dB, Page Up and Down 6 dB, Home and End +12 and -12.
- **Screen reader:** "31 hertz, plus 3 decibels".
- **Moving a slider** switches the preset to Custom; "Reset to flat" switches it to Flat.
- **Sliders work while the EQ is off**, to prepare a setting. Why not disabled: that would also take them out of the Tab order.
- **Escape** closes; focus returns to the EQ button.

### Sleep timer (section 13)

- **Ctrl+T and the menu open the same list.** The current choice carries a check ("30 minutes, selected"); while a timer runs, "23 minutes left" shows at the top.
- **The countdown shows minutes only:** "Sleep 23 min", then "under 1 min". Why: a per-second countdown redraws the window every second, and CPU while playing is already over the 2 % target.
- **Countdown chip:** a button "Sleep timer, 23 minutes left" that opens the same list.
- **Play during the 10-second fade** cancels the timer and restores the volume.

## 15. Config and theme warnings

Pass 2, item 6, decided 2026-12-24. Step 7 decided what happens with bad values (warning, default used, app starts); this is where the warnings show.

**What is reported** (checked at startup; changes apply after a restart)

- A bad value, with the default used instead.
- In `[keys]`: an unknown key name, or one key given to two actions.
- **An unknown setting name**, such as `volum_levelling`. Why: a silently ignored typo looks like a setting that does not work.
- A theme named in the config that does not exist (Dark is used), and bad values inside a theme file.
- A syntax error that breaks the whole file: line and column, and every setting uses its default.

**Calando never writes a config file it could not read.** If `config.toml` has a syntax error, a change on the settings page is refused with "config.toml has an error on line 12. Fix it first, then restart." Why: writing it back would replace the hand-edited file with defaults.

**Where they show**

1. **Status strip:** "config.toml: 2 problems (show)" or "Theme nord: 1 problem (show)". It stays until closed, not 10 seconds; reachable with F6.
2. **"show" opens the settings page,** which then has a warning box at the top: one line per problem in plain words, with the line number and what was used instead ("Line 12: "Ctrl+Shit+N" is not a key name, so new_folder keeps Ctrl+Shift+N."), an "Open config file" button and "Changes apply after a restart." Why not the Problems view: that is about music files; config problems belong with the settings.
3. **Error output:** the same lines as `file:line:column: message`, seen when Calando is started from a terminal and kept in the system log.

**Nothing pops up at startup**, as with playback errors.

## 16. Album art memory and thumbnail cache

Pass 2, item 8, decided 2026-12-24. In the Slint spike art cost about 55 MB (75 MB with art, 19 MB without), and every card decoded its 600 px original again when it came on screen. The ideal for the whole app is about 50 MB; the UI takes 19 MB and the engine 6 MB, so art gets about 15-20 MB.

**In memory: a fixed budget**

- Only thumbnails stay in memory: the cards and rows on screen and those near them.
- Budget: 16 MB of thumbnails, about 160 at 160 px. A full-screen grid at 1920 x 1080 shows about 50, so scrolling back a little stays instant. When the budget is full, the thumbnail shown longest ago is dropped first. Why: memory stays flat on a 20,000-track library however far you scroll.
- Big art (album header 220 px, Now playing 280 px) is decoded from the original when needed; at most two are kept, about 0.5 MB.
- Lists (40 px) and the bottom bar (56 px) scale down the 160 px thumbnail: one thumbnail per album, not three.

**On disk: thumbnail cache**

- 160 px thumbnails are saved as small JPEGs (about 10 KB) in `~/.cache/calando/art/`; about 17 MB for 1,700 albums. Why: decoding a small thumbnail is far faster than the original, so scrolling stays smooth and cheap on CPU.
- **Never stale:** each file is named after a hash of the art itself (a short code computed from the image bytes). The library database records which hash each album uses, and the scanner updates it when a file changes. New art gives a new hash, so an old thumbnail can never show. Albums with identical art share one file.
- With HiDPI scaling, thumbnails are made at 160 px times the scale factor. The size is part of the file name, so changing the scale builds a new set.
- Cleanup: after each scan, thumbnails no album uses are deleted. No size setting and no "clear cache" button; deleting the folder by hand is always safe.
- Not the shared freedesktop folder (`~/.cache/thumbnails`): it identifies thumbnails by file path, and embedded art is not a file of its own.

**While art loads**

- Thumbnails load in the background, never on the UI thread, so scrolling never waits for them.
- Until one arrives, the tile is a plain muted square with no icon, so "still loading" looks different from "no art" (the note-icon tile). Cards that scroll off screen before loading are skipped.

**Checked in the build phase (not verified yet)**

- 288 cards at 160 px should take about 30 MB, but the spike measured about 55 MB; cause not known (possibly leftovers from decoding 600 px originals each time).
- Whether Slint frees an image's memory when it is dropped.
- Both go into a memory test on the 20,000-track library: art stays within its 16 MB budget after scrolling the whole grid.
