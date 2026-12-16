"""安裝精靈的圖片。

    python installer/images/build.py

用無介面的 Microsoft Edge 把 assets/brand 的 SVG 畫成點陣圖，再用 Pillow 存成 24 位元 BMP，放在這個資料夾。
需要 Windows、Microsoft Edge、Python 3 與 Pillow。同一台電腦重跑，產出的檔案位元組相同。

- small-<DPI>.bmp：右上角的標誌小圖，淺色（白底）。
- small-dark-<DPI>.bmp：同一張小圖的深色版（Inno Setup 6.6 以上的深色模式），標誌方塊外框描一圈 #3a4250。
- large-<DPI>.bmp：完成頁左側的大圖，深色與淺色共用。

DPI 是 100、125、150、175、200、225、250。

小圖的尺寸照 Inno Setup 6.2.2 說明文件的建議，不是正方形，而 6.4 起的小圖區域是正方形、大小也不同，
所以 piculet.iss 在 [Code] 裡讓小圖只置中、不縮放（WizardSmallBitmapImage.Stretch := False），標誌就不會變形；
區域比圖大的部分由精靈用 WizardSmallImageBackColor 補上，和圖的底色相同。標誌四周留的邊夠寬，
圖比區域略大而被裁掉時，也只會裁到邊。

大圖的尺寸照 Inno Setup 7 說明文件 WizardImageFile 在預設設定下各 DPI 的區域大小。區域永遠是 164:314，
圖也是這個比例，所以大圖照 Inno 預設縮放時只是等比例放大縮小，不會變形。
"""

import subprocess
import tempfile
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
BRAND = HERE.parent.parent / "assets" / "brand"
EDGE = Path("C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe")

# 精靈標題區的底色。淺色的 modern 精靈是白色（windows11 樣式由 WizardBackColor 設成白色）；
# 深色取自 Inno Setup 7 說明文件 WizardStyle 的 modern dark 截圖（說明文件寫 modern dark 與 modern dark windows11 相同）。
BACKGROUND = "#ffffff"
DARK_BACKGROUND = "#2b2b2b"
# 深色版標誌方塊的外框，100% 時 1px，其他 DPI 等比例。
DARK_OUTLINE = "#3a4250"
# 大圖：整張純色深底，標誌與白色字標。
LARGE_BACKGROUND = "#12161c"
WORDMARK_COLOR = "#f2f5fa"

# 小圖：標誌（含 SVG 本身約 4.5% 的留白）占短邊的比例。
LOGO_SHARE = 0.84
# (DPI 百分比, 寬, 高)，取自 Inno Setup 6.2.2 說明文件的 [Setup]: WizardSmallImageFile。
SIZES = [(100, 55, 55), (125, 64, 68), (150, 83, 80), (175, 92, 97), (200, 110, 106), (225, 119, 123), (250, 138, 140)]
# (DPI 百分比, 寬, 高)，取自 Inno Setup 7 說明文件的 [Setup]: WizardImageFile（6.6 起的預設設定）。
LARGE_SIZES = [(100, 202, 386), (125, 269, 515), (150, 336, 643), (175, 403, 772), (200, 430, 824), (225, 498, 953),
               (250, 534, 1022)]
GAP = 8

# logo.svg 的方塊（含外框）占 viewBox 256 的 10–246；wordmark.svg 的 viewBox 是 0 -2 56 16，字的頂端在 y=-1。
LOGO_VIEW, LOGO_INK = 256, 236
MARK_VIEW_W, MARK_VIEW_H, MARK_INK_TOP = 56, 16, 1
ORIGINAL_OUTLINE = 'stroke="#2c333e" stroke-width="3"'
ORIGINAL_MARK_COLOR = 'stroke="#e9edf4"'


def logo_size(width, height):
    """小圖的標誌邊長：不超過短邊的 LOGO_SHARE，並讓短邊兩側的留白一樣寬。"""
    short = min(width, height)
    size = int(short * LOGO_SHARE)
    if (short - size) % 2:
        size -= 1
    return size


def sized(svg, width, height):
    return svg.replace("<svg ", f'<svg width="{width}" height="{height}" ', 1)


def placed(left, top, svg):
    return f'<div style="position:absolute; left:{left}px; top:{top}px">{svg}</div>'


def shoot(tmp, name, background, width, height, body):
    """把一頁畫成圖。"""
    page, png = tmp / f"{name}.html", tmp / f"{name}.png"
    page.write_text(f"<!doctype html><meta charset=utf-8><style>html, body {{ margin: 0; background: {background}; }}"
                    f" svg {{ display: block; }}</style>" + body, encoding="utf-8")
    subprocess.run(
        [str(EDGE), "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--disable-extensions",
         "--force-device-scale-factor=1", "--default-background-color=ffffffff", f"--user-data-dir={tmp / 'edge'}",
         f"--window-size={width},{height}", f"--screenshot={png}", page.as_uri()],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120, check=True,
    )
    with Image.open(png) as shot:
        sheet = shot.convert("RGB")
    if sheet.size != (width, height):
        raise SystemExit(f"Edge 的截圖是 {sheet.size}，應該是 {(width, height)}")
    return sheet


def small_sheet(logo, dark):
    """小圖排成一列：每張的標誌置中。dark 時方塊外框換成 DARK_OUTLINE。"""
    tiles, body, x = [], [], 0
    for percent, width, height in SIZES:
        size = logo_size(width, height)
        svg = logo
        if dark:
            # 外框在 100% 時 1px：換算成 viewBox 的單位。
            stroke = percent / 100 * LOGO_VIEW / size
            svg = svg.replace(ORIGINAL_OUTLINE, f'stroke="{DARK_OUTLINE}" stroke-width="{stroke:.4f}"', 1)
        body.append(f'<div style="position:absolute; left:{x + (width - size) // 2}px; top:{(height - size) // 2}px;'
                    f' width:{size}px; height:{size}px">{sized(svg, size, size)}</div>')
        tiles.append((percent, x, width, height))
        x += width + GAP
    return tiles, x, max(height for _, _, height in SIZES), "".join(body)


def large_sheet(logo, mark):
    """大圖排成一列：標誌水平置中、中心在 38% 高，寬約為圖寬的 46%；下方隔圖寬的 10% 放寬 56% 的字標。"""
    tiles, body, x = [], [], 0
    for percent, width, height in LARGE_SIZES:
        logo_box = round(width * 0.46 * LOGO_VIEW / LOGO_INK)
        logo_top = round(height * 0.38 - logo_box / 2)
        ink_bottom = logo_top + logo_box / 2 + logo_box * LOGO_INK / LOGO_VIEW / 2
        mark_w = round(width * 0.56)
        mark_h = round(mark_w * MARK_VIEW_H / MARK_VIEW_W)
        mark_top = round(ink_bottom + width * 0.10 - mark_h * MARK_INK_TOP / MARK_VIEW_H)
        body.append(placed(x + (width - logo_box) // 2, logo_top, sized(logo, logo_box, logo_box)))
        body.append(placed(x + (width - mark_w) // 2, mark_top, sized(mark, mark_w, mark_h)))
        tiles.append((percent, x, width, height))
        x += width + GAP
    return tiles, x, max(height for _, _, height in LARGE_SIZES), "".join(body)


def save(sheet, tiles, prefix):
    for percent, left, width, height in tiles:
        path = HERE / f"{prefix}-{percent}.bmp"
        sheet.crop((left, 0, left + width, height)).save(path, format="BMP")
        print(f"{path.relative_to(HERE.parent.parent)}  {width}x{height}")


def main():
    logo = (BRAND / "logo.svg").read_text(encoding="utf-8").strip()
    mark = (BRAND / "wordmark.svg").read_text(encoding="utf-8").strip()
    assert logo.startswith("<svg ") and logo.count(ORIGINAL_OUTLINE) == 1, "logo.svg 和預期的不一樣"
    assert mark.startswith("<svg ") and mark.count(ORIGINAL_MARK_COLOR) == 1, "wordmark.svg 和預期的不一樣"
    mark = mark.replace(ORIGINAL_MARK_COLOR, f'stroke="{WORDMARK_COLOR}"')

    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        tiles, width, height, body = small_sheet(logo, dark=False)
        save(shoot(tmp, "small", BACKGROUND, width, height, body), tiles, "small")
        tiles, width, height, body = small_sheet(logo, dark=True)
        save(shoot(tmp, "small-dark", DARK_BACKGROUND, width, height, body), tiles, "small-dark")
        tiles, width, height, body = large_sheet(logo, mark)
        save(shoot(tmp, "large", LARGE_BACKGROUND, width, height, body), tiles, "large")


if __name__ == "__main__":
    main()
