"""Builds assets/peekmd-source.png: the charcoal document sheet with a white command-key (U+2318) mark.

The sheet comes from assets/peekmd-sheet.png (the earlier bolt icon with the bolt and its glow
painted out). The mark is drawn here as a signed distance field so its strokes are exact:
a centre square of half-side A whose sides run on into four loops of radius R, stroke W.
Fill: white with a faint cool-grey shade, #FFFFFF top-left to #E4E6EA bottom-right, with a
soft white glow behind it on the sheet.

Run: python tools/make_cmd_source.py && python tools/make_icon.py
"""
import os
import numpy as np
from PIL import Image, ImageFilter

here = os.path.dirname(os.path.abspath(__file__))
assets = os.path.join(here, "..", "assets")
sheet = Image.open(os.path.join(assets, "peekmd-sheet.png")).convert("RGBA")
N = sheet.width

CX, CY = 520.0, 515.0  # centre of the sheet's body
A, R, W = 72.0, 68.0, 66.0

ys, xs = np.mgrid[0:N, 0:N].astype(np.float64)
px, py = np.abs(xs + 0.5 - CX), np.abs(ys + 0.5 - CY)  # symmetric in both axes
L = A + R
# the two sides of the square, running on to where the loops start
d_v = np.hypot(px - A, np.maximum(py - L, 0))
d_h = np.hypot(py - A, np.maximum(px - L, 0))
# loop: circle round (L, L), all but the quarter that faces the centre
qx, qy = px - L, py - L
on_arc = ~((qx < 0) & (qy < 0))
d_c = np.where(on_arc, np.abs(np.hypot(qx, qy) - R), np.inf)
d = np.minimum(np.minimum(d_v, d_h), d_c)
mask = np.clip(W / 2 - d + 0.5, 0, 1)  # 1 px anti-aliased edge

# diagonal gradient across the mark's box
ext = L + R + W / 2
t = np.clip(((xs - (CX - ext)) + (ys - (CY - ext))) / (4 * ext), 0, 1)[..., None]
c0, c1 = np.array([255, 255, 255.0]), np.array([228, 230, 234.0])
col = c0 * (1 - t) + c1 * t
# faint top-left highlight inside the strokes
col = col + 0

base = np.asarray(sheet).astype(np.float64)
rgb, alpha = base[..., :3], base[..., 3:]

# glow: blurred mark, white, screened onto the sheet
m_img = Image.fromarray((mask * 255).astype(np.uint8))
glow = np.asarray(m_img.filter(ImageFilter.GaussianBlur(70))).astype(np.float64)[..., None] / 255
glow2 = np.asarray(m_img.filter(ImageFilter.GaussianBlur(22))).astype(np.float64)[..., None] / 255
g = np.clip(glow * 0.22 + glow2 * 0.12, 0, 1)
tint = np.array([235, 238, 245.0])
rgb = 255 - (255 - rgb) * (1 - g * tint / 255 * 0.9)

m = mask[..., None]
rgb = rgb * (1 - m) + np.clip(col, 0, 255) * m
out = np.concatenate([rgb, alpha], axis=2).round().clip(0, 255).astype(np.uint8)
Image.fromarray(out, "RGBA").save(os.path.join(assets, "peekmd-source.png"))
