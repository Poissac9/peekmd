"""Reproduce the numbers in BENCHMARKS.md.

    python tools/bench.py <peekmd.exe> <data-dir> [--runs N] [--typing N] [--warm-only] [--cold-only]

--typing 0 skips the keystroke test (it sends real key presses with SendInput).

<data-dir> must contain 1k.log, 10m.log, 100m.log, 1g.log, sample.md and big.md
(tools/gen_data.py creates them). Uses PeekMD's in-process --bench-startup /
--bench-typing / --bench-forward hooks; see tools/peekbench for the external
window-based timer. Close every PeekMD window first: the warm section starts a
resident instance and forwards files to it.
"""
import json, os, statistics, subprocess, sys, tempfile, time

# isolated settings/session so a user's own session or settings don't change the numbers
_home = os.path.join(tempfile.gettempdir(), "peekmd-bench-home")
ENV = dict(os.environ, APPDATA=os.path.join(_home, "roaming"), LOCALAPPDATA=os.path.join(_home, "local"),
           PEEKMD_NO_UPDATE="1", PEEKMD_NO_ACTIVATE="1")

FILES = ["1k.log", "sample.md", "big.md", "10m.log", "100m.log", "1g.log"]

def run(exe, args, out):
    if os.path.exists(out):
        os.remove(out)
    subprocess.run([exe, *args, "--bench-out", out], check=False, env=ENV)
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
    print(f"exe {exe} ({os.path.getsize(exe) / 1048576:.2f} MiB), {runs} runs each\n")
    if "--warm-only" not in sys.argv:
        cold(exe, data, runs, typing, out)
    if "--cold-only" not in sys.argv:
        warm(exe, data, runs, out)


def cold(exe, data, runs, typing, out):
    print(f"{'file':<12}{'first run':>11}{'median':>9}{'min':>8}{'max':>8}{'load':>9}{'peak WS':>10}{'on screen':>11}{'(min-max)':>16}")
    for name in ["(none)", *FILES]:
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
        v = [r["visible_ms_since_process_start"] for r in rs if "visible_ms_since_process_start" in r]
        vis = f"{statistics.median(v):>9.1f}ms {min(v):>6.1f}-{max(v):.1f}" if v else "       n/a"
        print(f"{name:<12}{t[0]:>9.1f}ms{statistics.median(t):>7.1f}ms{min(t):>6.1f}ms{max(t):>6.1f}ms{load:>7.1f}ms{ws:>8.1f}MB{vis}")
    print()
    if typing == 0:
        return
    for name in ["sample.md", "big.md", "10m.log"]:
        r = run(exe, ["--bench-typing", str(typing), "--new-instance", os.path.join(data, name)], out)
        a, b = r["sendinput_to_present_ms"], r["handler_to_present_ms"]
        if a is None:
            print(f"typing {name}: no samples (window was not in the foreground?)")
            continue
        print(f"typing {name}: SendInput->present p50 {a['p50']:.2f} p95 {a['p95']:.2f} max {a['max']:.2f} ms (n={a['n']}); "
              f"WM_CHAR->present p50 {b['p50']:.2f} p95 {b['p95']:.2f} ms; peak WS {r['peak_working_set_mb']:.1f} MB")
        time.sleep(0.5)



def warm(exe, data, runs, out):
    # warm: a resident instance is running; a second process forwards the file over the pipe
    print()
    resident = subprocess.Popen([exe], env=ENV)
    time.sleep(2.0)
    try:
        links = os.path.join(tempfile.gettempdir(), "peekmd-bench-links")
        os.makedirs(links, exist_ok=True)
        for name in FILES:
            t = []
            for k in range(runs):
                if os.path.exists(out):
                    os.remove(out)
                # a new hard link per run: same bytes (already in the page cache), but a path the
                # running instance hasn't opened, so every run is a real open, not a tab switch
                link = os.path.join(links, f"{k}-{name}")
                if os.path.exists(link):
                    os.remove(link)
                os.link(os.path.join(data, name), link)
                subprocess.run([exe, "--bench-forward", out, link], check=False, env=ENV)
                for _ in range(200):
                    if os.path.exists(out) and os.path.getsize(out) > 0:
                        break
                    time.sleep(0.025)
                with open(out) as f:
                    t.append(json.load(f)["forwarded_open_to_paint_ms"])
                time.sleep(0.3)
            print(f"warm {name:<10} process start -> painted in running instance: "
                  f"median {statistics.median(t):.1f} ms (min {min(t):.1f}, max {max(t):.1f})")
    finally:
        resident.kill()
        subprocess.run(["taskkill", "/F", "/PID", str(resident.pid)], capture_output=True)

if __name__ == "__main__":
    main()
