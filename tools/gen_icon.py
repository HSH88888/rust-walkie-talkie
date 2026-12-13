#!/usr/bin/env python3
"""Draw the launcher icon for both apps (server = green, client = blue).

    python3 tools/gen_icon.py
"""
import os

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def icon(size, accent, antenna_dot):
    s = size * 4
    img = Image.new("RGBA", (s, s), (11, 15, 20, 255))
    d = ImageDraw.Draw(img)

    # rounded body
    bx0, by0, bx1, by1 = s * 0.24, s * 0.30, s * 0.76, s * 0.86
    d.rounded_rectangle([bx0, by0, bx1, by1], radius=s * 0.12, fill=accent)

    # antenna
    ax = s * 0.66
    d.rounded_rectangle([ax - s * 0.025, s * 0.12, ax + s * 0.025, s * 0.32],
                        radius=s * 0.03, fill=accent)
    d.ellipse([ax - s * 0.045, s * 0.06, ax + s * 0.045, s * 0.15], fill=antenna_dot)

    # speaker grille
    for i in range(4):
        yy = by0 + s * 0.10 + i * s * 0.055
        d.rounded_rectangle([bx0 + s * 0.07, yy, bx1 - s * 0.24, yy + s * 0.022],
                            radius=s * 0.01, fill=(9, 12, 16, 255))

    # PTT key
    d.rounded_rectangle([bx1 - s * 0.17, by0 + s * 0.28, bx1 - s * 0.05, by0 + s * 0.52],
                        radius=s * 0.04, fill=(9, 12, 16, 255))

    return img.resize((size, size), Image.LANCZOS)


def main():
    targets = [
        ("app/res-server", (46, 211, 160, 255), (242, 169, 59, 255)),
        ("app/res-client", (72, 152, 255, 255), (46, 211, 160, 255)),
    ]
    for res, accent, dot in targets:
        for folder, size in [("mipmap-hdpi", 72), ("mipmap-xxhdpi", 144), ("mipmap-xxxhdpi", 192)]:
            path = os.path.join(HERE, res, folder)
            os.makedirs(path, exist_ok=True)
            icon(size, accent, dot).save(os.path.join(path, "ic_launcher.png"))
            print("wrote", os.path.join(path, "ic_launcher.png"))


if __name__ == "__main__":
    main()
