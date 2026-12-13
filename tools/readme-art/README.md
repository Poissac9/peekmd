# README posters

The images in `docs/readme` (cover, speed, split, paste, bigfile, viewer, light) are HTML pages
in this folder, rendered with headless Chrome:

    python tools/readme-art/render.py <captures-dir> [poster ...]

`reel.css` holds the shared look: stage colour, grain, slate labels, crop marks and type
(Segoe UI Variable, Bahnschrift, Sitka, Cascadia Code, all shipped with Windows 11).

`<captures-dir>` holds PrintWindow captures of PeekMD at 1500×900 (150 % scale), with the 12 px
side and 2 px top/bottom border trimmed, plus `icon.png` (`assets/peekmd.png`):

| File | What |
|---|---|
| `split-dark.png` | `launch-notes.md`, split view, toolbar open, dark |
| `viewer-dark.png`, `viewer-light.png` | the same file in the viewer |
| `paste-dark.png` | `handbook.md` after pasting the section shown on the left of `paste.html` |
| `bigfile-dark2.png` | the benchmark `1g.log` (`tools/gen_data.py`), after line indexing |
| `log-tex.png`, `status-left.png`, `status-right.png` | crops of `bigfile-dark2.png` |

Every number on the posters comes from BENCHMARKS.md or from PeekMD's own status bar in the
capture.
