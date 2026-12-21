# /// script
# dependencies = ["resvg-py==0.5.0", "pillow==13.0.0"]
# ///
"""Export the public brand set and optionally rebuild the family contact sheet."""
import argparse
from io import BytesIO
from pathlib import Path
from shutil import copyfile

from PIL import Image, ImageDraw, ImageFont
from resvg_py import svg_to_bytes

ROOT = Path(__file__).resolve().parent
MEDIA = ROOT / "media"
BRAND = ROOT.parents[1] / "assets/brand"
PAPER = "#f8efdd"
INK = "#35282b"
RED = "#a34038"
DARK = "#29272a"
SOURCES = {512: "mark.svg", 180: "mark.svg", 32: "mark-32.svg", 16: "favicon.svg"}


def render(path, height):
    data = svg_to_bytes(svg_path=str(path), height=height, skip_system_fonts=True)
    return Image.open(BytesIO(data)).convert("RGBA")


def place(canvas, image, cx, cy):
    canvas.paste(image, (cx - image.width // 2, cy - image.height // 2), image)


def label(draw, point, words, size, color=INK, anchor="la", weight=0):
    draw.text(point, words, font=ImageFont.load_default(size=size),
              fill=color, anchor=anchor, stroke_width=weight)


def export_icons(marks):
    for filename in set(SOURCES.values()):
        copyfile(ROOT / filename, BRAND / filename)

    names = {512: "app-icon", 180: "apple-touch-icon", 32: "favicon-32", 16: "favicon-16"}
    for size, name in names.items():
        image = marks[size]
        if size >= 180:
            tile = Image.new("RGB", (size, size), PAPER)
            # Give the installed icon some room inside the OS corner mask.
            inset = render(ROOT / "mark.svg", round(size * 0.91))
            place(tile, inset, size // 2, size // 2)
            image = tile
        path = MEDIA / f"{name}.png"
        image.save(path)
        copyfile(path, BRAND / path.name)

    marks[32].save(BRAND / "favicon.ico", sizes=[(16, 16), (32, 32)],
                   append_images=[marks[16]])


def social_preview():
    canvas = Image.new("RGB", (1280, 640), PAPER)
    draw = ImageDraw.Draw(canvas)
    draw.rectangle((0, 0, 489, 639), fill="#e8cfaa")
    draw.line((490, 0, 490, 639), fill="#c2a88d", width=2)
    # Printer's register crosses mark the corners of the illustration.
    for x in (36, 454):
        for y in (36, 604):
            draw.line((x - 7, y, x + 7, y), fill="#9b7d65", width=2)
            draw.line((x, y - 7, x, y + 7), fill="#9b7d65", width=2)
    place(canvas, render(ROOT / "mark.svg", 442), 245, 320)
    label(draw, (558, 174), "REPOSITORY TEMPLATE  /  CLI", 24, RED)
    label(draw, (551, 221), "kTemplate", 122, weight=1)
    draw.line((558, 375, 1208, 375), fill=INK, width=2)
    label(draw, (558, 406), "One template keeps a fleet", 40)
    label(draw, (558, 456), "of repositories in sync.", 40)
    canvas.save(BRAND / "social-preview.png")


def contact_sheet(siblings, marks):
    canvas = Image.new("RGB", (1760, 1112), PAPER)
    draw = ImageDraw.Draw(canvas)
    label(draw, (48, 26), "kTemplate", 26, RED)
    label(draw, (44, 57), "Proof stamp", 72, weight=1)
    label(draw, (1712, 111), "Icon specimen", 25, anchor="ra")
    for left, field, lettering in [(0, PAPER, INK), (880, DARK, PAPER)]:
        draw.rectangle((left, 166, left + 879, 782), fill=field)
        draw.line((left + 40, 168, left + 839, 168), fill=lettering)
        label(draw, (left + 40, 188), "Paper" if left == 0 else "Charcoal", 21, lettering)
        for size, cx in [(512, 260), (180, 588), (32, 742), (16, 824)]:
            place(canvas, marks[size], left + cx, 478)
            label(draw, (left + cx, 739), f"{size} px", 18, lettering, "ma")

    draw.line((40, 802, 1720, 802), fill=INK)
    label(draw, (40, 818), "Family marks", 26)
    family = [("kTemplate", ROOT / "mark.svg"),
              ("Kinopy", siblings / "Kinopy/public/brand/kinopy-k.svg"),
              ("Kifune", siblings / "kifune/assets/brand/mark.svg"),
              ("sKiss", siblings / "skiss/web/public/brand/mark-day.svg")]
    for index, (name, path) in enumerate(family):
        cx = 220 + index * 440
        place(canvas, render(path, 152), cx, 955)
        label(draw, (cx, 1053), name, 23, anchor="ma")
    canvas.save(MEDIA / "contact-sheet.png")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--siblings", type=Path, help="folder containing the three sibling repos")
    args = parser.parse_args()
    MEDIA.mkdir(exist_ok=True)
    BRAND.mkdir(parents=True, exist_ok=True)
    marks = {size: render(ROOT / source, size) for size, source in SOURCES.items()}
    export_icons(marks)
    social_preview()
    if args.siblings:
        contact_sheet(args.siblings, marks)


if __name__ == "__main__":
    main()
