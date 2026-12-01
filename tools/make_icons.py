"""Draw the Kabar app icons, the notification badge and write nothing else.

Run from the repo root: python tools/make_icons.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

OUT = Path(__file__).resolve().parent.parent / "docs" / "icons"
SS = 4  # supersampling factor

INDIGO_TOP = (0x63, 0x66, 0xF1)  # #6366F1
INDIGO = (0x4F, 0x46, 0xE5)  # #4F46E5
GREEN = (0x34, 0xD3, 0x99)  # #34D399
WHITE = (255, 255, 255)


class View:
    """Maps glyph coordinates (fractions of the final size) to a supersampled canvas."""

    def __init__(self, size, k=1.0, bx=0.5, by=0.5):
        self.big = size * SS
        self.k = k  # extra scale around the (bx, by) point
        self.bx = bx
        self.by = by

    def pt(self, fx, fy):
        return (
            (0.5 + (fx - self.bx) * self.k) * self.big,
            (0.5 + (fy - self.by) * self.k) * self.big,
        )

    def length(self, f):
        return f * self.k * self.big

    def box(self, x0, y0, x1, y1):
        return [*self.pt(x0, y0), *self.pt(x1, y1)]

    def circle(self, cx, cy, r):
        x, y = self.pt(cx, cy)
        r = self.length(r)
        return [x - r, y - r, x + r, y + r]

    def bubble(self, draw, fill):
        draw.rounded_rectangle(self.box(0.24, 0.28, 0.76, 0.64), radius=self.length(0.09), fill=fill)
        draw.polygon([self.pt(0.34, 0.62), self.pt(0.30, 0.76), self.pt(0.48, 0.64)], fill=fill)

    def dots(self, draw, fill):
        for x in (0.38, 0.50, 0.62):
            draw.ellipse(self.circle(x, 0.46, 0.035), fill=fill)


def gradient(big):
    img = Image.new("RGB", (big, big))
    draw = ImageDraw.Draw(img)
    for y in range(big):
        t = y / (big - 1)
        colour = tuple(round(a + (b - a) * t) for a, b in zip(INDIGO_TOP, INDIGO))
        draw.line([(0, y), (big - 1, y)], fill=colour)
    return img


def draw_app_icon(size, maskable=False):
    view = View(size, k=0.6 if maskable else 1.0)
    colour = gradient(view.big)
    draw = ImageDraw.Draw(colour)

    view.bubble(draw, WHITE)
    view.dots(draw, INDIGO)
    # Notification dot with a 0.025S indigo ring around it.
    draw.ellipse(view.circle(0.74, 0.30, 0.10), fill=INDIGO)
    draw.ellipse(view.circle(0.74, 0.30, 0.075), fill=GREEN)

    mask = Image.new("L", (view.big, view.big), 0)
    mask_draw = ImageDraw.Draw(mask)
    edge = [0, 0, view.big - 1, view.big - 1]
    if maskable:
        mask_draw.rectangle(edge, fill=255)
    else:
        mask_draw.rounded_rectangle(edge, radius=0.22 * view.big, fill=255)

    img = colour.resize((size, size), Image.Resampling.LANCZOS)
    img.putalpha(mask.resize((size, size), Image.Resampling.LANCZOS))
    return img


def draw_badge(size=96):
    # Bubble and tail span x 0.24 to 0.76 and y 0.28 to 0.76. Scale so the
    # width becomes 80% of the canvas, centred on the bounding box.
    view = View(size, k=0.8 / 0.52, bx=0.5, by=0.52)
    mask = Image.new("L", (view.big, view.big), 0)
    draw = ImageDraw.Draw(mask)
    view.bubble(draw, 255)
    view.dots(draw, 0)  # cut-out holes

    alpha = mask.resize((size, size), Image.Resampling.LANCZOS)
    img = Image.new("RGBA", (size, size), (*WHITE, 255))
    img.putalpha(alpha)
    return img


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    draw_app_icon(192).save(OUT / "icon-192.png")
    draw_app_icon(512).save(OUT / "icon-512.png")
    draw_app_icon(512, maskable=True).save(OUT / "maskable-512.png")
    draw_badge(96).save(OUT / "badge-96.png")


if __name__ == "__main__":
    main()
