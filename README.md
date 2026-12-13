<p align="center">
  <img src="docs/readme/cover.png" alt="PeekMD for Windows and macOS: a 1 GiB log opens as fast as a note. A 571-byte note is on screen 219 ms after launch, a 1 GiB log 227 ms" width="100%">
</p>

<p align="center">
  A Markdown and text editor for Windows and now macOS, written in Rust and drawn on the GPU.<br>
  It opens a 1 GiB log as quickly as a one-line note, and the whole app is one 11 MiB file.
</p>

<div align="center">

| 218 ms | 1 GiB | 11.2 MiB | 0 |
|:---:|:---:|:---:|:---:|
| launch to file on screen (median, Windows) | logs open memory-mapped | one portable exe | telemetry calls |

[![Release](https://img.shields.io/github/v/release/Poissac9/peekmd?labelColor=232326&color=ff6a1a)](https://github.com/Poissac9/peekmd/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Poissac9/peekmd/total?labelColor=232326&color=ff6a1a)](https://github.com/Poissac9/peekmd/releases)
[![Windows 10 and 11, x64](https://img.shields.io/badge/Windows_10_%7C_11-x64-3d3d44?labelColor=232326)](#install)
[![macOS 11 and later, Apple silicon and Intel, beta](https://img.shields.io/badge/macOS_11+-Apple_silicon_and_Intel_(beta)-3d3d44?labelColor=232326)](#install)
[![License](https://img.shields.io/badge/license-MIT-ff6a1a?labelColor=232326)](LICENSE)

[![Download for Windows](https://img.shields.io/badge/Download_for_Windows-FF6A1A?style=for-the-badge&logo=windows11&logoColor=white)](https://github.com/Poissac9/peekmd/releases/latest/download/peekmd.exe)
[![Download for macOS (beta)](https://img.shields.io/badge/Download_for_macOS_(beta)-232326?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/Poissac9/peekmd/releases/latest/download/PeekMD.dmg)

[![Buy Me a Coffee](https://img.shields.io/badge/Buy%20me%20a%20coffee-berlyoge-ffdd00?style=flat-square&logo=buymeacoffee&logoColor=black&labelColor=232326)](https://buymeacoffee.com/berlyoge)

</div>

> [!NOTE]
> PeekMD isn't code-signed yet. On Windows, SmartScreen shows "Windows protected your PC" the
> first time: click **More info**, then **Run anyway**. On macOS, the first open is blocked:
> open **System Settings → Privacy & Security** and click **Open Anyway** next to PeekMD.
> Every release is built by [GitHub Actions](.github/workflows/release.yml) from the tagged
> source.

|  |  |  |
|---|---|---|
| **No browser inside.** Markdown is parsed in Rust and laid out by PeekMD itself. There's no WebView, Electron or Chromium. | **Big files stay cheap.** Files of 64 MiB and up are memory-mapped and only the lines on screen are decoded. A 1 GiB log uses about 150 MB of private memory. | **It remembers.** Each file reopens with its own view, zoom, split, word wrap, scroll position and selected text. |

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/readme/light.png">
  <img src="docs/readme/viewer.png" alt="The PeekMD viewer showing a Markdown document with a callout, a task list, a table and highlighted Rust code">
</picture>

## How fast

<img src="docs/readme/speed.png" alt="Chart: from a 571-byte note to a 1 GiB log, 1.88 million times the bytes, the time until the file is on screen goes from 219.4 ms to 227.0 ms. The first frame is ready at about 88 ms" width="100%">

File size barely moves the number: a 1 GiB log is on screen 7.6 ms after a 571-byte note. The
window holds itself back until the first frames are composed, so you never see an empty or
half-drawn window; the first frame itself is ready at about 88 ms. All numbers are medians of 9 cold starts on one laptop (Core Ultra 9 275HX,
Windows 11).

<details>
<summary>Every measurement</summary>

`python tools/bench.py target\release\peekmd.exe <data> --runs 9 --typing 0 --cold-only`,
release build of 0.2.0, 11,781,632 bytes:

| File | First frame, median | Min–max | On screen, median | Min–max | File load | Peak working set |
|---|---:|---:|---:|---:|---:|---:|
| (no file) | 83.6 ms | 76.3–136.4 | 214.6 ms | 200.4–260.2 | – | 106.7 MB |
| 1k.log | 84.4 ms | 77.9–89.8 | 217.9 ms | 201.1–233.8 | 0.2 ms | 108.7 MB |
| sample.md | 88.0 ms | 72.9–113.2 | 219.4 ms | 203.4–238.8 | 0.1 ms | 112.4 MB |
| big.md (4.6 MB) | 84.5 ms | 72.6–220.7 | 225.2 ms | 199.7–353.6 | 8.4 ms | 282.1 MB |
| 10m.log | 84.9 ms | 77.7–111.7 | 223.2 ms | 209.3–249.3 | 16.2 ms | 141.6 MB |
| 100m.log (mmap) | 78.9 ms | 75.4–89.1 | 217.0 ms | 201.0–234.1 | 0.7 ms | 213.9 MB |
| 1g.log (mmap) | 90.0 ms | 71.3–100.3 | 227.0 ms | 207.5–231.8 | 0.7 ms | 509.7 MB |

"On screen" is the moment the window stops being cloaked, recorded by PeekMD itself. Method,
keystroke latency, memory over time and the Notepad comparison are in
[BENCHMARKS.md](BENCHMARKS.md).

</details>

## What it does

### Write Markdown without memorising it

The toolbar next to undo and redo has bold, italic, strikethrough, code, links, headings,
lists, tasks, quotes, code blocks, tables, images, GitHub callouts, collapsible sections and
clear formatting. Every button has a shortcut, shown when you hover it. Each command is one
undo step and toggles: press Ctrl+B on bold text and it's plain again.

Smaller things that save typing:

- Select a word and type `*`, `` ` ``, `~`, `_`, `[`, `(` or `"`: the word gets wrapped instead of replaced.
- Paste a link over selected words and they become `[words](link)`.
- Enter continues a list, a numbered list or a task list. Enter on an empty item ends it.
- Right-click in the editor for the same commands as two rows of icons.

<img src="docs/readme/split.png" alt="Split view: Markdown source with the formatting toolbar on the left, the rendered page on the right, with a callout, a task list, a table and a code block matched between the two sides" width="100%">

### Paste from anywhere

In a Markdown file, Ctrl+V converts what you copied:

- Formatted text from a browser, Word or Google Docs becomes Markdown. Links keep their address
  (relative ones are resolved against the page they came from), and headings, bold and italic,
  lists, tables and code blocks with their language come along.
- A screenshot or a copied image is saved as a PNG in an `assets` folder next to the document
  and inserted as `![](assets/image-….png)`.
- Files copied in Explorer or Finder are linked. Images from another folder are copied into
  `assets` first.

Ctrl+Shift+V (Cmd+Option+Shift+V on a Mac) pastes plain text, and both are in the right-click
menu.

<img src="docs/readme/paste.png" alt="Copying a section of a web page with a link, a list and a table, and pasting it into handbook.md as Markdown with the full link addresses" width="100%">

### Open a link as a document

Ctrl+Shift+O takes a web address and opens it as a new Markdown tab:

- X posts and long-form X Articles, through the public [FxTwitter](https://github.com/FxEmbed/FxEmbed) API: text, images, video posters, quoted posts, embedded posts and code blocks.
- GitHub: a file link opens the raw file, a repository link opens its README, gists work too.
- Raw `.md` and `.txt` files anywhere on the web.
- Any other page, reduced to its readable part with [dom_smoothie](https://github.com/niklak/dom_smoothie) and converted with [htmd](https://github.com/letmutex/htmd).

The tab stays unsaved until you press Ctrl+S, and Save suggests a file name from the title.

<p>
  <img src="docs/readme/open-url.png" alt="The Open from URL bar with an X post link typed in" width="49%">
  <img src="docs/readme/webpage.png" alt="The Rust 1.83.0 release post opened from its URL as Markdown" width="49%">
</p>

The page shown is the Rust 1.83.0 announcement from blog.rust-lang.org (MIT / Apache-2.0).

### Open the files other editors give up on

Files of 64 MiB or more are memory-mapped. The first screen appears at once while a
background thread counts the lines, and from 512 MiB up the view is read-only. Shift+F
follows a growing log like `tail -f`. Go to line works anywhere in the file.

<img src="docs/readme/bigfile.png" alt="A 1 GiB log open in PeekMD: 9,881,239 lines, opened in 75 ms, 1.00 GB mapped" width="100%">

### Everything else

- Viewer: GFM tables, task lists you can tick, footnotes, `> [!NOTE]` callouts, code highlighting, local and web images, heading anchors, a floating outline on the right edge, text selection and copy, Zen mode (F11).
- Editor: grouped undo, find and replace with regex on a worker thread, go to line, tabs, crash recovery every 3 s, optional autosave, encodings and line endings kept byte for byte.
- Untitled tabs are named after their first line (up to 60 characters) instead of "Untitled".
- Rename a file with F2. Rename `notes.txt` to `notes.md` and the viewer opens.
- Middle-click autoscroll, the way Windows apps do it: click the wheel and move the mouse, or hold the wheel and drag. Any click or key stops it.
- Auto-update. PeekMD checks GitHub Releases 30 s after it starts and then every 2 hours. It downloads a new version in the background, then asks you to restart. Your tabs come back.

<p align="center">
  <img src="docs/readme/update.png" alt="The update notice: Important update, PeekMD 0.3.0, with Restart and Later buttons" width="460">
</p>

## Install

### Windows

Download [`peekmd.exe`](https://github.com/Poissac9/peekmd/releases/latest/download/peekmd.exe)
and run it from anywhere; it needs no installer and no admin rights. Settings go to
`%APPDATA%\PeekMD`, the session and caches to `%LOCALAPPDATA%\PeekMD`.

On first run a Quick setup card offers to make PeekMD the app for `.md` and `.txt` files, add
"Open with PeekMD" to Explorer, keep it running in the background (files then open in about
25 ms) and start it with Windows. Every switch can be turned off again from the same card
(the wand at the bottom left).

Windows 10 or 11, x64.

### macOS (beta)

<img src="docs/readme/macos.png" alt="PeekMD on macOS: split view of the tour file, with the Mac menu bar and window buttons" width="100%">

Download [`PeekMD.dmg`](https://github.com/Poissac9/peekmd/releases/latest/download/PeekMD.dmg),
open it and drag PeekMD to Applications. One app runs natively on Apple silicon and Intel Macs
with macOS 11 or later. Settings, session and caches live in
`~/Library/Application Support/PeekMD`. To open Markdown files with a double-click, select a
`.md` file in Finder, choose **Get Info → Open with → PeekMD → Change All**.

Every shortcut in this README uses Cmd where it says Ctrl, Option for word jumps, and Cmd+Arrow
for line and document ends. Find and replace is Cmd+Option+F. The Mac version is new: the
Explorer and start-with-Windows switches have no Mac counterpart yet, and start-up speed
hasn't been measured on a Mac.

## Keys

| Keys | Action |
|---|---|
| Ctrl+O, Ctrl+S, Ctrl+Shift+S | Open, save, save as |
| Ctrl+Shift+O | Open a link or X post |
| F2 | Rename the file |
| Ctrl+N, Ctrl+W, Ctrl+Tab | New tab, close tab, next tab |
| Ctrl+E | Cycle viewer, editor and split |
| Ctrl+F, Ctrl+H, F3 | Find, replace, next match |
| Ctrl+G | Go to line |
| Ctrl+Shift+P or F1 | Command palette |
| F11 | Zen mode |
| Ctrl+wheel, Ctrl+= / Ctrl+- / Ctrl+0 | Zoom (per file) |
| Middle click | Autoscroll |

In the Markdown editor:

| Keys | Format |
|---|---|
| Ctrl+B, Ctrl+I, Ctrl+Shift+X, Ctrl+\` | Bold, italic, strikethrough, inline code |
| Ctrl+K, Ctrl+Shift+I | Link (uses the link on the clipboard), image |
| Ctrl+Alt+1 … 6, Ctrl+Alt+0 | Heading 1–6, normal text |
| Ctrl+Shift+8, 7, 9, Q | Bulleted, numbered, task list, quote |
| Ctrl+Alt+C, Ctrl+Alt+M, Ctrl+Alt+T, Ctrl+Alt+- | Code block, math block, table, divider |
| Ctrl+\\ | Clear formatting |

Ctrl+B toggles the sidebar everywhere except the Markdown editor, where it means bold.

## Settings

`Ctrl+,` opens `%APPDATA%\PeekMD\settings.toml`. Saving it applies the change at once.

```toml
theme = "system"            # "system" | "dark" | "light"
font_family = "Cascadia Mono"
font_size = 15.0
word_wrap = true
line_numbers = false
tab_size = 4
insert_spaces = true
markdown_view = "preview"   # "editor" | "split" | "preview"
sync_scroll = true
sidebar = false
large_file_mb = 64          # memory-map files this size or bigger
recovery_interval_secs = 3
autosave_secs = 0           # 0 = off
restore_session = true
stay_resident = false       # keep the process alive after the last window closes
single_instance = true
remote_images = true        # show web images linked from Markdown
auto_update = true          # check GitHub Releases for a new version
```

## Privacy

PeekMD sends no telemetry and has no account. It goes online in three cases, and
[PRIVACY.md](PRIVACY.md) lists exactly what each request contains:

1. Web images in a Markdown file you open (`remote_images = false` stops it).
2. The update check against `api.github.com` (`auto_update = false` stops it).
3. A link you open with Ctrl+Shift+O. X links go through `api.fxtwitter.com`.

## Build

On Windows: Rust stable with the MSVC toolchain, and Visual Studio 2022 Build Tools with the
Windows SDK (GPUI compiles its shaders with the SDK's `fxc.exe`).

```powershell
cargo build --release -p peekmd-app          # target\release\peekmd.exe
cargo build --profile fast -p peekmd-app     # no LTO, for quick rebuilds
cargo test --workspace --exclude gpui
```

If the linker complains about long paths, set `$env:CARGO_TARGET_DIR = "C:\t"` first.

On macOS: Rust stable and Xcode (GPUI compiles its Metal shaders with `xcrun metal`).
`packaging/macos/bundle.sh` builds a universal `PeekMD.app` and packs it into
`dist/PeekMD.dmg`. The same script runs on GitHub Actions and in [`codemagic.yaml`](codemagic.yaml).

## Under the hood

```
crates/peekmd-core   document model, memory mapping, encodings, search, undo, highlighter,
                     Markdown formatting commands (no UI)
crates/peekmd-md     Markdown to blocks, outline, block diff (no UI)
crates/peekmd-web    links to Markdown: X posts and Articles, web pages, GitHub; release check
crates/peekmd-win    Windows integration (named pipe, Explorer, downloads); stand-ins elsewhere
crates/peekmd-app    the GPUI application; macos.rs has the Mac menu bar and Finder opens
packaging/macos      Info.plist and the app bundle script
vendor/gpui          Zed's GPUI 0.2.2 with start-up patches (vendor/gpui/PEEKMD_PATCHES.md)
```

The UI runs on [GPUI](https://www.gpui.rs/), the framework behind the Zed editor, with
DirectX 11 and DirectComposition on Windows and Metal on macOS. Markdown is parsed by
[pulldown-cmark](https://github.com/pulldown-cmark/pulldown-cmark), text is held in a
[ropey](https://github.com/cessen/ropey) rope, and large files are read through `memmap2`.
Why each piece was picked, and what was tried and dropped, is in [STACK.md](STACK.md).

## Status

PeekMD is young. It's used daily on Windows 11 by its author, but it has had little testing
on other machines yet, and the macOS version is a beta. Bugs and ideas go in
[Issues](https://github.com/Poissac9/peekmd/issues); see [CONTRIBUTING.md](CONTRIBUTING.md)
for pull requests.

Not there yet: spell check, a WYSIWYG mode that edits the rendered page directly, a Linux
build, and signed and notarized Mac releases.

## Support

If PeekMD saves you time, you can [buy me a coffee](https://buymeacoffee.com/berlyoge).

## License

MIT, see [LICENSE](LICENSE). The vendored GPUI is Apache-2.0 (Zed Industries).
