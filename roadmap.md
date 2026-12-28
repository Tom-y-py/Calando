# Calando roadmap

Details and reasons for each decision: `docs/exploration.md`.

## Phase 1: Exploration (done)
- [x] Goals, core rules, scope, main decisions
- [x] Name and license (GPL-3.0); name changed from Sotto to Calando in Phase 2

## Phase 1b: Competitor review (done)
- [x] Review current Spotify alternatives: what makes them popular, what their users complain about
  - Desktop players: Strawberry, Quod Libet, Rhythmbox, Lollypop, Elisa, Amberol, DeaDBeeF
  - Terminal players: cmus, mpd + ncmpcpp or rmpc
  - Self-hosted streaming: Navidrome, Jellyfin, Plexamp, Feishin
- [x] Update `docs/exploration.md` with what we learn (review in `docs/competitors.md`)

## Phase 2: Planning (next)
Order and reasons: `docs/exploration.md`, "Phase 2 order".
1. [ ] Check that "Calando" is free on GitHub and crates.io; add the LICENSE file and a short README; rename the folder (all done except the folder rename, which the owner does after planning)
2. [x] Decide how features get tested and measured (behaviour tests you can run yourself, memory method, test fixtures)
3. [x] Audio engine on paper: Opus in Symphonia, bit-perfect or not, pass/fail criteria, test sounds
4. [x] Audio engine spike and choice: Symphonia (`docs/engine-spike.md`)
5. [x] Design pass 1, done in the CLI: rough layout of the main screens, colour/font/spacing list (`docs/design.md`)
6. [x] Toolkit spike and choice: Slint (`docs/toolkit-spike.md`)
7. [x] Config and theme format: TOML (`docs/config-format.md`)
8. [x] Install method: local install for Phase 3, Flatpak on Flathub for the public release (`docs/install.md`)
9. [x] Design pass 2: detailed design within the chosen toolkit and theme format (`docs/design.md`, sections 1 and 11-16)
10. [x] Step-by-step build plan for the first version (`docs/build-plan.md`)

## Phase 3: First version (desktop)
Steps and order: `docs/build-plan.md`.
- [x] Milestone 0: groundwork (2026-12-25)
- [x] Milestone 1: thin version (2026-12-25). Pending: the owner's hand check on real music (done on the messy test library; no music on this machine yet)
- [x] Core: library from watched folders, tags, database (milestone 2, 2026-12-25)
- [x] Playback: lossless and compressed files, gapless (milestone 3, 2026-12-26)
- [x] Album view, search, queue, now playing (milestone 4, 2026-12-28)
- [ ] Shuffle, playlists, history, Home, artist page, problems view (milestone 5)
- [ ] Settings, theme file, key shortcuts you can change
- [ ] MPRIS (media keys, panel controls)

## Phase 4: Later
- [ ] Terminal version
- [ ] Windows version (macOS after that, if ever)
- [ ] Liked songs, lyrics, crossfade, local listening stats
- [ ] Tag-based "keep playing similar songs"
- [ ] Podcasts and audiobooks
- [ ] Full layout theming

## Someday
- Local audio analysis, plugins, phone and server streaming, Spotify playlist import

## Housekeeping
- Rename the folder to `calando` when convenient, then move the memory notes (command in the chat from 2026-12-21)
