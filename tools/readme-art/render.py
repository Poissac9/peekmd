"""Render the README posters in this folder to docs/readme/*.png with headless Chrome.

    python tools/readme-art/render.py <captures-dir> [poster ...]

<captures-dir> holds the PeekMD window captures the posters embed (see README.md here).
"""
import os, shutil, subprocess, sys, tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE.parent.parent / "docs" / "readme"
CHROME = [
    r"C:\Program Files\Google\Chrome\Application\chrome.exe",
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
]
SCALE = 1.25  # 1600 px wide posters come out 2000 px wide

def main():
    caps = Path(sys.argv[1]).resolve()
    want = sys.argv[2:]
    chrome = next(c for c in CHROME if os.path.exists(c))
    shots = HERE / "shots"
    shutil.rmtree(shots, ignore_errors=True)
    shutil.copytree(caps, shots)
    with tempfile.TemporaryDirectory() as prof:
        for page in sorted(HERE.glob("*.html")):
            if want and page.stem not in want:
                continue
            head = page.read_text(encoding="utf-8")
            w = int(head.split("--w:")[1].split("px")[0]); h = int(head.split("--h:")[1].split("px")[0])
            out = OUT / f"{page.stem}.png"
            subprocess.run([chrome, "--headless=new", "--hide-scrollbars", "--disable-extensions",
                f"--user-data-dir={prof}", f"--force-device-scale-factor={SCALE}",
                f"--window-size={w},{h}", "--virtual-time-budget=3000", "--allow-file-access-from-files",
                f"--screenshot={out}", page.as_uri()], check=True, capture_output=True)
            print(out.name, out.stat().st_size)

main()
