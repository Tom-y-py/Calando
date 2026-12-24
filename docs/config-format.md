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
