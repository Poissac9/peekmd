"""Create the benchmark inputs used by tools/bench.py and BENCHMARKS.md.

    python tools/gen_data.py <data-dir> [--no-1g]

Writes:
- 1k.log, 10m.log, 100m.log, 1g.log: synthetic server logs, exactly 1 KiB, 10 MiB,
  100 MiB and 1 GiB, cut at a byte boundary
- sample.md: a 571-byte file using every Markdown feature PeekMD renders
- big.md: sample.md plus a newline, repeated 8000 times (4,576,000 bytes; 40,000 headings
  and 144,000 blocks)

The output is deterministic (fixed seed).
"""
import os, random, sys

SAMPLE_MD = """# PeekMD sample

A **fast** Markdown viewer with *live* preview, `inline code` and [links](https://example.com).

## Task list

- [x] Open files instantly
- [ ] Synced scroll
- [ ] Tail-follow logs

## Table

| Feature | Status | Notes |
|:--------|:------:|------:|
| mmap    | done   | 64 MB+ |
| search  | done   | regex |

## Code

```rust
fn main() {
    let x = 42; // answer
    println!("hello {x}");
}
```

> [!NOTE]
> Callouts render with a colored bar.

### Lists

1. First
2. Second
   - nested bullet
   - another

---

Final paragraph with ~~strike~~ text.
"""

LEVELS = ["INFO ", "INFO ", "INFO ", "DEBUG", "WARN ", "ERROR"]
STATUS = [200, 200, 200, 201, 304, 404, 500]


def log_block(rng: random.Random, n_lines: int) -> bytes:
    out = []
    for _ in range(n_lines):
        out.append(
            f"2026-12-06T{rng.randrange(24):02}:{rng.randrange(60):02}:{rng.randrange(60):02}."
            f"{rng.randrange(1000):03}Z {rng.choice(LEVELS)} [worker-{rng.randrange(1, 9)}] "
            f"request id={rng.randrange(10**9)} path=/api/v1/items/{rng.randrange(10**5)} "
            f"status={rng.choice(STATUS)} dur={rng.randrange(1, 900)}ms\n"
        )
    return "".join(out).encode()


def write_log(path: str, size: int, block: bytes) -> None:
    with open(path, "wb") as f:
        left = size
        while left > 0:
            chunk = block[:left]
            f.write(chunk)
            left -= len(chunk)
    print(f"{path}: {os.path.getsize(path):,} bytes")


def main() -> None:
    if len(sys.argv) < 2:
        print(__doc__)
        sys.exit(2)
    d = sys.argv[1]
    os.makedirs(d, exist_ok=True)
    rng = random.Random(20261206)
    # ~1 MiB of distinct lines, repeated: realistic line lengths, fast to write
    block = log_block(rng, 10_000)
    sizes = {"1k.log": 1024, "10m.log": 10 << 20, "100m.log": 100 << 20}
    if "--no-1g" not in sys.argv:
        sizes["1g.log"] = 1 << 30
    for name, size in sizes.items():
        write_log(os.path.join(d, name), size, block)
    with open(os.path.join(d, "sample.md"), "w", newline="\n", encoding="utf-8") as f:
        f.write(SAMPLE_MD)
    with open(os.path.join(d, "big.md"), "w", newline="\n", encoding="utf-8") as f:
        f.write((SAMPLE_MD + "\n") * 8000)
    for n in ("sample.md", "big.md"):
        print(f"{os.path.join(d, n)}: {os.path.getsize(os.path.join(d, n)):,} bytes")


if __name__ == "__main__":
    main()
