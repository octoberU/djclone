"""Builds assets/art/loading.png, the picture of the loading screen.

    cargo run -p djc-game -- --capture captures loading-parts
    python tools/loading_art.py captures/loading-parts.png

Needs numpy and Pillow. The parts are the picture with an empty and with a full bar. Below them goes the record from
the icon, with an alpha of 0 where its crown covers it, as only the record turns.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT = 1040, 360
# Middle of the icon on the picture, and of the record on the icon with the part of it that turns.
PLACE = (168, 192)
MIDDLE, RADIUS = (128, 146), 93

parts = Image.open(sys.argv[1]).convert("RGBA").crop((0, 0, WIDTH, 2 * HEIGHT))
icon = Image.open(ROOT / "crates/djc-game/windows/icon.ico").convert("RGBA").resize((256, 256))
for top in (0, HEIGHT):
    parts.alpha_composite(icon, (PLACE[0] - MIDDLE[0], top + PLACE[1] - MIDDLE[1]))

record = icon.crop((MIDDLE[0] - 128, MIDDLE[1] - 128, MIDDLE[0] + 128, MIDDLE[1] + 128))
seen = np.asarray(record).astype(float)
y, x = np.mgrid[0:256, 0:256] + 0.5 - 128
disc = np.clip(RADIUS - np.hypot(x, y), 0, 1)
# The crown is the only yellow thing. Keep its black outline too.
yellow = (seen[..., 0] > 150) & (seen[..., 1] > 140) & (seen[..., 2] < 110) & (y < -40)
crown = Image.fromarray((yellow * 255).astype(np.uint8)).filter(ImageFilter.MaxFilter(15)).filter(ImageFilter.GaussianBlur(1))
# Nothing yellow may turn with the record.
seen[np.asarray(crown) > 0, :3] = (12, 8, 11)
seen[..., 3] = 255 * disc * (1 - np.asarray(crown) / 255)

out = Image.new("RGBA", (WIDTH, 2 * HEIGHT + 256))
out.paste(parts, (0, 0))
out.paste(Image.fromarray(seen.round().astype(np.uint8)), (0, 2 * HEIGHT))
out.save(ROOT / "assets/art/loading.png", optimize=True)
