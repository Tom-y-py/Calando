# Calando: how people install it

Step 8 of Phase 2. Decided by the owner on 2026-12-24.

Calando is one program that links only a few common libraries (ALSA, libopus, fontconfig, freetype; seen with `ldd` on the Slint spike). No GTK or GStreamer, so packaging is light work whatever the method.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Phase 3 (owner only) | No package. Build, copy the program to `~/.local/bin`, add a menu entry and icon under `~/.local/share` | No root needed, removed with one `rm`. Packaging only pays off once others install it. |
| First public release | Flatpak on Flathub as the main way. Source code on GitHub for technical users. A `.deb` only if people ask | One package for all distributions, with updates. The sandbox gives read-only music access and no network, so the privacy promise is enforced, and a broken or malicious music file can do less harm (`libopus` is C). |
| Windows | Decided separately when that version comes | Needs its own installer. |
| Config folder in the Flatpak | Ask for access to `~/.config/calando`, so the path is the same everywhere | Core rule 2 ("settings in `~/.config/calando/`"). |
| Music access in the Flatpak | Start with read-only access to the home folder and external drives. Test the tighter way (only `~/Music`, other folders through the system folder picker) when packaging | Any folder picked just works. Not known whether inotify works on folders granted through the picker. |
| Network | No network permission in version one | Nothing should leave the machine. Phone streaming will need it later. |

## Rules for the build plan

- Read the config folder from `XDG_CONFIG_HOME`, falling back to `~/.config`. Never hard-code the path.
- Music folders are only read, never written. Library data (such as ignored files) lives in the database.
- No network code in version one.
- The app ID (reverse web address, such as `io.github.<github-name>.Calando`) is chosen at packaging time; only the menu entry and the Flatpak need it.

## Options not chosen

- `.deb`: Debian and Ubuntu only, no updates without our own apt repository; Debian's official archive is slow for Rust programs (each library is packaged separately).
- AppImage: no updates, no sandbox, no menu entry without extra steps; some systems need a FUSE package.
- `cargo install` or `.tar.gz`: technical users only.
- Snap: mainly Ubuntu; Flatpak covers the same need more widely.

## To check when packaging (not verified)

- Whether Flathub accepts access to `~/.config/calando` and read-only home access for a music player.
- Whether inotify works on folders granted through the folder picker.
- `flatpak-builder` is not installed yet (the owner installs it).
- Whether the Freedesktop SDK has the PipeWire headers and libclang that the native PipeWire output needs to build (step 3.3).
