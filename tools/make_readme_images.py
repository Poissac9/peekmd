"""Build the README images in docs/readme from raw window screenshots.

    python tools/make_readme_images.py <shots-dir> docs/readme assets/peekmd.png

<shots-dir> holds full-window captures at 150% scale (2122x1303): viewer, light, split,
bigfile, webpage, update and urlbar .png. The speed chart uses the medians from
`tools/bench.py --runs 9 --typing 0 --cold-only` written below in `rows`.
"""
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont
SH = sys.argv[1]; OUT = sys.argv[2]; ICON = sys.argv[3]
F = "C:/Windows/Fonts/"
def font(name, size): return ImageFont.truetype(F + name, size)
ACC = (255, 122, 31)

def rounded(im, r):
    m = Image.new("L", im.size, 0); ImageDraw.Draw(m).rounded_rectangle((0, 0, im.size[0]-1, im.size[1]-1), r, fill=255)
    o = Image.new("RGBA", im.size); o.paste(im, (0, 0), m); return o

def window_shot(name, w):
    im = Image.open(f"{SH}/{name}.png").convert("RGB")
    im = im.crop((0, 0, 2100, 1290))  # the window, without the capture margin
    h = round(im.size[1] * w / im.size[0])
    return rounded(im.resize((w, h), Image.LANCZOS), 18)

def shadowed(canvas, im, xy, blur=40, alpha=170):
    sh = Image.new("RGBA", (im.size[0] + blur*4, im.size[1] + blur*4), (0, 0, 0, 0))
    ImageDraw.Draw(sh).rounded_rectangle((blur*2, blur*2, blur*2+im.size[0], blur*2+im.size[1]), 24, fill=(0, 0, 0, alpha))
    sh = sh.filter(ImageFilter.GaussianBlur(blur))
    canvas.alpha_composite(sh, (xy[0]-blur*2, xy[1]-blur*2+18))
    canvas.alpha_composite(im, xy)

# ---------------- cover
W, H = 1920, 1080
c = Image.new("RGBA", (W, H), (16, 16, 17, 255))
glow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
ImageDraw.Draw(glow).ellipse((1050, -350, 2250, 650), fill=(255, 106, 26, 70))
ImageDraw.Draw(glow).ellipse((-400, 700, 700, 1500), fill=(255, 106, 26, 28))
c.alpha_composite(glow.filter(ImageFilter.GaussianBlur(160)))
d = ImageDraw.Draw(c)
icon = Image.open(ICON).convert("RGBA").resize((112, 112), Image.LANCZOS)
c.alpha_composite(icon, (120, 104))
d.text((256, 100), "PeekMD", font=font("seguibl.ttf", 92), fill=(242, 242, 242))
d.text((122, 248), "Markdown and text for Windows and macOS. No browser engine.", font=font("segoeui.ttf", 40), fill=(200, 200, 204))
d.text((122, 302), "A 1 GiB log is on screen as fast as a 1 KiB note.", font=font("segoeui.ttf", 40), fill=ACC)
# platform chips, top right
cx_ = W - 120
for label in ["macOS", "Windows"]:
    f = font("segoeuib.ttf", 30)
    w = d.textlength(label, font=f) + 48
    d.rounded_rectangle((cx_ - w, 132, cx_, 184), 26, fill=(34, 34, 38), outline=(70, 70, 76), width=2)
    d.text((cx_ - w / 2, 158), label, font=f, fill=(235, 235, 238), anchor="mm")
    cx_ -= w + 16
shot = window_shot("split", 1560)
shadowed(c, shot, (180, 410))
c.convert("RGB").save(f"{OUT}/cover.png", optimize=True)

# ---------------- speed chart
rows = [  # file, first frame median, on screen median (bench_v02.txt)
    ("1 KiB log", 84.4, 217.9), ("571 B Markdown", 88.0, 219.4), ("4.6 MB Markdown", 84.5, 225.2),
    ("10 MiB log", 84.9, 223.2), ("100 MiB log", 78.9, 217.0), ("1 GiB log", 90.0, 227.0),
]
W, H = 1600, 760
c = Image.new("RGBA", (W, H), (16, 16, 17, 255)); d = ImageDraw.Draw(c)
d.text((64, 48), "Time from launch until the file is on screen", font=font("segoeuib.ttf", 40), fill=(240, 240, 240))
d.text((64, 104), "PeekMD 0.2 release build, median of 9 cold starts per file. Core Ultra 9 275HX, Windows 11.", font=font("segoeui.ttf", 24), fill=(150, 150, 156))
x0, x1, y = 330, 1440, 190
scale = (x1 - x0) / 250.0
for ms in (0, 50, 100, 150, 200, 250):
    x = x0 + ms * scale
    d.line((x, y - 10, x, y + 6*80 - 20), fill=(44, 44, 48), width=2)
    d.text((x, y + 6*80 - 6), f"{ms} ms", font=font("segoeui.ttf", 22), fill=(120, 120, 126), anchor="ma")
for i, (name, ff, vis) in enumerate(rows):
    yy = y + i * 80
    d.text((x0 - 24, yy + 22), name, font=font("segoeui.ttf", 28), fill=(225, 225, 228), anchor="rm")
    d.rounded_rectangle((x0, yy, x0 + vis*scale, yy + 44), 8, fill=(110, 58, 24))
    d.rounded_rectangle((x0, yy, x0 + ff*scale, yy + 44), 8, fill=ACC)
    d.text((x0 + vis*scale + 14, yy + 22), f"{vis:.0f} ms", font=font("segoeuib.ttf", 26), fill=(240, 240, 240), anchor="lm")
ly = y + 6*80 + 44
d.rounded_rectangle((x0, ly, x0 + 28, ly + 22), 5, fill=ACC)
d.text((x0 + 40, ly + 11), "first frame drawn", font=font("segoeui.ttf", 22), fill=(190, 190, 196), anchor="lm")
d.rounded_rectangle((x0 + 290, ly, x0 + 318, ly + 22), 5, fill=(110, 58, 24))
d.text((x0 + 330, ly + 11), "window shown with the file (held back until composed, so it never flashes)", font=font("segoeui.ttf", 22), fill=(190, 190, 196), anchor="lm")
c.convert("RGB").save(f"{OUT}/speed.png", optimize=True)

# ---------------- screenshots (window only, 1600 wide)
for n in ["viewer", "light", "split", "bigfile", "webpage"]:
    im = Image.open(f"{SH}/{n}.png").convert("RGB").crop((0, 0, 2100, 1290)).resize((1600, 983), Image.LANCZOS)
    im.save(f"{OUT}/{n}.png", optimize=True)
# toast and URL bar, cropped
im = Image.open(f"{SH}/update.png").convert("RGB"); im.crop((1180, 860, 2100, 1290)).save(f"{OUT}/update.png", optimize=True)
im = Image.open(f"{SH}/urlbar.png").convert("RGB"); im.crop((120, 30, 1300, 420)).save(f"{OUT}/open-url.png", optimize=True)
