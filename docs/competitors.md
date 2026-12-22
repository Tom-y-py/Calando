# Calando: competitor review

Status: first pass, 2026-12-22. Desk research only (reviews, forums, issue trackers, project docs). Nothing here was tested hands-on yet. Most sources are blogs and user comments, so treat single complaints as hints, not facts.

## The apps in one line each

| App | Type | Known for | Main complaint |
|---|---|---|---|
| Strawberry | Desktop (Qt) | Best library manager for people who curate their own files; audio quality | Dated look; very slow or stuck scans on big libraries |
| Quod Libet | Desktop (GTK) | Handles tens of thousands of songs; powerful search syntax | Not simple at first |
| Tauon Music Box | Desktop | Good looks plus many features; ratings stored outside tags; smart playlists | Interface feels crowded to some |
| fooyin | Desktop (Qt) | foobar2000-style: build your own layout with a drag-and-drop editor | Default layout called "a dog's dinner" |
| DeaDBeeF | Desktop | Light, fast, foobar-like, plays everything | Library view is off by default; album art gaps |
| Rhythmbox, Lollypop, Elisa | Desktop (GNOME/KDE) | Simple, preinstalled | Wrong or missing album art, slow on big libraries |
| Amberol | Desktop (GNOME) | Plays music, nothing else | No library at all |
| cmus | Terminal | Tiny, fast, keyboard only | Bare |
| mpd + ncmpcpp / rmpc | Terminal | A background music daemon with many front-ends; rmpc (Rust) shows album art in Kitty | More setup |
| Navidrome + Feishin | Self-hosted server + client | Spotify-like streaming from your own server; works with many phone apps | Strict about tags; compilations need correct tags |
| Plexamp | Self-hosted, closed source | Polish, true gapless, "sonic" similar-song features | Closed, account-based; paid lyrics |
| foobar2000, MusicBee | Windows (reference) | The standards everyone compares to: foobar for customising, MusicBee for "just works" | foobar is hard to learn |

## What users love (take this)

1. **Library that copes with messy files.** The most common praise is "it reads my music properly". Lollypop got praised in a GNOME Music bug only because it read the tags correctly.
2. **Speed on large libraries.** Quod Libet and cmus are loved for staying fast with tens of thousands of songs.
3. **Strong search.** Quod Libet's query syntax (`artist=..., year>2000`, negation, regex) is a reason people stay.
4. **Smart playlists.** Tauon and fooyin have rule-based playlists ("all jazz from the 60s I rated 4+") that update themselves.
5. **Ratings and play counts kept outside the files.** Tauon stores ratings in its own database, not in tags.
6. **A clean default, customising as a bonus.** Tauon and Plexamp are praised for looks out of the box. fooyin and foobar are praised for customising but criticised for their defaults.
7. **Sound quality.** Gapless playback and direct output come up in Plexamp and Strawberry praise. Strawberry also measures loudness (EBU R128) to level volume.
8. **Engine and interface split.** mpd's daemon plus front-ends model is why it has many clients, including phone apps.

## What users complain about (avoid this)

1. **Album art problems.** Rhythmbox shows wrong art, ignores embedded art, or ignores `cover.jpg`. Caused by art caches that go stale.
2. **Slow or stuck library scans.** Strawberry: 26,000 files took hours where Clementine took 10 minutes; scans stuck at 99%; it scans every file, not only audio.
3. **Compilations and multiple artists.** Navidrome and Plex threads are full of "Various Artists" albums split into many albums, or songs under the wrong artist.
4. **Crowded or ugly defaults.** Tauon "turgid", fooyin "dog's dinner".
5. **Useful features hidden.** DeaDBeeF's library view is off by default.
6. **Multi-track files.** DeaDBeeF plays a whole album rip (one FLAC plus a CUE sheet) as one track.
7. **What Spotify leavers miss:** discovery (new releases from artists they like, "more like this"), instant album art, consistent artist names.

## What this suggests for Calando

Proposals only. Nothing is decided until we discuss.

### A. Change the first version

1. **Treat messy files as the main problem.** Your files are not tidy, and that is the top complaint everywhere.
   - Handle album artist, compilation flag and multiple artists from day one.
   - Album art order: embedded art, then `cover.jpg` / `folder.jpg` in the album folder. No hidden cache that goes stale, or one that updates when the file changes.
   - A "library problems" view: files with no album, no artist, no art, duplicate tracks. Still read-only; it tells you what to fix in Picard.
2. **Scanning rules.** Only read audio files. Rescan only changed files. Never freeze the window. Show progress and name any file that fails. Set a target, for example "20,000 files in a few minutes, rescan in seconds".
3. **Volume levelling (ReplayGain).** Missing from our scope. Without it, volume jumps between albums. Reading ReplayGain tags is cheap; computing it can come later.
4. **Ratings, likes and play counts in Calando's database, not in files.** Fits our "tags read-only" decision. Needs a simple export so this data is never lost.
5. **A good default look first, theming second.** Confirms the current plan: colour and font themes now, full layout later.

### B. Add to "Later"

6. **Advanced search syntax** like Quod Libet, while plain typing still works.
7. **Smart playlists**, built on that same search syntax, so they cost little extra.
8. **Private rediscovery** from local stats: "albums you haven't played in a year", "most played this month". Gives some of Spotify's discovery feel with no online service.
9. **CUE sheet support** if your collection has whole-album rips.

### C. Simpler paths to consider

10. **Calando's core as a background service, like mpd.** Music keeps playing when the window closes, and the desktop and terminal front-ends control the same queue. It is also the first step to a server. The trade-off is a bit more design work up front.
11. **Use mpd as the engine instead of writing our own.** It would remove the audio engine work and give phone apps for free. Against it: Calando would depend on mpd's library model, which is limited for ratings, similar-song playback and messy-tag handling. Worth deciding on purpose, not by default.
12. **For the phone and server step, don't build a streaming server.** Run Navidrome on the headless notebook and use an existing phone app, or let Calando speak the Subsonic protocol (the standard API that Navidrome and many apps use). Much less work than building our own.

## How to finish this review

- Hands-on test: install 2–3 players (suggested: Strawberry, Quod Libet, fooyin or Tauon), point them at a copy of your real messy library, and note what breaks. That is the test that matters for Calando.
- Then update `docs/exploration.md` with what we decide.

## Sources

- [LWN: local music players (2026)](https://lwn.net/Articles/1069368/)
- [LinuxLinks: best free open source music players](https://linuxlinks.com/best-free-open-source-music-players/)
- [Strawberry forum: slow scan of large library](https://forum.strawberrymusicplayer.org/post/272)
- [Strawberry forum: Subsonic scan hangs at 99%](https://forum.strawberrymusicplayer.org/post/868)
- [AlternativeTo: Tauon Music Box](https://alternativeto.net/software/tauon-music-box/about)
- [LinuxLinks: Tauon Music Box review](https://www.linuxlinks.com/tauon-music-box-excellent-desktop-music-player-bass-audio-library/)
- [fooyin on GitHub](https://www.github.com/ludouzi/fooyin)
- [UbuntuHandbook: fooyin 0.14.0 layout editing](https://ubuntuhandbook.org/index.php/2026/10/fooyin-0-14-0-released-with-drag-and-drop-layout-editing/)
- [LinuxLinks: fooyin comments](https://www.linuxlinks.com/fooyin-best-open-source-music-player/)
- [Quod Libet man page: search syntax](https://man.archlinux.org/man/quodlibet.1)
- [Dedoimedo: Quod Libet review](https://www.dedoimedo.com/computers/quod-libet-review.html)
- [OMG Ubuntu: Amberol](https://www.omgubuntu.co.uk/2022/06/amberol-music-player-adds-search-background-mode-and-memory-improvements?noamp=mobile)
- [AlternativeTo: DeaDBeeF](https://alternativeto.net/software/deadbeef/about)
- [OMG Ubuntu: DeaDBeeF 1.10](https://www.omgubuntu.co.uk/2025/04/deadbeef-1-10-release-brings-new-features?noamp=mobile)
- [GNOME GitLab: Lollypop lagging with huge archive](https://gitlab.gnome.org/World/lollypop/-/issues/692)
- [GNOME Bugzilla: Rhythmbox ignores embedded art](https://bugzilla.gnome.org/show_bug.cgi?id=677855)
- [Launchpad: Rhythmbox wrong album art](https://bugs.launchpad.net/bugs/1295925)
- [GNOME GitLab: GNOME Music cannot read music](https://gitlab.gnome.org/GNOME/gnome-music/issues/99)
- [LinuxLinks: rmpc](https://www.linuxlinks.com/rmpc-modern-terminal-based-mpd-client/)
- [Navidrome tagging guidelines](https://www.navidrome.org/docs/usage/library/tagging)
- [Navidrome issue 211: artists table](https://www.github.com/navidrome/navidrome/issues/211)
- [Plex forum: showing the love for Plexamp](https://forums.plex.tv/t/showing-the-love-for-plexamp/799642)
- [Plex forum: Plex / Plexamp experiences](https://forums.plex.tv/t/plex-plexamp-some-experiences/805245.md)
- [gHacks: MusicBee review](https://www.ghacks.net/2015/04/21/musicbee-review-the-ultimate-music-player/?amp)
- [Leaving Spotify for self-hosted audio](https://blog.dmcc.io/journal/spotify-to-self-hosted/)
- [Lemmy: Quitting Spotify for Navidrome](https://deddit.petersanchez.com/g/selfhosted@lemmy.world/p/SbMxy12rGph332xGCV-Quitting-Spotify-for-Navidrome)
