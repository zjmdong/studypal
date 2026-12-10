#!/usr/bin/env python3
"""Draws the pictures of the golden question set (tests/golden/images/).

Every picture is synthetic: printed problem text and simple line drawings rendered by
this script, with a slight tilt and a paper tint. No photos, people or desks. Each file
stays under 100 KB.

    python scripts/golden-images.py

Needs Pillow and a font with Chinese glyphs (Microsoft YaHei, SimHei, PingFang, Noto
Sans CJK or Noto Sans SC). Pass --font <path> to choose one. The output is
deterministic for a given font.

Kinds of picture:
  <name>-page.jpg   a whole sheet, with the app's red crosshair at the fingertip
  <name>-roi.jpg    the close-up around the fingertip (no crosshair, as the app sends)
  <name>.jpg        a photo-like attachment (tilted, tinted, no crosshair)
"""

import argparse
import math
import random
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "tests" / "golden" / "images"
LIMIT = 100 * 1024

FONTS = [
    "C:/Windows/Fonts/msyh.ttc",
    "C:/Windows/Fonts/simhei.ttf",
    "C:/Windows/Fonts/NotoSansSC-VF.ttf",
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
]


def find_font(chosen):
    for path in [chosen] if chosen else FONTS:
        if path and Path(path).exists():
            return path
    sys.exit("no font with Chinese glyphs found; pass --font <path>")


# Each sheet: lines of text, an optional drawing, and which line the finger points at.
SHEETS = {
    "linear": {
        "lines": ["一、解方程", "1. 3(x + 2) = 15", "   3x + 2 = 15", "   3x = 13", "   x = 13/3"],
        "point": 2,
    },
    "quadratic": {
        "lines": ["二、解下列方程", "1. x² - 5x + 6 = 0", "2. 2x² + 3x - 2 = 0", "3. x² - 4x + 1 = 0"],
        "point": 2,
    },
    "fraction": {
        "lines": ["计算", "1. 2/3 + 3/4 = 5/7", "2. 5/6 - 1/4 = ?", "3. (1/2) × (4/5) = ?"],
        "point": 1,
    },
    "inequality": {
        "lines": ["解不等式", "-2x + 3 > 7", "-2x > 4", "x > -2"],
        "point": 3,
    },
    "geometry": {
        "lines": ["如图，在 △ABC 中，∠C = 90°，", "AC = 3，BC = 4，求 AB 和 sin A。"],
        "drawing": "triangle",
    },
    "sequence": {
        "lines": ["等差数列 {an} 中，a1 = 2，a5 = 14，", "(1) 求公差 d；", "(2) 求前 10 项和 S10。"],
    },
    "pdf-page": {
        "lines": ["第 1 页  一元二次方程", "例 1  用配方法解 x² + 6x - 7 = 0", "解：x² + 6x = 7", "    (x + 3)² = 16"],
    },
    "incline": {
        "lines": ["如图，质量为 m 的物块静止在倾角为 θ 的斜面上，", "画出物块的受力示意图。"],
        "drawing": "incline",
        "point": 1,
    },
    "circuit": {
        "lines": ["如图电路，电源电压 6 V，R1 = 2 Ω，R2 = 4 Ω，", "求通过 R1 的电流和 R2 两端的电压。"],
        "drawing": "circuit",
    },
    "projectile": {
        "lines": ["平抛运动", "小球从 20 m 高处以 10 m/s 水平抛出，", "g 取 10 m/s²，求落地时间和水平位移。"],
        "point": 2,
    },
    "mole": {
        "lines": ["化学计算", "1. 4.4 g CO2 的物质的量是多少？", "2. 标准状况下它的体积是多少升？"],
        "point": 1,
    },
    "grammar": {
        "lines": ["Choose the correct form.", "1. She ___ (go) to school every day.", "   She go to school every day.", "2. They ___ (play) football now."],
        "point": 2,
    },
    "translate": {
        "lines": ["Translate into English.", "1. 我每天早上七点起床。", "2. 他昨天没有去图书馆。"],
        "point": 1,
    },
    "factor": {
        "lines": ["Factorise.", "1. x² - 5x + 6", "2. x² - 9", "3. 2x² + 7x + 3"],
        "point": 1,
    },
    "kinematics2": {
        "lines": ["汽车以 2 m/s² 的加速度由静止开始做匀加速直线运动，", "求 5 s 末的速度和 5 s 内的位移。"],
        "point": 1,
    },
    "page-two": {
        "lines": ["三、应用题", "某商品原价 80 元，打八折后再降价 4 元，", "现价多少元？"],
        "point": 1,
    },
}


def draw_triangle(d, box):
    x, y, w, h = box
    c, a, b = (x + 40, y + h - 30), (x + 40, y + 30), (x + w - 60, y + h - 30)
    d.line([a, b, c, a], fill=(30, 30, 30), width=3)
    d.rectangle([c[0], c[1] - 18, c[0] + 18, c[1]], outline=(30, 30, 30), width=2)
    return [("A", (a[0] - 30, a[1] - 10)), ("B", (b[0] + 8, b[1] - 10)), ("C", (c[0] - 30, c[1] - 10))]


def draw_incline(d, box):
    x, y, w, h = box
    base = [(x + 30, y + h - 30), (x + w - 40, y + h - 30), (x + w - 40, y + 40)]
    d.polygon(base, outline=(30, 30, 30), width=3)
    angle = math.atan2(h - 70, w - 70)
    cx, cy = x + w * 0.6, y + h - 30 - (w * 0.6 - 30) * math.tan(angle)
    s = 34
    pts = []
    for dx, dy in [(-s, 0), (s, 0), (s, -2 * s), (-s, -2 * s)]:
        rx = dx * math.cos(angle) + dy * math.sin(angle)
        ry = -dx * math.sin(angle) + dy * math.cos(angle)
        pts.append((cx + rx, cy + ry))
    d.polygon(pts, outline=(30, 30, 30), width=3)
    return [("θ", (x + 80, y + h - 62)), ("m", (cx - 8, cy - 2 * s))]


def draw_circuit(d, box):
    x, y, w, h = box
    l, r, t, b = x + 40, x + w - 40, y + 30, y + h - 30
    d.rectangle([l, t, r, b], outline=(30, 30, 30), width=3)
    for i, label in enumerate(["R1", "R2"]):
        rx = l + (r - l) * (0.3 + 0.35 * i)
        d.rectangle([rx - 30, t - 12, rx + 30, t + 12], fill=(250, 250, 245), outline=(30, 30, 30), width=3)
    mid = (l + r) / 2
    d.rectangle([mid - 6, b - 22, mid + 6, b + 22], fill=(250, 250, 245))
    d.line([(mid - 8, b - 20), (mid - 8, b + 20)], fill=(30, 30, 30), width=3)
    d.line([(mid + 8, b - 10), (mid + 8, b + 10)], fill=(30, 30, 30), width=5)
    return [("R1", (l + (r - l) * 0.3 - 14, t - 50)), ("R2", (l + (r - l) * 0.65 - 14, t - 50)), ("6 V", (mid - 20, b + 26))]


DRAWINGS = {"triangle": draw_triangle, "incline": draw_incline, "circuit": draw_circuit}


def render(sheet, font_path, rng):
    """The sheet on paper: (image, fingertip point or None)."""
    w, h = 960, 680
    tint = (246 + rng.randint(-4, 4), 243 + rng.randint(-4, 4), 232 + rng.randint(-6, 4))
    img = Image.new("RGB", (w, h), tint)
    d = ImageDraw.Draw(img)
    font = ImageFont.truetype(font_path, 34)
    small = ImageFont.truetype(font_path, 28)
    for gy in range(110, h, 52):  # faint ruled lines
        d.line([(40, gy), (w - 40, gy)], fill=(215, 220, 228), width=1)
    y = 60
    point = None
    for i, line in enumerate(sheet["lines"]):
        d.text((70, y), line, font=font, fill=(25, 25, 35))
        if sheet.get("point") == i:
            length = d.textlength(line, font=font)
            point = (70 + int(min(length, 520) * 0.6), y + 20)
        y += 58
    if "drawing" in sheet:
        labels = DRAWINGS[sheet["drawing"]](d, (120, y + 10, 560, h - y - 40))
        for text, pos in labels:
            d.text(pos, text, font=small, fill=(25, 25, 35))
    return img, point


def crosshair(img, point):
    d = ImageDraw.Draw(img)
    x, y = point
    red = (230, 30, 30)
    d.ellipse([x - 16, y - 16, x + 16, y + 16], outline=red, width=3)
    d.line([(x - 26, y), (x + 26, y)], fill=red, width=3)
    d.line([(x, y - 26), (x, y + 26)], fill=red, width=3)


def tilt(img, rng, degrees):
    angle = rng.uniform(-degrees, degrees)
    bg = img.getpixel((5, 5))
    return img.rotate(angle, resample=Image.BICUBIC, expand=False, fillcolor=bg)


def save(img, path):
    for quality in (78, 70, 62, 54, 46):
        img.save(path, "JPEG", quality=quality, optimize=True)
        if path.stat().st_size <= LIMIT:
            return
    sys.exit(f"{path.name} stays over 100 KB")


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--font")
    args = parser.parse_args()
    font_path = find_font(args.font)
    OUT.mkdir(parents=True, exist_ok=True)
    for old in OUT.glob("*.jpg"):
        old.unlink()
    rng = random.Random(20261210)
    for name, sheet in SHEETS.items():
        img, point = render(sheet, font_path, rng)
        if point:
            page = img.copy()
            crosshair(page, point)
            save(tilt(page, rng, 2.0), OUT / f"{name}-page.jpg")
            x, y = point
            roi = img.crop((max(0, x - 240), max(0, y - 120), min(img.width, x + 240), min(img.height, y + 120)))
            save(roi.resize((roi.width * 3 // 2, roi.height * 3 // 2), Image.LANCZOS), OUT / f"{name}-roi.jpg")
        else:
            save(tilt(img, rng, 4.0), OUT / f"{name}.jpg")
    for path in sorted(OUT.glob("*.jpg")):
        print(f"{path.relative_to(ROOT).as_posix()}  {path.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
