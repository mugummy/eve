"""Eve 앱 아이콘을 만든다 (직접 그림, 저작권 문제 없음).

남색 둥근 사각형 + 달(대시보드의 달) + 작은 반짝임(AI).
결과: assets/icon/eve-1024.png, eve.ico (Windows), eve.icns (macOS), eve-64.png (창 아이콘)
실행: python3 tools/make_icon.py  (Pillow 필요)
"""
from PIL import Image, ImageDraw, ImageFilter

S = 1024
OUT = "assets/icon"


def rounded_mask(size, r):
    m = Image.new("L", (size, size), 0)
    ImageDraw.Draw(m).rounded_rectangle([0, 0, size - 1, size - 1], r, fill=255)
    return m


def icon():
    pad = 100  # macOS 아이콘 격자: 824 상자 안에 그린다
    box = S - 2 * pad
    # 바탕: 위는 짙은 남색, 아래는 푸른 빛
    bg = Image.new("RGB", (box, box))
    top, bottom = (16, 20, 44), (44, 70, 150)
    for y in range(box):
        t = y / (box - 1)
        c = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3))
        ImageDraw.Draw(bg).line([(0, y), (box, y)], fill=c)
    card = Image.new("RGBA", (box, box))
    card.paste(bg, (0, 0), rounded_mask(box, 185))
    d = ImageDraw.Draw(card)
    # 달: 은은한 빛 + 흰 원
    cx, cy, r = box * 0.5, box * 0.47, box * 0.25
    glow = Image.new("RGBA", (box, box))
    ImageDraw.Draw(glow).ellipse([cx - r * 1.55, cy - r * 1.55, cx + r * 1.55, cy + r * 1.55], fill=(170, 195, 255, 90))
    glow = glow.filter(ImageFilter.GaussianBlur(box * 0.06))
    card = Image.alpha_composite(card, glow)
    d = ImageDraw.Draw(card)
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(242, 245, 255, 255))
    # 초승달 그림자 (오른쪽 위로 비켜 난 원을 바탕색으로)
    sh = Image.new("RGBA", (box, box))
    ImageDraw.Draw(sh).ellipse([cx - r * 0.55, cy - r * 1.18, cx + r * 1.45, cy + r * 0.82], fill=(30, 40, 84, 255))
    moon_mask = Image.new("L", (box, box), 0)
    ImageDraw.Draw(moon_mask).ellipse([cx - r, cy - r, cx + r, cy + r], fill=255)
    card.paste(sh, (0, 0), Image.composite(sh.split()[3], Image.new("L", (box, box), 0), moon_mask))
    # 반짝임 (네 갈래 별)
    d = ImageDraw.Draw(card)
    sx, sy, sr = box * 0.72, box * 0.28, box * 0.085
    w = sr * 0.22
    d.polygon([(sx, sy - sr), (sx + w, sy - w), (sx + sr, sy), (sx + w, sy + w), (sx, sy + sr), (sx - w, sy + w),
               (sx - sr, sy), (sx - w, sy - w)], fill=(255, 255, 255, 240))
    # 바닥의 산 능선 (대시보드 느낌)
    ridge = [(0, box * 0.84), (box * 0.18, box * 0.76), (box * 0.33, box * 0.81), (box * 0.52, box * 0.72),
             (box * 0.7, box * 0.8), (box * 0.86, box * 0.74), (box, box * 0.8), (box, box), (0, box)]
    hills = Image.new("RGBA", (box, box))
    ImageDraw.Draw(hills).polygon(ridge, fill=(12, 16, 36, 235))
    hills.putalpha(Image.composite(hills.split()[3], Image.new("L", (box, box), 0), rounded_mask(box, 185)))
    card = Image.alpha_composite(card, hills)
    out = Image.new("RGBA", (S, S))
    # 그림자
    shadow = Image.new("RGBA", (S, S))
    ImageDraw.Draw(shadow).rounded_rectangle([pad, pad + 18, S - pad, S - pad + 18], 185, fill=(0, 0, 0, 110))
    out = Image.alpha_composite(out, shadow.filter(ImageFilter.GaussianBlur(22)))
    out.paste(card, (pad, pad), card)
    return out


if __name__ == "__main__":
    im = icon()
    im.save(f"{OUT}/eve-1024.png")
    im.resize((64, 64), Image.LANCZOS).save(f"{OUT}/eve-64.png")
    im.save(f"{OUT}/eve.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    im.save(f"{OUT}/eve.icns")
    print("ok")
