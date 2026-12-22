# Sotto roadmap

Details and reasons for each decision: `docs/exploration.md`.

## Phase 1: Exploration (done)
- [x] Goals, core rules, scope, main decisions
- [x] Name (Sotto) and license (GPL-3.0)

## Phase 1b: Competitor review (done)
- [x] Review current Spotify alternatives: what makes them popular, what their users complain about
  - Desktop players: Strawberry, Quod Libet, Rhythmbox, Lollypop, Elisa, Amberol, DeaDBeeF
  - Terminal players: cmus, mpd + ncmpcpp or rmpc
  - Self-hosted streaming: Navidrome, Jellyfin, Plexamp, Feishin
- [x] Update `docs/exploration.md` with what we learn (review in `docs/competitors.md`)

## Phase 2: Planning (next)
- [ ] Spike: the same tiny window in 2–3 desktop toolkits, focused on user theming and memory use
- [ ] Choose the audio engine (GStreamer or Symphonia)
- [ ] Choose the config and theme file format
- [ ] Decide how features get tested (behaviour tests you can run yourself)
- [ ] Decide how people will install it (for example Flatpak or a .deb package)
- [ ] Check that "Sotto" is free on GitHub and crates.io
- [ ] Add the LICENSE file and a short README
- [ ] Step-by-step build plan for the first version

## Phase 3: First version (desktop)
- [ ] Core: library from watched folders, tags, database
- [ ] Playback: lossless and compressed files, gapless
- [ ] Album view, search, queue, shuffle, playlists
- [ ] Settings, theme file, key shortcuts you can change
- [ ] MPRIS (media keys, panel controls)

## Phase 4: Later
- [ ] Terminal version
- [ ] Liked songs, lyrics, crossfade, local listening stats
- [ ] Tag-based "keep playing similar songs"
- [ ] Podcasts and audiobooks
- [ ] Full layout theming

## Someday
- Local audio analysis, plugins, phone and server streaming, Spotify playlist import

## Housekeeping
- Rename the folder to `sotto` when convenient, then move the memory notes (command in the chat from 2026-12-21)
