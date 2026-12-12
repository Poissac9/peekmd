# Stack decisions

This file records what PeekMD uses, why, and what was rejected. Every number here was
measured on the test machine described in [BENCHMARKS.md](BENCHMARKS.md). Where a choice rests
on reasoning rather than a measurement, the text says so.

## Sources

- Reference architecture: [gelenmedya/rustyfiles](https://github.com/gelenmedya/rustyfiles).
  PeekMD copies its approach: GPUI, a split into small crates, I/O off the UI thread, `notify`
  for file watching, a fat-LTO release profile plus a `fast` iteration profile, and the
  dark "card" look.
- GPUI: [crates.io gpui 0.2.2](https://crates.io/crates/gpui/0.2.2) (Zed Industries,
  Apache-2.0), vendored at `vendor/gpui`.
- D3D11 limits (atlas sizes): [Direct3D 11 resource limits](https://learn.microsoft.com/en-us/windows/win32/direct3d11/overviews-direct3d-11-resources-limits).
- Profiling: GPUI's own startup phases, timed with `PEEKMD_TRACE_STARTUP=1` (a vendored patch).

## Crates

| Crate | Contains | UI-free | Tests |
|---|---|---|---|
| `peekmd-core` | Document model (rope or memory map), encodings, line endings, sparse line index, search/replace, grouped undo, highlighter, Markdown formatting commands | yes | 30 unit tests, including a proptest |
| `peekmd-md` | Markdown to a flat, renderer-independent block list with TOC and anchors; block diff for incremental preview updates | yes | 12 |
| `peekmd-web` | Links to Markdown: X posts and Articles (FxTwitter JSON), readable web pages (dom_smoothie + htmd), GitHub raw/README links; GitHub release parsing for the updater | yes | 11 |
| `peekmd-win` | Single instance over a named pipe, per-user "Open with" registration (HKCU), process timing, SendInput | Win32 only | 1 |
| `peekmd-app` | GPUI window: editor, native preview, workspace, settings, session/recovery, bench hooks | n/a | 1 |
| `tools/peekbench` | External launch-to-window timer for any editor | n/a | n/a |

## Decisions

### UI: GPUI (crates.io 0.2.2, vendored and patched)
- **Why:** it is the reference project's choice and draws on the GPU (DirectX 11 on Windows) with
  real text shaping through DirectWrite. A native `list()` virtualizes the preview, so only
  visible blocks are laid out. GPUI from crates.io built cleanly on Windows on the first
  attempt, well inside the 1-hour time box, so no fallback was needed.
- **Patches:** see [vendor/gpui/PEEKMD_PATCHES.md](vendor/gpui/PEEKMD_PATCHES.md). Measured
  causes of slow startup were DirectWrite rescanning the font folder (~70 ms) and hardware
  D3D11 device creation (~70–90 ms). The patches skip the rescan and draw the first frame on
  WARP (~25–30 ms) while the hardware device is created on a background thread.
- **Rejected:**
  - `gelenmedya/gpui-pre-windows`, the fork rustyfiles pins: the upstream crates.io release
    built on Windows, and vendoring a tagged release makes the patches easy to review.
  - egui and Slint: not measured. Both would mean a different text stack, and egui repaints
    the whole UI on every frame. GPUI matches the reference.
  - WebView2 for the preview: needs a second process tree and a runtime, which is not
    compatible with a 100 ms cold start.

### Text model: `ropey` for editing, `memmap2` for big files
- Files up to 64 MiB load into a rope. Edits are O(log n), and `rope.clone()` is O(1), so a
  snapshot for background parsing or saving is cheap.
- Files of 64 MiB or more are memory-mapped. A sparse line index (one checkpoint every 128
  lines) is built on a worker thread, and the view shows the start of the file immediately.
  Opening 100 MiB or 1 GiB takes under 1 ms of load time in-process. Only the visible lines
  are decoded and shaped.
- A mapped file up to 512 MiB becomes editable on the first keystroke (converted to a rope
  in the background). Above 512 MiB it stays read-only, because a rope that size would cost
  gigabytes of RAM.

### Encodings: `encoding_rs` + `chardetng`
- UTF-8, UTF-16 with a BOM, and legacy code pages are detected from the first 64 KiB.
- Saving re-encodes to the original encoding, byte-exact for untouched text.
- Line endings are never rewritten; newly typed line breaks use the file's dominant style.

### Markdown: `pulldown-cmark` (no default features) into a flat block list
- **Why:** it is CommonMark-compliant, has GFM extensions (tables, task lists, strikethrough,
  footnotes) and provides offset iterators, which give each block its source range. That
  powers synced scrolling and task-checkbox toggling.
- The preview is native GPUI elements, not HTML.
- Parsing runs on a worker thread, debounced, and only one parse runs per tab at a time.
- After each parse, a block diff runs on the worker. The UI thread re-measures only the
  changed blocks.
- **Measured:** a 4.6 MB file with 144,000 blocks parses in ~140 ms on a worker. Typing in it
  stays at p50 8.5 ms and p95 11.5 ms from SendInput to frame.
- **Rejected:**
  - Incremental re-parsing: Markdown can't be re-parsed reliably in pieces, because opening a
    code fence changes everything after it. The block diff gives the UI the same benefit.
  - `comrak` and `markdown-rs`: not benchmarked. Both build a full syntax tree before
    anything can be rendered, whereas pulldown-cmark streams events straight into the
    block list. pulldown-cmark also has the fewest dependencies of the three.
- **Limitation:** math (`$…$`) and Mermaid render as styled code blocks. A math typesetter or
  diagram engine would add megabytes and startup time.

### Syntax highlighting: a small built-in lexer
- A line-at-a-time tokenizer covers keywords, strings, comments and numbers for 29 languages
  and formats (Rust, Python, JS/TS, C/C++/C#, Go, JSON, YAML, TOML, shell, PowerShell, SQL,
  diff and others), plus log levels and timestamps. It allocates nothing and keeps one state per
  line (block comments, fences), so highlighting the visible lines is O(visible lines).
- **Rejected:**
  - `syntect`: loading its syntax set costs startup time and its binary dumps add megabytes.
  - `tree-sitter`: each grammar is a C library with a parser that can be hundreds of KB, and
    it needs a full parse of the file. That doesn't fit memory-mapped gigabyte files.

### Threads and I/O
- The UI thread only renders.
- File reading, mmap line indexing, search, Markdown parsing, saving (encode plus atomic
  write), recovery snapshots and the file watcher all run on GPUI's background executor or
  their own threads.
- Files named on the command line are prefetched on a thread started at the top of `main`,
  in parallel with GPU/DirectWrite initialisation.
- The window waits up to 250 ms for them; anything later opens as soon as it arrives.

### Single instance
- A per-user, per-session named pipe. The `single_instance` setting can turn it off, and
  `--new-instance` skips it for one launch. A second launch forwards its arguments and exits; the
  running instance opens the file in a new tab.
- **Measured warm path:** 22–42 ms from the second process's creation to the frame showing
  the file.

### File watching: `notify` 8 (no default features)
- Events are coalesced for 60 ms.
- External changes reload clean tabs, refresh memory maps (tail-follow scrolls to the new
  end), and show a notice for dirty tabs instead of overwriting them.

### Allocator: mimalloc (default feature)
- Measured against the system allocator, see BENCHMARKS.md. `--no-default-features` builds
  without it.

### Build profiles
- `release`: `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`.
- `fast`: release without LTO, 16 codegen units, incremental. Used for iteration.
- Dependencies use `default-features = false` wherever the crate allows it.

### Scrollbars: one overlay implementation (`peekmd-app/src/scrollbar.rs`)

Researched against Zed (`ui/src/components/scrollbar.rs`, `editor/src/element.rs`), VS Code
(`scrollbarState.ts`, `abstractScrollbar.ts`: minimum slider 20 px, hide after 500 ms),
gpui-component's scrollbar, and Microsoft's scroll-controls guidance (WinUI overlay strip,
"Always show scrollbars").

- **Ergonomics.** Thumb 6 px idle and 10 px when hovered or dragged, inside a fixed 16 px hit
  strip, so the target doesn't move as the thumb grows. Thumb at least 32 px long. No arrow
  buttons. Track click puts the thumb's centre under the pointer and continues as a drag;
  dragging keeps the grab offset. Moving 140 px beside the bar snaps back to where the drag
  began (Windows behaviour). Hidden 1 s after the last scroll unless hovered or dragged,
  300 ms fade; always shown when `HKCU\Control Panel\Accessibility\DynamicScrollbars` is 0.
- **Editor.** Positions are f64 line fractions, so mapping stays exact for files with
  millions of lines. The sub-line part becomes a pixel offset when wrapping is off. Search
  hits and the cursor line are ticks on the track.
- **Preview (`list()`).** Position is in pixels. Blocks of documents up to 3,000 blocks are
  all laid out once when the document loads (gpui patch 8, `measure_unmeasured`); bigger
  documents count blocks not yet laid out at the average height of those that were.
  Image blocks reserve their final box from the file header (`image::ImageReader::
  into_dimensions`, no decode), so a block doesn't grow when its image appears.
  The first version estimated position in items (top index over item count). A 520 px image
  then counted as much as a one-line paragraph: the thumb crawled past images and raced over
  text, which read as the bar freezing for half a second. Measured on the Offprint documents
  with 333 wheel notches: before, steps of 0.2 to 16.5 px with 15 backward jumps as images
  loaded; after, a constant 2.8 px (3.2 px on the second document) and none backward.
- **Split view.** With synced scroll on, the editor draws no bar; the preview's bar stands for
  both panes and flashes when the editor drives it. Sync maps fractional source lines both
  ways (block start line plus the fraction scrolled through the block), so a tall code block
  or image scrolls through instead of jumping a block at a time.
- **Sidebar.** A `ScrollHandle` div gives exact pixel geometry.
- **Cost.** A few float ops and one quad in the paint phase. Views are notified only when
  hover flips or the bar moves. One one-shot timer per scroll burst repaints for the fade,
  and animation frames are requested only while opacity is between 0 and 1. The strip's
  hitbox is `BlockMouseExceptScroll`, so the wheel over the bar still scrolls the content.

### App icon

A charcoal document sheet with a white command-key mark (⌘). `assets/peekmd-sheet.png` is the
blank sheet: the earlier GPT Image 2.6 Flare Edit icon (prompt in `tools/icon_prompt.md`) with
its bolt and glow painted out. `tools/make_cmd_source.py` draws the ⌘ on it as a signed
distance field (exact strokes, 1 px anti-aliased edge), fills it white with a faint
cool-grey shade (#FFFFFF top-left to #E4E6EA bottom-right) and adds a soft white glow, writing
`assets/peekmd-source.png`. `tools/make_icon.py` crops that to the visible pixels, centres it
on a square transparent canvas so the document fills the icon edge to edge (no tile, like the
other Windows 11 app icons), and writes `assets/peekmd.ico` (16 to 256 px, sharpened at 48 px
and below) plus a 512 px PNG.
`build.rs` embeds the `.ico` with `embed-resource` as icon resource 1, which GPUI loads for
the window and taskbar and the registry entries point to (`peekmd.exe,0`).

### Web images in Markdown: Windows' URL Moniker, cached on disk

Markdown files often link images on the web (`![](https://...)`). PeekMD downloads each one
once with `URLDownloadToFileW` (urlmon) on a background thread, two at a time. It writes them
to `%LOCALAPPDATA%\PeekMD\images\<fnv64(url)>.img`, and GPUI sniffs the format from the
bytes. Using the system downloader means Windows' proxy settings, TLS and certificate store
apply, and the exe gains no HTTP or TLS stack. When an image arrives only its block is
re-measured.

This is the only network access in the app. `remote_images = false` turns it off, and
failed downloads aren't retried while the file stays open.

A GPUI detail found here: `ListState::splice` moves the scroll anchor past anything inserted
at or before it. Loading a document into the empty list therefore opened the preview at the
end, so `splice_keep_top` puts the anchor back.

### Drop overlay: a captured, shrunk window instead of a backdrop blur

Dragging files from Explorer shows a full-window "Drop to open" card. GPUI has no backdrop
blur, so when the drag enters, a worker copies the window with
`PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` (which also captures DirectComposition
content), averages it down 16x and runs three 3x3 box passes. The small image is drawn
stretched under a 45% scrim, and linear sampling smooths it further. The card is drawn only
once the copy is ready (or failed, then a near-opaque scrim), so the copy never contains
the card. gpui's `Exited` drop event now refreshes the window so the card goes away when
the drag leaves.

### Viewer selection, menus and outline

The Markdown viewer draws text with GPUI's `StyledText`, which has no selection of its own.
Each text piece (a paragraph, heading, list item, table cell, code block) registers its
`TextLayout` while the list renders it, keyed by (block, piece). Mouse down/drag hit-tests
those layouts (`index_for_position`; patch 11 adds `TextLayout::try_bounds` so pieces that
were only measured are skipped), and the selection is painted by splitting the text runs and
giving the selected part the theme's selection background. Copy reads the text from the
parsed document, not from the screen, so a selection that runs past the visible blocks still
copies in full. Bare URLs are linked in `peekmd-md` after parsing (pulldown-cmark only links
`<...>` autolinks).

The right-click menus (`peekmd-app/src/menu.rs`) take the shape of Windows 11's text menu (a
row of icon buttons, then icon, label and shortcut rows with separators) and the command
palette's card, radii and colours. Copy image decodes the picture on a worker thread and puts
it on the clipboard twice, as `CF_DIB` (composited on white, for Paint and Office) and as the
registered `PNG` format (keeps transparency) (`peekmd-win/src/clipboard.rs`).

The floating outline is drawn by the viewer itself from the parsed heading list: dashes
while idle, the heading card while hovered. Neither state costs anything per scroll frame
beyond finding the current heading.

### Diagnostics

- `PEEKMD_TRACE_FRAMES=path` writes one line per traced event: wheel events, frames, thumb
  position and render spans. `path.gpui` gets the message loop's view: `WM_MOUSEWHEEL`
  arrivals, main-thread task batches and each frame's draw time in microseconds. With the
  variable unset each call is one `OnceLock` check.
- `PEEKMD_TEST_DROP=file` replays a drag from Explorer into the window (enter, hover, drop;
  `PEEKMD_TEST_DROP_END=exit` leaves instead), so the overlay is tested without the mouse.
- A panic appends the message and a backtrace to `%LOCALAPPDATA%\PeekMD\crash.log`.

Scroll smoothness was measured with these (posted `WM_MOUSEWHEEL`, 33 to 330 events/s, viewer,
split and code view, four documents, cold and warm image cache): no frame above 5.2 ms and no
gap between draws above 21 ms while scrolling.

## Things that were not done, and why
- **PGO: not attempted.** Cold start is dominated by the OS loader, the GPU driver,
  DirectWrite and window creation (see the BENCHMARKS.md breakdown), and PGO doesn't touch
  that code. The CPU-bound paths are already well under one frame: typing ~6–9 ms
  end-to-end, including present.
- **Setting PeekMD as the default app:** Windows 10 and 11 don't allow a program to set
  itself as the default handler; that requires a user-verified hash. `peekmd --register`
  adds PeekMD to "Open with" and the Explorer context menu under HKCU, and the user picks
  the default in Settings.
- **CR-only (classic Mac) line endings in mmap mode:** the sparse line index splits on `\n`.
  CR-only files under 64 MiB open correctly in rope mode.
- **Truncating a memory-mapped file while it is open:** Windows refuses to shrink a file
  that has a live mapping. A logger that truncates and rewrites its log will see an error
  until PeekMD closes the tab or reloads it.
- **Session restore** runs only when PeekMD starts with no file arguments. Opening a file
  should show that file only, quickly.
