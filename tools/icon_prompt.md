# App icon prompt

This prompt made the original bolt icon. Only its document sheet is still used:
`assets/peekmd-sheet.png` is that image with the bolt painted out, and
`tools/make_cmd_source.py` draws the current command-key mark on it.

Model: GPT Image 2.6 Flare **Edit** (fal.ai `openai/gpt-image-2.6/flare/edit`), `image_size`
1024x1024, `background: "transparent"`, `quality: "high"`, PNG, 2 results; the first is
`assets/peekmd-source.png`. Reference image: the RustyFiles app icon (charcoal folder with an
orange lightning bolt), so PeekMD keeps the same bolt and material on a document instead of a
folder. Run `python tools/make_icon.py` afterwards to build the `.ico`.

```
Edit this app icon into the icon for "PeekMD", a premium Markdown document viewer for Windows 11.

KEEP EXACTLY, unchanged: the orange lightning bolt - its exact shape, proportions, slant,
rounded corners, its warm orange gradient (light peach-orange #FFA25A at the top-left to deep
orange #FF6A1A at the bottom-right), its soft inner highlight, and the warm orange radial glow
behind it. Keep the same premium material of the body: smooth matte charcoal-to-black with a
subtle vertical gradient (#3a3a3e at the top to #0c0c0e at the bottom), a thin lighter rim
highlight along the top edge, and the soft depth of the original.

CHANGE ONLY THE OUTER SHAPE: replace the folder with a single document sheet, seen straight
on, portrait (about 80% as wide as it is tall). Rounded corners like the original folder
(corner radius about 9% of the width). The top-right corner is folded down as a clean dog-ear
triangle; the fold flap is a slightly lighter charcoal (#4a4a50) with a faint shadow under it.
No tab, no folder shape. The bolt sits centered on the sheet at the same relative size and
position as in the original (its height about 55% of the sheet height), with the orange glow
behind it on the sheet.

CANVAS: fully transparent background (alpha 0) outside the document. The document fills the
canvas edge to edge vertically (top and bottom of the sheet touch about 2% from the canvas
edges), centered horizontally. No background colour, no brown backdrop, no tile, no plate, no
rounded-square backing, no frame, no drop shadow outside the sheet, no text, no lines of text
on the page, no other objects.

Style: premium, crisp, Windows 11 Fluent app icon, clean vector-like rendering, high detail,
sharp edges, reads clearly at 16 px.
```
