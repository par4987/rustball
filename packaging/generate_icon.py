#!/usr/bin/env python3
"""Genera el emblema de Rustball (icon.ico para Windows y PNG para Linux).

El dibujo es vectorial con Pillow: una cancha nocturna con el balón en el
círculo central. Se genera a 1024 px y se reduce con LANCZOS para que los
tamaños chicos del .ico queden legibles.

Uso:
    python packaging/generate_icon.py
"""

from pathlib import Path

from PIL import Image, ImageDraw

HERE = Path(__file__).resolve().parent
S = 1024

# Paleta tomada de las capturas del juego (verde cancha, blanco líneas).
BG = (7, 30, 15, 255)
STRIPE_A = (15, 78, 38, 255)
STRIPE_B = (10, 60, 28, 255)
LINE = (236, 245, 238, 255)
BALL = (244, 248, 244, 255)
DARK = (18, 26, 22, 255)


def rounded_mask(size: int, radius: int) -> Image.Image:
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        [4, 4, size - 5, size - 5], radius=radius, fill=255
    )
    return mask


def draw_pitch(d: ImageDraw.ImageDraw) -> None:
    # Franjas de césped.
    stripes = 8
    w = S / stripes
    for i in range(stripes):
        color = STRIPE_A if i % 2 == 0 else STRIPE_B
        d.rectangle([i * w, 0, (i + 1) * w, S], fill=color)
    # Línea media y círculo central.
    d.rectangle([S / 2 - 6, 0, S / 2 + 6, S], fill=LINE)
    r = 300
    d.ellipse([S / 2 - r, S / 2 - r, S / 2 + r, S / 2 + r], outline=LINE, width=12)
    # Áreas grandes a los costados.
    box_w, box_h = 190, 470
    d.rectangle([-40, (S - box_h) / 2, box_w, (S + box_h) / 2], outline=LINE, width=12)
    d.rectangle(
        [S - box_w, (S - box_h) / 2, S + 40, (S + box_h) / 2], outline=LINE, width=12
    )


def draw_ball(d: ImageDraw.ImageDraw) -> None:
    cx = cy = S / 2
    R = 218
    d.ellipse([cx - R, cy - R, cx + R, cy + R], fill=BALL, outline=DARK, width=14)

    # Pentágono central.
    import math

    def poly(cx, cy, r, n, rot):
        return [
            (cx + r * math.cos(rot + 2 * math.pi * i / n),
             cy + r * math.sin(rot + 2 * math.pi * i / n))
            for i in range(n)
        ]

    pent = poly(cx, cy, 88, 5, -math.pi / 2)
    d.polygon(pent, fill=DARK)
    # Radios desde cada vértice hasta el borde del balón.
    for px, py in pent:
        dx, dy = px - cx, py - cy
        norm = math.hypot(dx, dy)
        d.line(
            [px, py, cx + dx / norm * (R - 6), cy + dy / norm * (R - 6)],
            fill=DARK,
            width=10,
        )
    # Parches exteriores entre radios: pentágonos chicos orientados hacia afuera.
    for i in range(5):
        a = -math.pi / 2 + math.pi / 5 + 2 * math.pi * i / 5
        x = cx + math.cos(a) * 160
        y = cy + math.sin(a) * 160
        d.polygon(poly(x, y, 30, 5, a + math.pi / 2), fill=DARK)


def main() -> None:
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    draw_pitch(d)
    draw_ball(d)

    # Sombra interior y borde del emblema.
    mask = rounded_mask(S, 210)
    out = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    out.paste(img, (0, 0), mask)
    border = ImageDraw.Draw(out)
    border.rounded_rectangle(
        [4, 4, S - 5, S - 5], radius=210, outline=(3, 16, 8, 255), width=10
    )

    HERE.mkdir(parents=True, exist_ok=True)
    (HERE / "linux").mkdir(exist_ok=True)
    small = out.resize((256, 256), Image.LANCZOS)
    small.save(HERE / "linux" / "rustball.png")
    small.save(
        HERE / "icon.ico",
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print(f"ok: {HERE / 'icon.ico'}")
    print(f"ok: {HERE / 'linux' / 'rustball.png'}")


if __name__ == "__main__":
    main()
