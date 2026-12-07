"""Draws assets/peekmd.ico (16-256 px) and assets/peekmd.png. Run: python tools/make_icon.py

Same family as a dark "app tile" icon: a charcoal rounded tile, a near-black document with
a folded corner sitting on it, and an orange lightning bolt on the page (fast).
"""
from PIL import Image, ImageDraw, ImageFilter
import os

ORANGE = (255, 122, 31)
ORANGE_HI = (255, 160, 70)
TILE_TOP = (58, 58, 62)
TILE_BOT = (30, 30, 33)
DOC_TOP = (22, 22, 24)
DOC_BOT = (10, 10, 11)
FOLD = (48, 48, 52)


def vgrad(S, top, bot):
    g = Image.new("RGBA", (S, S))
    d = ImageDraw.Draw(g)
    for y in range(S):
        t = y / (S - 1)
        d.line([(0, y), (S, y)], fill=tuple(int(top[i] * (1 - t) + bot[i] * t) for i in range(3)) + (255,))
    return g


def draw(size):
    S = 8 * size if size < 64 else 4 * size
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    pad = S * 0.03
    rad = S * 0.22
    tile = Image.new("L", (S, S), 0)
    ImageDraw.Draw(tile).rounded_rectangle([pad, pad, S - pad, S - pad], radius=rad, fill=255)
    im.paste(vgrad(S, TILE_TOP, TILE_BOT), (0, 0), tile)
    d = ImageDraw.Draw(im)
    if size >= 32:
        d.rounded_rectangle([pad, pad, S - pad, S - pad], radius=rad, outline=(255, 255, 255, 30), width=max(1, S // 160))

    # document
    pw, ph = S * 0.58, S * 0.70
    x0, y0 = (S - pw) / 2, (S - ph) / 2 + S * 0.01
    x1, y1 = x0 + pw, y0 + ph
    r = S * 0.06
    fold = pw * 0.30
    sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle([x0, y0 + S * 0.025, x1, y1 + S * 0.025], radius=r, fill=(0, 0, 0, 150))
    im.alpha_composite(sh.filter(ImageFilter.GaussianBlur(S * 0.025)))
    page = Image.new("L", (S, S), 0)
    pd = ImageDraw.Draw(page)
    pd.rounded_rectangle([x0, y0, x1, y1], radius=r, fill=255)
    pd.polygon([(x1 - fold, y0 - 4), (x1 + 4, y0 - 4), (x1 + 4, y0 + fold)], fill=0)
    im.paste(vgrad(S, DOC_TOP, DOC_BOT), (0, 0), page)
    d = ImageDraw.Draw(im)
    # page edge highlight and the folded corner
    d.polygon([(x1 - fold, y0), (x1 - fold, y0 + fold - r * 0.6), (x1 - fold + r * 0.6, y0 + fold), (x1, y0 + fold)], fill=FOLD)

    # lightning bolt, centred slightly low on the page
    cx, cy = (x0 + x1) / 2 - pw * 0.02, y0 + ph * 0.55
    h = ph * (0.70 if size >= 40 else 0.80)
    w = h * 0.80
    pts = [
        (0.18, -0.50), (-0.30, 0.06), (-0.02, 0.06), (-0.16, 0.50),
        (0.32, -0.08), (0.04, -0.08), (0.18, -0.50),
    ]
    bolt = [(cx + px_ * w, cy + py_ * h) for px_, py_ in pts]
    glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(glow).polygon(bolt, fill=ORANGE + (110,))
    im.alpha_composite(glow.filter(ImageFilter.GaussianBlur(S * 0.03)))
    d = ImageDraw.Draw(im)
    d.polygon(bolt, fill=ORANGE)
    # lighter upper half for depth
    d.polygon([bolt[0], bolt[1], (cx + (-0.02) * w, cy + 0.06 * h), (cx + 0.04 * w, cy - 0.08 * h)], fill=ORANGE_HI)
    return im.resize((size, size), Image.LANCZOS)


root = os.path.join(os.path.dirname(__file__), "..", "assets")
os.makedirs(root, exist_ok=True)
sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
imgs = [draw(s) for s in sizes]
imgs[-1].save(os.path.join(root, "peekmd.ico"), format="ICO", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
draw(512).save(os.path.join(root, "peekmd.png"))
out = os.environ.get("ICON_PREVIEW_DIR")
if out:
    strip = Image.new("RGBA", (sum(sizes) + 10 * len(sizes), 256), (32, 32, 32, 255))
    x = 0
    for s, im in zip(sizes, imgs):
        strip.alpha_composite(im, (x, 256 - s))
        x += s + 10
    strip.save(os.path.join(out, "icon_preview.png"))
