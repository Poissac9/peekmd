"""Reproduce the numbers in BENCHMARKS.md.

    python tools/bench.py <peekmd.exe> <data-dir> [--runs N] [--typing N]

<data-dir> must contain 1k.log, 10m.log, 100m.log, 1g.log and sample.md
(tools/gen_data.py creates them). Uses PeekMD's in-process --bench-startup /
--bench-typing hooks; see tools/peekbench for the external window-based timer.
"""
import json, os, statistics, subprocess, sys, tempfile, time

def run(exe, args, out):
    if os.path.exists(out):
        os.remove(out)
    subprocess.run([exe, *args, "--bench-out", out], check=False)
    for _ in range(100):
        if os.path.exists(out):
            break
        time.sleep(0.05)
    with open(out) as f:
        return json.load(f)

def main():
    exe, data = sys.argv[1], sys.argv[2]
    runs = int(sys.argv[sys.argv.index("--runs") + 1]) if "--runs" in sys.argv else 7
    typing = int(sys.argv[sys.argv.index("--typing") + 1]) if "--typing" in sys.argv else 100
    out = os.path.join(tempfile.gettempdir(), "peekmd-bench.json")
    print(f"exe {exe} ({os.path.getsize(exe) / 1048576:.2f} MB), {runs} runs each\n")
    print(f"{'file':<12}{'first run':>11}{'median':>9}{'min':>8}{'max':>8}{'load':>9}{'peak WS':>10}")
    for name in ["(none)", "1k.log", "sample.md", "10m.log", "100m.log", "1g.log"]:
        args = ["--bench-startup", "--new-instance"]
        if name != "(none)":
            args.append(os.path.join(data, name))
        rs = []
        for _ in range(runs):
            rs.append(run(exe, args, out))
            time.sleep(0.3)
        t = [r["first_paint_ms_since_process_start"] for r in rs]
        load = statistics.median([r.get("document_load_ms", 0.0) for r in rs])
        ws = statistics.median([r["peak_working_set_mb"] for r in rs])
        print(f"{name:<12}{t[0]:>9.1f}ms{statistics.median(t):>7.1f}ms{min(t):>6.1f}ms{max(t):>6.1f}ms{load:>7.1f}ms{ws:>8.1f}MB")
    print()
    for name in ["sample.md", "10m.log"]:
        r = run(exe, ["--bench-typing", str(typing), "--new-instance", os.path.join(data, name)], out)
        a, b = r["sendinput_to_present_ms"], r["handler_to_present_ms"]
        if a is None:
            print(f"typing {name}: no samples (window was not in the foreground?)")
            continue
        print(f"typing {name}: SendInput->present p50 {a['p50']:.2f} p95 {a['p95']:.2f} max {a['max']:.2f} ms (n={a['n']}); "
              f"WM_CHAR->present p50 {b['p50']:.2f} p95 {b['p95']:.2f} ms; peak WS {r['peak_working_set_mb']:.1f} MB")

if __name__ == "__main__":
    main()
