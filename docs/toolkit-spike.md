# Calando: toolkit spike results

Date: 2026-12-24. Criteria and spike screen: `docs/exploration.md`, "Toolkit: paper check and criteria". iced was ruled out on paper (no AT-SPI in its current release).
Code: `spikes/toolkit/` (throwaway): `data/` shared fake library and theme reader, `gtk/`, `slint/`, `themes/`. Checks: `python3 tools/toolkit-check.py --app spike-gtk|spike-slint` (AT-SPI), `python3 tools/toolkit-measure.py --spike gtk|slint` (memory, CPU, startup). Numbers: `docs/measurements.md`, "Toolkit spike".

Setup: Debian 13, Xfce on X11, 1280 x 800 window at 100% scaling, gtk4-rs 0.11.5 on GTK 4.18.6, Slint 1.19.1 (winit backend, femtovg and software renderers, AccessKit), Rust release builds. 1,667 albums, 20,000 tracks, art as 600 px JPEGs scaled to 160 px when a card is built.

## Results

| # | Criterion | GTK | Slint |
|---|---|---|---|
| 1 | AT-SPI: open card, Back, start track, Play/Pause, read title (hard) | Pass, 10/10, only after wrapping cards and track rows in buttons (see findings) | Pass, 10/10 |
| 2 | Japanese, Arabic, long title cut with "...", full title over AT-SPI (hard) | Pass | Pass |
| 3 | Theme from a file, dark to light without rebuild (hard) | Pass | Pass |
| 4 | Memory at most 80 MB after scrolling all 20,000 tracks (hard) | **Fail**: 188 MB (GPU), 185 MB (software) | **Pass on the software renderer: 75 MB**. GPU renderer 166 MB |
| 5 | Keyboard: arrows, Tab, Enter, focus visible (hard, by hand) | Pass (owner) | Pass (owner: "smoother and better than GTK") |
| 6 | License fits GPL-3.0 (hard) | Pass (gtk4-rs MIT, GTK LGPL) | Pass (`GPL-3.0-only` option) |
| 7 | Closeness to section 11 | Close, after resetting Adwaita rules (focus outline, grid margins, slider knobs) | Close. No tabular figures: Slint's `Text` has no font-feature setting |
| 8 | User theming without code | Full styling through CSS (loading code present, `SPIKE_CSS`; not tried in the spike) | Values only: colours, fonts, sizes, spacing. Layout changes need code |
| 9 | Memory, no art (toolkit cost alone) | 79 MB (GPU) | 19 MB (software), 55 MB (GPU) |
| 10 | CPU idle with seek bar ticking / while scrolling fast | 0.4% / about 400% (GPU) | 0.6% / about 160% (software); 1.3% / 134% (GPU) |
| 11 | Windows later | Possible, but GTK and its libraries must be shipped. Not tried | Native on Windows through winit, AccessKit has a Windows adapter. Not tried |
| 12 | Startup (until window shows) / smoothness | 1.0–1.4 s / whole grid scrolled in 61–68 s (main thread fell behind) | 0.7 s GPU, 1.8 s software / 22 s, owner judged it smoother |
| 13 | AT-SPI quality | Grid as table of cells, buttons inside. Cells and rows themselves not operable | List box of buttons, clear names. Elements marked "no role" still show as `unknown`; art boxes show as empty `unknown`. Only visible to AT-SPI while the desktop accessibility flag is on (as when a screen reader runs) |
| 14 | Code / custom code | 786 lines Rust. Custom: CSS resets, buttons around cards and rows | 413 lines Rust + 825 lines `.slint`. Custom: grid built from rows, art cache and worker threads, seek and volume bar, focus ring, arrow-key focus moving |
| 15 | Packaging on Linux | 1.7 MB program, links about 70 system libraries (GTK 4 runtime) | 31 MB program (24 MB stripped), links only fontconfig, freetype and a few small libraries. Software renderer needs no GPU driver |
| 16 | Project health | Not researched beyond the paper check | Not researched beyond the paper check (1.19.1 released 2026-11-24) |

## Findings worth keeping

1. **GTK's grid keeps about 32 rows of cards alive, sized for the maximum column count.** With 32 columns allowed that was 1,024 cards with decoded art and about 400 MB. Capping it at 9 columns (enough for 1920 px) brought it to 188 MB. Worked out from counts, not from GTK's source.
2. **GTK grid cells and list rows cannot be operated over AT-SPI.** They have no action, and GTK4 does not support moving focus to them from AT-SPI. Wrapping each card and track row in a button fixed it.
3. **GTK picks up the desktop's theme and icons.** Both had to be pinned to Adwaita (`GTK_THEME`, icon theme setting), and several Adwaita rules overridden, before the section 11 look held.
4. **Album art is the biggest memory cost in both.** About 55 MB in Slint (300 thumbnails of 100 KB plus decode buffers) and about 105 MB in GTK. This is Calando's design, not the toolkit's: a disk cache of small thumbnails and dropping art for cards far off screen would cut it in either.
5. **Slint's GPU renderer costs much more memory than its software renderer**: 36 MB more without art, about 90 MB more with art (likely the thumbnails kept as GPU textures too; not verified).
6. **Slint registers with AT-SPI only while `org.a11y.Status IsEnabled` is true** (AccessKit's source). Screen readers turn it on; test runs must turn it on and off again.
7. **Screenshots need the software renderers** (`GSK_RENDERER=cairo`, `SLINT_BACKEND=winit-software`): GPU-drawn windows capture as black with `import`.

## Gaps found in the design (not toolkit limits)

- No keyboard key for Back (the design says "like a browser" but names none). Suggest Alt+Left and Alt+Right, maybe Escape on album pages.
- No starting focus on a page: in the Slint spike the arrow keys do nothing until Tab has put focus on the grid.
- Art memory needs its own design (thumbnail cache, how much art stays loaded).

## Not tested

Wayland, HiDPI scaling, Windows, a real screen reader (Orca), user CSS in GTK, and the real engine together with the UI (planned once a toolkit is chosen).

## Decision

Slint, chosen by the owner on 2026-12-24. Themes stay values-only for now (colours, fonts, sizes, spacing), decided by the owner on 2026-12-24; layout theming stays "later".

Still to do from this step: plug the real Symphonia engine into the Slint spike and measure memory once with both together (the criteria ask for it; the two share libraries, so the total may differ from 75 + 6 MB). Planned as the first task of the next session.

## Recommendation (as given)

**Slint, with the software renderer.** It is the only candidate that passes every hard rule: GTK fails the 80 MB memory rule, and even with no art at all it sits at 79 MB, leaving no room for art or the engine. Slint's toolkit cost is 19 MB, close to the 40 MB ideal with room for art and the engine, and the owner found it smoother to use. It also packages as one program and fits the Windows-later plan.

The price is more of our own code: Slint has no ready-made grid, so the grid, art loading, sliders and keyboard focus moving were written by hand, and user themes are limited to values (colours, fonts, spacing) rather than full CSS. Tabular figures for track times are missing. Whether to ship the software or the GPU renderer is open: software wins on memory, GPU may matter for HiDPI or very large windows, which were not tested.
