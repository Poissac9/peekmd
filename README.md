# PeekMD

A fast Markdown and text viewer/editor for Windows, written in Rust.

- **Fast startup.** The first frame with the file appears in about 90 ms from process start.
  If PeekMD is already running, a new file appears in about 25 ms.
- **Large files.** Files of 64 MiB or more are memory-mapped and open in under 1 ms of
  load time, including 1 GiB logs. Only the visible lines are decoded and drawn.
- **Native Markdown preview.** No browser engine. Split view or toggle, synced scroll, an
  outline, and a Zen mode.
- **Portable.** A single exe of about 8.7 MiB, no telemetry, MIT licensed. The only network
  use is downloading images that a Markdown file links on the web (`remote_images = false`
  turns it off).

Measured numbers and method are in [BENCHMARKS.md](BENCHMARKS.md). Design decisions and
rejected alternatives are in [STACK.md](STACK.md).

## First run

PeekMD opens maximized with only the text: no line numbers, no sidebar, no address row or
toolbar. Markdown files open in the viewer, full window. The eye, code and split buttons in
the title bar switch between viewer, source and both side by side, and the last choice is
kept. The ⌘ button at the top left opens the command palette (also Ctrl+Shift+P or F1); Esc
or a click outside closes it. The chevron in the title bar shows the address row and toolbar; Ctrl+B shows the
sidebar; line numbers are in the palette and Settings. Whatever you open or turn on is
remembered: tabs, layout (sidebar, view, Zen, toolbar), window position and size,
word wrap, line numbers and synced scroll. Each file keeps its own view (viewer, split or
editor), its own split divider position, word wrap, sidebar, zoom and its place (caret and scroll, in
the editor and the viewer), so it reopens exactly as you left it and changing one file
leaves the others as they were. Drag the split divider to resize; double-click it for half
and half. The whole title bar drags the window, like other Windows apps.

**Quick setup** is a dialog that appears once, on first run. Esc, the X button or a click
outside closes it. The wand button at the bottom left of the status bar (or "Quick setup" in
the palette) opens it again. Each switch does one thing and can be turned off again:

| Switch | What it does |
|---|---|
| Open Markdown and text files in PeekMD | registers PeekMD and opens Windows' Default apps page, where you pick it (Windows doesn't let apps set this themselves) |
| "Open with PeekMD" in Explorer | right-click entry on every file (HKCU, no admin) |
| Keep running in the background | the process stays after the last window closes, so files open in about 25 ms |
| Reopen your files | session restore |
| Start with Windows | `HKCU\...\Run` entry that starts `peekmd --background` (no window) |
| Save automatically | autosave after 10 s of quiet |
| Source next to the preview | Markdown opens in split view |
| One window, many tabs | single instance |

## Features

- **Opening files:**
  - command-line arguments
  - drag and drop onto the window: a "Drop to open" card over a blurred copy of the window
  - Ctrl+O
  - Explorer "Open with" (`peekmd --register`)
  - a second launch hands its files to the running window over a named pipe
- **Editing:**
  - grouped undo/redo
  - find/replace with case, whole-word and regex options, on a worker thread
  - go to line
  - tabs; right-click a tab for New tab, Close tab, Close other tabs, Close tabs to the right
  - session restore; each file reopens in the view it was last read in (viewer, split or
    editor)
  - crash recovery of unsaved buffers every 3 s
  - optional autosave
  - encoding and line endings preserved byte for byte
- **Markdown:**
  - GFM tables, task lists (click to toggle), strikethrough, footnotes, `> [!NOTE]` callouts
  - code highlighting
  - lazy-loaded local images; click one to open it
  - clickable links and heading anchors; bare `https://` and `www.` addresses become links
  - select text with the mouse (double-click a word, triple-click a paragraph) and copy it
  - right-click menu in the viewer: Copy, Select all, Open/Copy link, Open image, Copy image
  - right-click menu in the editor: Cut, Copy, Paste, Select all, Delete, Undo, Redo
    (as a bitmap and PNG, so it pastes into Paint, Word, browsers and chat apps), Copy image
    address
  - arrow keys, Page Up/Down, Space and Home/End scroll the viewer
  - floating outline: a dash per heading on the viewer's right edge (the current section in
    the accent colour); hover it for the list of headings, click one to jump there
  - outline sidebar; the × on an Open or Recent entry closes that file (Recent forgets it)
  - Zen mode (F11)
- **Large-file mode:**
  - memory-mapped, read-only above 512 MiB
  - background line index with progress in the status bar
  - tail-follow (Shift+F, or the toolbar button) for growing logs
  - go to line anywhere in the file
- **Look and comfort:**
  - dark and light themes that follow the system setting
  - Ctrl+wheel zoom
  - per-monitor DPI
  - command palette (Ctrl+Shift+P or F1)
  - overlay scrollbars in the editor, preview and sidebar: thin until hovered, hidden 1 s
    after scrolling, a 16 px grab strip, track click jumps there and keeps dragging, search
    hits and the cursor line marked on the editor's track; always visible when Windows'
    "Always show scrollbars" is on. In split view with synced scroll there is one bar, the
    preview's, and either pane drives both
  - a panic writes `crash.log` next to the session (`%LOCALAPPDATA%\PeekMD`); nothing is sent

## Keys

| Keys | Action |
|---|---|
| Ctrl+O / Ctrl+S / Ctrl+Shift+S | Open / Save / Save as |
| Ctrl+N or Ctrl+T, Ctrl+W | New tab, close tab |
| ↑ / ↓, Page Up / Page Down, Space, Home / End (viewer) | Scroll the Markdown viewer |
| Ctrl+C, Ctrl+A (viewer) | Copy the selected text, select all |
| Ctrl+Tab, Ctrl+Shift+Tab | Next / previous tab |
| Ctrl+F, Ctrl+H, F3 / Shift+F3 | Find, replace, next / previous match |
| Ctrl+G | Go to line |
| Ctrl+E | Cycle editor / split / preview |
| Ctrl+B | Toggle sidebar |
| F11 | Zen mode |
| Ctrl+= / Ctrl+- / Ctrl+0, Ctrl+wheel | Zoom |
| Alt+Z | Toggle word wrap |
| Shift+F (large read-only file) | Tail-follow |
| F5 | Reload from disk |
| Ctrl+, | Open settings |
| Ctrl+Shift+P or F1 | Command palette |

## Settings

Settings live in `%APPDATA%\PeekMD\settings.toml`. Ctrl+, creates the file with the
defaults below and opens it. Changes apply as soon as you save the file, without a restart.

Session and recovery data live in `%LOCALAPPDATA%\PeekMD\`.

```toml
theme = "system"            # "system" | "dark" | "light"
font_family = "Cascadia Mono"
font_size = 14.0
word_wrap = true
line_numbers = true
tab_size = 4
insert_spaces = true
markdown_view = "preview"   # "editor" | "split" | "preview"
sync_scroll = true
sidebar = true
large_file_mb = 64          # memory-map files this size or bigger
recovery_interval_secs = 3
autosave_secs = 0           # 0 = off
restore_session = true
stay_resident = false       # keep the process alive after the last window closes
single_instance = true
remote_images = true        # show web images linked from Markdown (cached in %LOCALAPPDATA%\PeekMD\images)
```

Environment variables (diagnostics):

| Variable | Effect |
|---|---|
| `PEEKMD_TRACE_STARTUP=1` | Print startup phase timings to stderr |
| `PEEKMD_GPU=high-performance` | Use the discrete GPU (default: integrated, lower power) |
| `PEEKMD_NO_WARP_START=1` | Draw the first frame on the hardware GPU instead of WARP |

## Command line

```
peekmd [FILES...] [OPTIONS]
  --new-instance         don't hand files to an already running PeekMD
  --register             add PeekMD to Explorer's "Open with" (current user, no admin)
  --unregister           remove that registration
  --background           start without a window and stay resident (used by Start with Windows)
  --bench-startup        print startup timing + memory as JSON at the first frame, then exit
  --bench-typing N       inject N keystrokes with SendInput and report keystroke→frame latency
  --bench-out PATH       write bench JSON to PATH instead of stdout
  --bench-forward PATH   (warm path) forward FILES to the running instance; it writes
                         process-start→frame time to PATH
```

Windows doesn't let programs make themselves the default app. After `--register`, choose
PeekMD once in Explorer under "Open with → Choose another app → Always".

## Building

Requirements:

- **Rust**: stable toolchain, MSVC target. Built and measured with rustc 1.100.1; minimum
  supported version 1.88 (edition 2024).
- **Visual Studio 2022 Build Tools** with the "Desktop development with C++" workload: MSVC
  v143 (built with 14.44) plus a Windows 10/11 SDK. GPUI compiles its HLSL shaders with the
  SDK's `fxc.exe`, so the SDK is required.
- Runs on Windows 10 and 11, x64. Tested on Windows 11 build 26300.

```powershell
cargo build --release -p peekmd-app        # target\release\peekmd.exe (fat LTO, slow)
cargo build --profile fast -p peekmd-app   # target\fast\peekmd.exe (no LTO, quick rebuilds)
cargo test --profile fast -p peekmd-core -p peekmd-md -p peekmd-win -p peekmd-app
```

If the linker reports paths that are too long, set a short target directory first, for
example `$env:CARGO_TARGET_DIR = "C:\t"`.

GPUI 0.2.2 is vendored under `vendor/gpui` with startup patches; see
[vendor/gpui/PEEKMD_PATCHES.md](vendor/gpui/PEEKMD_PATCHES.md).

### Layout

```
crates/peekmd-core   document model, mmap, encodings, search, undo, highlighter (UI-free)
crates/peekmd-md     Markdown → block list, TOC, block diff (UI-free)
crates/peekmd-win    named-pipe single instance, HKCU registration, process timing
crates/peekmd-app    the GPUI application (binary: peekmd)
tools/peekbench      external launch→window timer for any editor
tools/bench.py       reproduces BENCHMARKS.md; tools/gen_data.py makes its input files
```

## Benchmarks

```powershell
python tools/gen_data.py bench-data
python tools/bench.py target\release\peekmd.exe bench-data --runs 9 --typing 200
target\release\peekbench.exe --title sample.md --runs 7 -- target\release\peekmd.exe bench-data\sample.md
```

## Releases

`.github/workflows/release.yml` runs the tests and the release build on `windows-latest`. It
fails if the exe is over 15 MiB, uploads the exe and a zip as artifacts, and attaches them
to the GitHub release when a `v*` tag is pushed.

## License

MIT, see [LICENSE](LICENSE). The vendored GPUI is Apache-2.0 (Zed Industries).
