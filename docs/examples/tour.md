# PeekMD tour

Open this file in PeekMD and press **Ctrl+E** (**⌘E** on a Mac) to see the source next to it. Everything below is plain Markdown that PeekMD draws itself, with no browser engine inside.

## Text

Paragraphs wrap to the window. **Bold**, *italic*, ~~strikethrough~~ and `inline code` all work, and so do links like [the PeekMD repo](https://github.com/Poissac9/peekmd) or a bare address: https://www.rust-lang.org.

> [!TIP]
> Select a word in the editor and type `*` or a backtick. The selection gets wrapped instead of replaced.

> [!WARNING]
> Files of 512 MiB or more open read-only. Below that, a large file is still editable.

## Lists and tasks

1. Open a file. PeekMD remembers the view, zoom, caret and selection for it.
2. Edit in split view. Scroll either side and the other one keeps up.
3. Close it. Next time it opens where you left it.

- [x] Middle-click autoscroll
- [x] Open from URL or X post (Ctrl+Shift+O, ⇧⌘O on a Mac)
- [ ] Spell check

Click a task box in the viewer to tick it in the file.

## Tables

| File | Size | Load time (median) |
|---|---:|---:|
| sample.md | 571 B | 0.1 ms |
| big.md | 4.6 MB | 8.4 ms |
| 10m.log | 10 MiB | 16.2 ms |
| 1g.log (memory-mapped) | 1 GiB | 0.7 ms |

## Code

```rust
fn main() {
    let path = std::env::args().nth(1).expect("a file");
    let text = std::fs::read_to_string(&path).unwrap();
    println!("{} lines", text.lines().count());
}
```

```powershell
cargo build --release -p peekmd-app
```

## Footnotes and math

PeekMD parses with pulldown-cmark[^1], so GitHub-style Markdown renders the way you expect. Inline math like $e^{i\pi} + 1 = 0$ is kept as written.

[^1]: The same parser rustdoc and mdBook use.

---

Hover the dashes on the right edge for the outline. Click a heading to jump to it.
