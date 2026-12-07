"""Draws assets/peekmd.ico (16-256 px) and assets/peekmd.png. Run: python tools/make_icon.py

Dark rounded square (the app's window colour) holding a paper page whose folded corner
and heading line use the app's orange accent; small sizes drop the text lines so the page
and the orange corner stay crisp.
"""
from PIL import Image, ImageDraw, ImageFilter
import os

ACCENT = (255, 122, 31)
ACCENT_DARK = (214, 86, 8)
BG_TOP = (40, 40, 44)
BG_BOT = (16, 16, 18)
PAGE = (244, 241, 236)
LINE = (178, 172, 164)

def draw(size, detail=True):
    S = 4 * size  # supersample
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    # background squircle with vertical gradient
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    for y in range(S):
        t = y / (S - 1)
        c = tuple(int(BG_TOP[i] * (1 - t) + BG_BOT[i] * t) for i in range(3))
        gd.line([(0, y), (S, y)], fill=c + (255,))
    pad = int(S * 0.04)
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle([pad, pad, S - pad, S - pad], radius=int(S * 0.23), fill=255)
    im.paste(grad, (0, 0), mask)
    d = ImageDraw.Draw(im)
    # thin inner highlight on the top edge
    if size >= 32:
        d.rounded_rectangle([pad, pad, S - pad, S - pad], radius=int(S * 0.23), outline=(255, 255, 255, 28), width=max(1, S // 128))

    # page
    pw, ph = S * 0.50, S * 0.62
    x0, y0 = (S - pw) / 2, (S - ph) / 2 + S * 0.005
    x1, y1 = x0 + pw, y0 + ph
    fold = pw * 0.36
    r = S * 0.045
    # soft shadow
    sh = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle([x0, y0 + S * 0.02, x1, y1 + S * 0.02], radius=r, fill=(0, 0, 0, 120))
    sh = sh.filter(ImageFilter.GaussianBlur(S * 0.02))
    im.alpha_composite(sh)
    d = ImageDraw.Draw(im)
    page = Image.new("L", (S, S), 0)
    pd = ImageDraw.Draw(page)
    pd.rounded_rectangle([x0, y0, x1, y1], radius=r, fill=255)
    pd.polygon([(x1 - fold, y0 - 2), (x1 + 2, y0 - 2), (x1 + 2, y0 + fold)], fill=0)
    im.paste(Image.new("RGBA", (S, S), PAGE + (255,)), (0, 0), page)
    # folded corner in accent
    d.polygon([(x1 - fold, y0), (x1, y0 + fold), (x1 - fold + r * 0.2, y0 + fold - r * 0.2)], fill=ACCENT_DARK)
    d.polygon([(x1 - fold, y0), (x1 - fold, y0 + fold), (x1, y0 + fold)], fill=ACCENT)
    # text: an accent heading bar and grey lines
    lx = x0 + pw * 0.16
    lh = ph * 0.075 if detail else ph * 0.11
    if detail:
        d.rounded_rectangle([lx, y0 + ph * 0.36, lx + pw * 0.48, y0 + ph * 0.36 + lh], radius=lh / 2, fill=ACCENT)
        for i, w in enumerate([0.68, 0.58, 0.68]):
            yy = y0 + ph * (0.53 + i * 0.14)
            d.rounded_rectangle([lx, yy, lx + pw * w, yy + lh], radius=lh / 2, fill=LINE)
    else:
        d.rounded_rectangle([lx, y0 + ph * 0.42, lx + pw * 0.52, y0 + ph * 0.42 + lh], radius=lh / 2, fill=ACCENT)
        yy = y0 + ph * 0.66
        d.rounded_rectangle([lx, yy, lx + pw * 0.66, yy + lh], radius=lh / 2, fill=LINE)
    return im.resize((size, size), Image.LANCZOS)

root = os.path.join(os.path.dirname(__file__), "..", "assets")
os.makedirs(root, exist_ok=True)
sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
imgs = [draw(s, detail=s >= 40) for s in sizes]
imgs[-1].save(os.path.join(root, "peekmd.ico"), format="ICO", sizes=[(s, s) for s in sizes], append_images=imgs[:-1])
draw(512).save(os.path.join(root, "peekmd.png"))
# preview strip for review
strip = Image.new("RGBA", (sum(sizes) + 10 * len(sizes), 256), (30, 30, 30, 255))
x = 0
for s, im in zip(sizes, imgs):
    strip.alpha_composite(im, (x, 256 - s))
    x += s + 10
strip.save(os.path.join(os.environ.get("ICON_PREVIEW_DIR", root), "icon_preview.png"))
