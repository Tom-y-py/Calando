# Calando: config and theme format

Step 7 of Phase 2. Decided by the owner on 2026-12-24.

## Decisions

| Topic | Decision | Why |
|---|---|---|
| Format | TOML for settings, themes and key bindings | Comments, real numbers, lists and sections; the common format for Linux tools written in Rust; one well-known library. Compared below. |
| Files | `~/.config/calando/config.toml` (settings, music folders, theme name, `[keys]`); `~/.config/calando/themes/*.toml` (user themes) | One file for settings, one per theme. |
| Built-in themes | Dark and light are built into the program | Calando starts even with every file missing. |
| Partial themes | A theme names a `base` (a built-in theme) and lists only the values it changes | Old themes keep working when new values are added. |
| App writes the config | With `toml_edit`, which keeps the user's comments and layout | Choices made in the app (such as the first music folder) are saved without wiping hand edits. |
| Bad values | Warning, the default value is used, the app still starts. Sizes are kept within limits | A broken or downloaded theme cannot make the app unusable. Values-only themes cannot run code. |
| Applying changes | Restart for now; live reload later | Live reload is cheap in Slint but is extra work now. |
| Playlists | Stored in the database; `.m3u` import and export on request | `.m3u` holds only file paths: it breaks when files move and cannot hold the folder tree or playlist order. The database can follow a renamed track. |
| Unreadable config | Calando never writes a config file it could not read; a settings change is refused until the syntax error is fixed. Unknown setting names give a warning | Writing back a file that failed to parse would replace the user's hand edits with defaults. A silently ignored typo looks like a broken setting. Decided 2026-12-24 (design pass 2, `docs/design.md` section 15). |
| App state | Volume, window size, last tab and scroll position are kept in the database with the queue, not in `config.toml` | They change all the time; writing them to `config.toml` would rewrite the hand-edited file constantly and could clash with edits made in a text editor. `config.toml` changes only when the user changes a setting. Decided 2026-12-24 (design pass 2). |

Libraries to add when building: `toml`, `toml_edit`, `serde`.

## Format comparison

| | TOML | Spike `key = value` | JSON |
|---|---|---|---|
| Comments | Yes (`#`) | Yes, our own rule | No |
| Types | Strings, numbers, true/false, lists, dates | Text only; we turn it into numbers or colours ourselves | Strings, numbers, true/false, lists, objects |
| Sections | `[colors]`, `[keys]` | None (only prefixes like `font_`) | Nested objects |
| Lists | `["Alt+Left", "Escape"]` | Our own rule (spaces) | `["Alt+Left", "Escape"]` |
| Errors | Line and column, from the library | Whatever we write | Line and column, from the library |
| Hand editing | Easy; strict quoting of strings | Easiest; no quotes | Error-prone: quotes everywhere, no trailing commas, no comments |
| Library | `toml` and `toml_edit` | None; we write and test a parser | `serde_json` |
| Editing while keeping comments | `toml_edit` | Our own code | Not applicable (no comments) |
| Known to users | Cargo, Alacritty, Helix, many Linux tools | No standard; each app's own rules | Everywhere, but rarely for hand-edited Linux settings |

## Windows

TOML is plain text and the libraries run on Windows. Points to handle when the Windows version comes:

- Folder: `%APPDATA%\calando\` instead of `~/.config/calando/`.
- Backslashes in paths: `"C:\Music"` is an error in TOML (the backslash starts an escape). Users must write `'C:\Music'` (single quotes, taken as is) or `"C:/Music"`. The error message should say so.
- Windows line endings (CRLF) are allowed by TOML.
- Files saved by Notepad may start with a byte order mark. Not checked whether `toml` accepts it; Calando can strip it before parsing.

## Theme file keys

Decided 2026-12-24 (design pass 2, item 9). Values and their uses: `docs/design.md` section 11. A theme file in `~/.config/calando/themes/` needs only `base`; every other key is optional and comes from the base theme when left out. The example shows the dark values.

```toml
base = "dark"            # "dark" or "light"

[colors]                 # "#RRGGBB", or "#RRGGBBAA" with transparency
background          = "#121214"
background_raised   = "#1B1B1F"
background_hover    = "#26262B"
background_selected = "#313138"
background_popup    = "#232328"
text                = "#ECECEF"
text_muted          = "#A6A6B0"
text_faint          = "#74747E"
text_on_accent      = "#121214"
accent              = "#A98BFA"
error               = "#FF7A7A"
warning             = "#E8B44A"
line                = "#34343B"
control_edge        = "#70707A"
dim                 = "#00000080"

[fonts]                  # sizes in px at 100% scaling
family   = ""            # empty = system font
small    = 12
body     = 14
subtitle = 16
section  = 20
page     = 28
header   = 36

[spacing]
steps        = [4, 8, 12, 16, 24, 32, 48]   # 7 numbers, each bigger than the last
radius_small = 4         # buttons, fields
radius_large = 8         # cards, art
focus_width  = 2
focus_gap    = 2

[sizes]
art_list        = 40
art_bar         = 56
art_card        = 160    # also the disk thumbnail size (design.md section 16)
art_header      = 220
art_now_playing = 280
row             = 56
row_compact     = 36
icon            = 20
icon_small      = 16
button          = 32
button_play     = 40
top_bar         = 48
status_strip    = 28
bottom_bar      = 80
sidebar         = 240
sidebar_icons   = 64
side_panel      = 320
```

- **Limits:** every size, font size and spacing value must lie between half and double its default. A value outside that, or a malformed colour, gives a warning (design.md section 15) and the default is used. Why: one simple rule, and no theme can make the app unusable.
- **Not theme values:** window size, minimum window size and the 1000 px point where the sidebar shrinks. They are layout; layout theming is later.
- **Not verified:** that Slint can change the font family at runtime from a theme value (its window has a `default-font-family` property, not yet tried). On the look-check list.
