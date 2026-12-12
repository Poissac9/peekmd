# Benchmarks

All numbers below were measured on the machine described next and come from the commands
shown with them. Nothing is estimated. Where a measurement was not made, this file says so.

## Test machine and build

| | |
|---|---|
| CPU | Intel Core Ultra 9 275HX (laptop) |
| RAM | 32 GB (31.5 GiB visible) |
| GPU | Intel Graphics (integrated; PeekMD's default) plus NVIDIA GeForce RTX 5060 Laptop GPU |
| Disk | KIOXIA BG6 1 TB NVMe |
| OS | Windows 11, build 26300 |
| Toolchain | rustc 1.100.1, MSVC 14.44 |
| Build | `cargo build --release -p peekmd-app`: fat LTO, codegen-units 1, panic=abort, strip, mimalloc |
| Inputs | `python tools/gen_data.py <dir>`: logs of exactly 1 KiB, 10 MiB, 100 MiB and 1 GiB; `sample.md` (571 B, every Markdown feature); `big.md` (4.6 MB: 144,000 blocks, 40,000 headings) |

## Binary size

| Build | Bytes | MiB |
|---|---|---|
| `peekmd.exe` 0.2.0 release, mimalloc (shipped) | 11,781,632 | 11.24 |
| `peekmd.exe` 0.1.0 release, mimalloc | 8,965,632 | 8.55 |
| `peekmd.exe` 0.1.0 release, system allocator (`--no-default-features`) | 8,906,752 | 8.49 |

0.2.0 is 2.7 MiB bigger. It adds the HTML reader and converter behind Open from URL
(`dom_smoothie`, `htmd` and their HTML parser); the size breakdown below is from 0.1.0.

The budget was 15 MiB; CI fails the release build above that. Where the bytes go is in
[cargo bloat](#cargo-bloat).

## How the times are measured

- **In-process first paint** (`--bench-startup`): from the process creation time the kernel
  records (`GetProcessTimes`) to the moment the first frame containing the file has been
  presented. This includes the OS loader, which runs before `main`.
- **External** (`tools/peekbench`): an independent process starts the editor and polls
  `EnumWindows` every 0.5 ms. It records the time until a visible top-level window whose
  title contains the file name appears. This works for any editor, so it is the method used
  for the Notepad comparison. It can't see paint, only the titled window.
- **Warm** (`--bench-forward`): PeekMD is already running. A second `peekmd.exe <file>`
  forwards the path over the named pipe and exits. The running instance loads the file and
  writes "second process's creation time → frame showing the file presented". Every run uses
  a new hard link to the same data, so each one is a real open and not a tab switch.
- **Typing** (`--bench-typing N`): after the window settles, PeekMD injects N characters with
  `SendInput`, 60 ms apart, into the open document. For each key it records `SendInput` →
  frame presented, and `WM_CHAR` handler → frame presented.
- **Memory**: `GetProcessMemoryInfo`, reporting working set, peak working set and private
  bytes.

"First run" is the first of the 9 runs in a batch. It is **not** a cold boot: the files and
the exe were already in the OS file cache. PeekMD was not measured after a reboot.

## Cold start, 0.2.0: first frame and on screen

`python tools/bench.py target\release\peekmd.exe <data> --runs 9 --typing 0 --cold-only`,
release build of 0.2.0 (11,781,632 bytes), same machine.

| File | First frame, median | Min–max | On screen, median | Min–max | File load | Peak working set |
|---|---:|---:|---:|---:|---:|---:|
| (no file) | 83.6 ms | 76.3–136.4 | 214.6 ms | 200.4–260.2 | – | 106.7 MB |
| 1k.log | 84.4 ms | 77.9–89.8 | 217.9 ms | 201.1–233.8 | 0.2 ms | 108.7 MB |
| sample.md | 88.0 ms | 72.9–113.2 | 219.4 ms | 203.4–238.8 | 0.1 ms | 112.4 MB |
| big.md (4.6 MB) | 84.5 ms | 72.6–220.7 | 225.2 ms | 199.7–353.6 | 8.4 ms | 282.1 MB |
| 10m.log | 84.9 ms | 77.7–111.7 | 223.2 ms | 209.3–249.3 | 16.2 ms | 141.6 MB |
| 100m.log (mmap) | 78.9 ms | 75.4–89.1 | 217.0 ms | 201.0–234.1 | 0.7 ms | 213.9 MB |
| 1g.log (mmap) | 90.0 ms | 71.3–100.3 | 227.0 ms | 207.5–231.8 | 0.7 ms | 509.7 MB |

- "On screen" is new in 0.2.0. Since 0.2.0 a window stays cloaked until two frames have been
  presented, the GPU has finished them and DWM has composed them (`vendor/gpui`, patch 2).
  That removed a flash of an empty or see-through window at start-up, and it costs the
  ~130 ms between the two columns. gpui calls back at the moment it uncloaks, and that time
  is the "on screen" column.
- Peak working set is now read at that moment rather than at the first frame, after the
  hardware GPU device has been created, so it's higher than in the 0.1.0 table below.
- The keystroke test was not run: it sends real key presses with `SendInput`, and the
  machine was in use. The tables below that weren't re-measured are labelled 0.1.0.

## Cold start (new process), in-process first paint, 0.1.0

`python tools/bench.py target\release\peekmd.exe <data> --runs 9 --typing 200`

| File | First run | Median | Min | Max | Document load | Peak working set at first paint |
|---|---|---|---|---|---|---|
| (no file) | 116.8 ms | **98.3 ms** | 86.8 ms | 122.6 ms | – | 54.0 MB |
| 1k.log (1 KiB) | 109.4 ms | **90.0 ms** | 77.8 ms | 113.8 ms | 0.2 ms | 55.8 MB |
| sample.md | 89.5 ms | **86.4 ms** | 83.0 ms | 107.4 ms | 0.2 ms | 56.7 MB |
| big.md (4.6 MB) | 103.4 ms | **96.7 ms** | 88.9 ms | 119.9 ms | 8.9 ms | 69.6 MB |
| 10m.log (10 MiB) | 98.1 ms | **94.2 ms** | 80.5 ms | 103.6 ms | 16.5 ms | 88.1 MB |
| 100m.log (100 MiB, mmap) | 103.6 ms | **101.3 ms** | 77.8 ms | 110.8 ms | 0.8 ms | 156.0 MB |
| 1g.log (1 GiB, mmap) | 94.6 ms | **93.5 ms** | 77.2 ms | 112.8 ms | 0.8 ms | 182.9 MB |

- "Document load" is reading and decoding the file, or mapping it, on a worker thread, in
  parallel with GPU and window setup. Files of 64 MiB or more are memory-mapped. Their first
  screen appears straight away while a background thread builds the line index.
- The ~100 ms target is met at the median. Individual runs range from 77 to 123 ms.

### Where the startup time goes

These are PeekMD's own timestamps (cumulative times are sums of medians, so approximate) from opening sample.md: 9 runs on the release build, each
column showing the median with the range in brackets. Each row is a cumulative time since
process creation.

| Phase ends | Median | Range | What happens |
|---|---|---|---|
| `main` entered | 15.4 ms | 14.6–26.6 | OS loader: maps the exe and DLLs, runs the CRT. Not PeekMD code. |
| GPUI platform ready | 49.9 ms | 46.5–78.3 | WARP D3D11 device, DirectWrite factory, DirectComposition |
| Window handle created | 73.7 ms | 65.2–98.9 | `CreateWindowExW` and swap chain |
| Window shown | 82.6 ms | 73.7–107.1 | `SetWindowPlacement` and the workspace view |
| **First frame presented** | **88.1 ms** | 79.2–101.9 | layout, text shaping of the visible lines, present |

The cumulative times are `process_start_to_main` plus the times since `main` from
`--bench-startup`. Before the patches in `vendor/gpui/PEEKMD_PATCHES.md`, DirectWrite's font
rescan (~70 ms) and the hardware GPU device (~70–90 ms) sat inside "GPUI platform ready".

## Warm start (PeekMD already running), 0.1.0

| File | Median | Min | Max |
|---|---|---|---|
| 1k.log | **21.7 ms** | 20.4 ms | 30.2 ms |
| sample.md | **25.1 ms** | 22.9 ms | 30.9 ms |
| big.md | **28.1 ms** | 25.9 ms | 34.6 ms |
| 10m.log | **33.6 ms** | 32.2 ms | 37.6 ms |
| 100m.log | **23.0 ms** | 21.2 ms | 24.8 ms |
| 1g.log | **25.0 ms** | 20.9 ms | 29.1 ms |

9 runs each. The time runs from the second process's creation to the frame showing the file
in the running window. It includes that process's loader time, which is most of it.

## Keystroke latency, 0.1.0

200 keys, release build:

| Document | SendInput → frame p50 | p95 | max | WM_CHAR → frame p50 | p95 | Peak working set |
|---|---|---|---|---|---|---|
| sample.md (split view, live preview) | **6.71 ms** | 8.63 ms | 9.60 ms | 5.46 ms | 7.49 ms | 147.4 MB |
| big.md, 4.6 MB (split view, live preview) | **7.85 ms** | 10.76 ms | 23.50 ms | 6.36 ms | 9.04 ms | 564.9 MB |
| 10m.log, 10 MiB | **7.24 ms** | 9.15 ms | 10.68 ms | 6.12 ms | 8.02 ms | 188.0 MB |

- Frames are presented with vsync, so these times include waiting for the next refresh.
- The Markdown preview re-parses on a worker thread: ~1 ms for sample.md, 80–100 ms for big.md.
  Only one parse runs per tab at a time, and the UI thread only re-measures the blocks that
  changed. Applying a new parse to the preview takes 0.16 ms on average for big.md
  (measured with the fast profile).

## Comparison with other editors (external timer), 0.1.0

`peekbench --title <file> --runs N --settle 1500 -- <editor> <file>`. PeekMD: 7 runs, Notepad:
5 runs. Peak working set is read 1.5 s after the window appears.

| File | PeekMD 0.1 (release) | Notepad 11.2609.11.0 | PeekMD peak WS | Notepad peak WS |
|---|---|---|---|---|
| 1k.log | **93.8 ms** | 275.6 ms | 136.3 MB | 159.2 MB |
| sample.md | **86.7 ms** | 280.1 ms | 157.2 MB | 165.7 MB |
| 10m.log | **87.7 ms** | 463.2 ms | 175.0 MB | 217.4 MB |
| 100m.log | **88.8 ms** | 2199.5 ms | 245.4 MB | 720.5 MB |
| 1g.log | **93.6 ms** | not run | 1169.8 MB | not run |

- **Notepad++ and VS Code are not installed** on the test machine, so they were not measured.
- Notepad was not run on the 1 GiB file.
- PeekMD's peak working set 1.5 s after launch is higher than at first paint. By then the
  hardware GPU device has replaced the WARP device used for the first frame, which costs
  about 80 MB (see [what isn't fast](#what-isnt-fast-or-small)).
- For 1g.log, the line indexer has also read the whole file through the memory map by then.
  Those pages are file-backed and count toward the working set, but they aren't private
  memory.
- Notepad sets its title before or after loading depending on the file. PeekMD sets it in
  the first frame, which already shows the file.

## Memory after load, 0.1.0

Measured 5 s after launching `peekmd.exe <file>` (process counters, 3 runs, release build). By
then the hardware GPU has replaced WARP and big files are fully indexed.

| File | Working set | Private bytes |
|---|---|---|
| sample.md | 130–131 MB | 131–132 MB |
| big.md (4.6 MB Markdown, split view) | 266–320 MB | 276–383 MB |
| 10m.log | 159–173 MB | 160–173 MB |
| 100m.log (mmap) | 229–245 MB | 140–158 MB |
| 1g.log (mmap) | 1,155–1,170 MB | 151–167 MB |

- For memory-mapped files, the working set includes the file pages the indexer has read.
  Windows can drop those at any time; they aren't committed memory.
- Private bytes stay around 150 MB even for 1 GiB.
- The background line index for 1 GiB (9,881,239 lines) finished in 388 ms and 761 ms in two
  runs (`cargo run --release -p peekmd-core --example index -- 1g.log`).

## Allocator: mimalloc vs the Windows heap

Release builds of the same commit; the only difference is `--no-default-features`.

| | mimalloc | system heap |
|---|---|---|
| Startup median, sample.md (7 runs) | **94.2 ms** | 110.0 ms |
| Startup median, 10m.log (7 runs) | **93.0 ms** | 112.4 ms |
| 10m.log load (median) | **16.45 ms** | 24.03 ms |
| big.md Markdown parse while typing (mean, 2 runs) | **83.2 / 84.6 ms** | 167.1 / 131.4 ms |
| big.md typing, SendInput → frame p50 (2 runs) | 9.19 / 13.39 ms | 10.26 / 9.56 ms |
| big.md typing p95 (2 runs) | 15.25 / 22.84 ms | 15.94 / 14.03 ms |
| big.md peak working set | 568 / 564 MB | **384 / 380 MB** |
| 10m.log peak working set at first paint | 88.1 MB | **66.8 MB** |

- mimalloc stays on. It is faster at startup, at loading and at parsing (about 1.6–2×). Typing
  latency is a wash.
- The cost is a larger peak working set: mimalloc keeps freed pages for reuse.
- In this comparison some injected keys were not recorded (n = 51–95 of 100), so its typing
  rows are noisier than the main table, which recorded n = 200 of 200.

## Before and after the main fixes

| Problem | Before | After |
|---|---|---|
| Startup: DirectWrite rescanned the font folder, and hardware D3D11 device creation blocked the first frame | in-process first paint ~160–190 ms | ~86–101 ms median |
| Markdown heading-anchor de-duplication was quadratic | big.md parse 25–30 s (3 runs) | 134–150 ms (3 runs, fast profile) |
| Each keystroke started another full parse; dropped tasks kept running | big.md typing: no parse ever finished, peak working set 3,046 MB | parses finish (80–100 ms), peak 565 MB |
| Outline sidebar computed the minimum heading level inside its row loop (16 M iterations per frame) and the preview re-measured all 144k blocks per parse | big.md typing p50 15.4 ms, p95 34.2 ms | p50 7.85 ms, p95 10.76 ms |

## cargo bloat

`cargo bloat --release -p peekmd-app --bin peekmd --crates`, built with symbols kept. Code
(`.text`) is 6.6 MiB of the 8.5 MiB file.

| Crate | .text | Note |
|---|---|---|
| gpui | 1.1 MiB | UI framework |
| std | 1.0 MiB | |
| peekmd (app) | 417 KiB | |
| usvg + resvg + tiny_skia | 580 KiB | GPUI's SVG rendering (the icons) |
| regex_automata + regex_syntax + aho_corasick | 573 KiB | find/replace regex |
| zune_jpeg, image_webp, image, exr, tiff | 684 KiB | GPUI's `image` decoders |
| taffy | 243 KiB | GPUI layout |
| rustybuzz + ttf_parser | 345 KiB | GPUI text shaping helpers |
| pulldown_cmark | 100 KiB | Markdown |
| peekmd_core | 76 KiB | |
| ropey | 72 KiB | |

The largest avoidable item is the set of image decoders GPUI pulls in through `image`.
EXR and TIFF are rarely seen in Markdown. Trimming them means changing the features of
GPUI's `image` dependency. That wasn't done, because the binary is already well under
the 15 MiB budget.

## What isn't fast (or small)

- **The OS loader before `main`.** About 15 ms median (14.6–26.6 ms), outside PeekMD's control:
  loading DLLs (d3d11, dxgi, dwrite, dcomp and the GPU driver's user-mode DLLs) and
  relocating them. It's also most of the warm-path time.
- **The hardware GPU device.** Creating it took 70–90 ms. PeekMD hides it by drawing the
  first frame on WARP and swapping devices in the background, which causes one stall of
  28–70 ms shortly after startup. Usually the user hasn't typed yet, but a keystroke in that
  window waits.
- **Memory with the hardware GPU.** The hardware device and its driver add about 80 MB to
  the working set (~55 MB at first paint on WARP, ~136–157 MB after the swap).
- **Very large Markdown.** A 4.6 MB Markdown file needs 80–100 ms per re-parse on a worker
  thread, and the preview's block list peaks at ~565 MB with mimalloc. Typing stays fast, but
  the preview lags edits by that parse time.
- **Files over 512 MiB** are read-only. Converting them to an editable rope would need
  several times the file size in RAM.
- **Line counts for huge files** need a full scan, done in the background. It took 0.4–0.8 s
  for 1 GiB, and the status bar shows progress meanwhile. Go-to-line works for any line
  once the index covers it.
- **PGO was not attempted.** The CPU-bound paths are already within one frame, and the
  startup time sits in the loader, the GPU driver and DirectWrite, which PGO doesn't touch.
