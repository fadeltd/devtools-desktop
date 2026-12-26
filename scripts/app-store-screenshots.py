#!/usr/bin/env python3
"""Draws the Mac App Store screenshots: the real interface, in a window frame, under a caption.

Usage: scripts/app-store-screenshots.py [folder]   (default: docs/app-store)
Needs macOS, for its fonts, and Pillow.
"""

import subprocess
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
RAW = ROOT / "target/app-store-raw"
INTER = ROOT / "crates/devtools-app/assets/fonts/Inter.ttf"
# Inter has no command key symbol.
SYMBOLS = "/System/Library/Fonts/SFNS.ttf"

# In upload order, and at most 10: App Store Connect takes no more. The names are those of the `store_shots` test in app.rs.
SHOTS = [
    ("json", "Developer tools that stay offline", "Nothing you paste leaves your Mac, and nothing is saved unless you save it."),
    ("diff", "See exactly what changed", "Compare two texts or files line by line."),
    ("jwt", "Read a token without sending it anywhere", "See the header, payload, claims and expiry of a JWT."),
    ("convert", "Convert YAML, TOML and JSON", "Anchors and merge keys are written out, and numbers keep every digit."),
    ("hmac", "Check a webhook signature", "Sign with a hidden key and compare the result. The key is never saved."),
    ("hash", "Verify a download", "Drop in a file and paste its checksum to see if they match."),
    ("list", "Clean up a list", "Sort lines, remove duplicates and trim spaces."),
    ("stats", "Count words and characters", "Sentences, lines and paragraphs too. An emoji counts as one character."),
    ("base64", "Encode and decode Base64", "Works with text and any file."),
    ("palette", "Jump to any tool", "Press ⌘K and start typing."),
]

WIDTH, HEIGHT = 2880, 1800  # A size App Store Connect accepts.
APP_WIDTH, APP_HEIGHT = 2250, 1395  # As in the test, which leaves a margin around it.
SCALE = 2.25  # Pixels per point of the window frame.
BAR = round(28 * SCALE)
RADIUS = round(10 * SCALE)
BELOW_WINDOW = 72

PAGE = (0x0B, 0x0C, 0x0E)
TITLE_BAR = (0x2A, 0x2B, 0x31)
TITLE_BAR_EDGE = (0x12, 0x13, 0x16)
BORDER = (0x3E, 0x40, 0x4D)
LIGHTS = [(255, 95, 87), (254, 188, 46), (40, 200, 64)]


def inter(size, weight):
    font = ImageFont.truetype(str(INTER), size)
    font.set_variation_by_axes([
        weight if b"eight" in axis["name"] else min(max(size, axis["minimum"]), axis["maximum"])
        for axis in font.get_variation_axes()
    ])
    return font


def draw_centered(draw, baseline, text, font, color):
    symbols = ImageFont.truetype(SYMBOLS, font.size)
    before, key, after = text.partition("⌘")
    runs = [(part, used) for part, used in ((before, font), (key, symbols), (after, font)) if part]
    x = (WIDTH - sum(draw.textlength(part, font=used) for part, used in runs)) / 2
    for part, used in runs:
        draw.text((x, baseline), part, font=used, fill=color, anchor="ls")
        x += draw.textlength(part, font=used)


def rounded(size, radius):
    """A smooth mask: drawn at twice the size, then scaled down."""
    mask = Image.new("L", (size[0] * 2, size[1] * 2), 0)
    box = (0, 0, size[0] * 2 - 1, size[1] * 2 - 1)
    ImageDraw.Draw(mask).rounded_rectangle(box, radius * 2, fill=255)
    return mask.resize(size, Image.LANCZOS)


def window(app):
    """The app under a macOS title bar, which the test does not draw."""
    image = Image.new("RGB", (app.width, app.height + BAR), TITLE_BAR)
    smooth = 4
    lights = Image.new("RGB", (200 * smooth, BAR * smooth), TITLE_BAR)
    draw = ImageDraw.Draw(lights)
    for index, color in enumerate(LIGHTS):
        x, y, r = ((14 + 20 * index) * SCALE * smooth, 14 * SCALE * smooth, 6 * SCALE * smooth)
        draw.ellipse((x - r, y - r, x + r, y + r), fill=color)
    image.paste(lights.resize((200, BAR), Image.LANCZOS), (0, 0))
    draw = ImageDraw.Draw(image)
    draw.line((0, BAR - 1, app.width, BAR - 1), fill=TITLE_BAR_EDGE, width=2)
    draw.text((app.width / 2, BAR / 2), "DevTools", font=inter(29, 600), fill=(0xC8, 0xC9, 0xD0), anchor="mm")
    image.paste(app, (0, BAR))
    return image


def page(raw, title, subtitle):
    left, top = (raw.width - APP_WIDTH) // 2, (raw.height - APP_HEIGHT) // 2
    app = raw.convert("RGB").crop((left, top, left + APP_WIDTH, top + APP_HEIGHT))
    framed = window(app)
    image = Image.new("RGB", (WIDTH, HEIGHT), PAGE)
    x, y = (WIDTH - framed.width) // 2, HEIGHT - framed.height - BELOW_WINDOW
    edge = (framed.width + 4, framed.height + 4)
    image.paste(BORDER, (x - 2, y - 2), rounded(edge, RADIUS + 2))
    image.paste(framed, (x, y), rounded(framed.size, RADIUS))
    draw = ImageDraw.Draw(image)
    draw_centered(draw, 138, title, inter(92, 650), (0xED, 0xED, 0xED))
    draw_centered(draw, 214, subtitle, inter(42, 400), (0xA4, 0xA6, 0xB2))
    return image


def main():
    folder = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "docs/app-store"
    subprocess.run(
        ["cargo", "test", "-p", "devtools-app", "store_shots", "--", "--ignored"],
        cwd=ROOT,
        check=True,
    )
    folder.mkdir(parents=True, exist_ok=True)
    for number, (name, title, subtitle) in enumerate(SHOTS, 1):
        with Image.open(RAW / f"{name}.png") as raw:
            page(raw, title, subtitle).save(folder / f"{number:02d}-{name}.png", optimize=True)
    print(f"Wrote {len(SHOTS)} screenshots to {folder}")


if __name__ == "__main__":
    main()
