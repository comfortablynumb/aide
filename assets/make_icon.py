"""Draws the AIDE icon and writes aide.png (512 px), aide-64.png (window
icon) and aide.ico (exe icon) next to this script. Needs Pillow.

    python assets/make_icon.py
"""
from pathlib import Path
from PIL import Image, ImageDraw

SIZE = 1024          # drawn large, then scaled down
TOP = (64, 132, 255)     # background gradient, top left
BOTTOM = (104, 52, 214)  # background gradient, bottom right
LETTER = (255, 255, 255)
CARET = (120, 240, 200)
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]


def background() -> Image.Image:
    """A diagonal gradient in a rounded square."""
    gradient = Image.new("RGB", (SIZE, SIZE))
    pixels = gradient.load()

    for y in range(SIZE):
        for x in range(SIZE):
            t = (x + y) / (2 * SIZE - 2)
            pixels[x, y] = tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM))

    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).rounded_rectangle((32, 32, SIZE - 32, SIZE - 32), radius=220, fill=255)
    icon = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    icon.paste(gradient, (0, 0), mask)
    return icon


def letter(draw: ImageDraw.ImageDraw) -> None:
    """A bold A whose crossbar is a text caret's underline."""
    apex, base, half, stroke = 215, 800, 300, 120
    center = SIZE // 2
    left = [(center - half, base), (center - half + stroke, base), (center + stroke // 2, apex), (center - stroke // 2, apex)]
    right = [(center + half, base), (center + half - stroke, base), (center - stroke // 2, apex), (center + stroke // 2, apex)]
    draw.polygon(left, fill=LETTER)
    draw.polygon(right, fill=LETTER)
    draw.rounded_rectangle((center - 150, 585, center + 150, 665), radius=40, fill=CARET)


def main() -> None:
    icon = background()
    letter(ImageDraw.Draw(icon))
    folder = Path(__file__).parent
    icon.resize((512, 512), Image.LANCZOS).save(folder / "aide.png", optimize=True)
    icon.resize((64, 64), Image.LANCZOS).save(folder / "aide-64.png", optimize=True)
    icon.resize((256, 256), Image.LANCZOS).save(folder / "aide.ico", sizes=[(size, size) for size in ICO_SIZES])


if __name__ == "__main__":
    main()
