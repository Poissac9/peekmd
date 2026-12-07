"""Builds assets/peekmd.ico (16-256 px) and assets/peekmd.png from assets/peekmd-source.png.

The source is a 1024 px transparent PNG made with GPT Image 2.6 Flare Edit (fal.ai,
openai/gpt-image-2.6/flare/edit, background "transparent") from the RustyFiles icon and the
prompt in tools/icon_prompt.md. This script crops it to the artwork, centres it on a square
transparent canvas so the document fills the icon's height, and writes every Windows size.
Small sizes get a light unsharp mask so the bolt edge stays crisp.

Run: python tools/make_icon.py
"""
from PIL import Image, ImageFilter
import os

here = os.path.dirname(os.path.abspath(__file__))
root = os.path.join(here, "..", "assets")
src = Image.open(os.path.join(root, "peekmd-source.png")).convert("RGBA")

# crop to visible pixels (ignore near-transparent glow haze)
alpha = src.getchannel("A").point(lambda a: 255 if a > 24 else 0)
art = src.crop(alpha.getbbox())
side = int(max(art.size) * 1.02)
square = Image.new("RGBA", (side, side), (0, 0, 0, 0))
square.alpha_composite(art, ((side - art.width) // 2, (side - art.height) // 2))

sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
imgs = []
for s in sizes:
    im = square.resize((s, s), Image.LANCZOS)
    if s <= 48:
        im = im.filter(ImageFilter.UnsharpMask(radius=0.6, percent=60, threshold=2))
    imgs.append(im)
imgs[-1].save(os.path.join(root, "peekmd.ico"), format="ICO", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
square.resize((512, 512), Image.LANCZOS).save(os.path.join(root, "peekmd.png"))

out = os.environ.get("ICON_PREVIEW_DIR")
if out:
    for bg, name in [((32, 32, 32, 255), "icon_preview_dark.png"), ((243, 243, 243, 255), "icon_preview_light.png")]:
        strip = Image.new("RGBA", (sum(sizes) + 10 * len(sizes), 256), bg)
        x = 0
        for s, im in zip(sizes, imgs):
            strip.alpha_composite(im, (x, 256 - s))
            x += s + 10
        strip.save(os.path.join(out, name))
