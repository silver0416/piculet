"""README 的動畫（demo-*.gif）：擷取、連續翻譯、覆蓋原文、翻譯記憶。由 build.py 呼叫。

畫面不是即時錄的：`ui_preview --follow` 停在指定的一步，一步拍一張，再照時間表一格一格合成，每次產生的結果都一樣。
場景以 1520×1120 設計（和連續翻譯的圖相同），縮成 0.75 倍畫；程式的視窗直接用這個大小拍，文字不經過縮放。
"""

import math
import struct
from collections import Counter
from io import BytesIO

from common import *

DEMOS = ["demo-capture", "demo-continuous", "demo-overlay", "demo-memory"]

TICK = 80  # 一格幾毫秒（12.5 fps）
ZOOM = 0.75
SIZE = (1140, 840)
SCREEN = (36, 99, 1068, 705)  # 舞台上當作螢幕的那一塊：x、y、寬、高
UI = 1.5  # 字幕的縮放
COLORS = 255  # 再加一格透明
MARK = "#f0b429"  # 說明用的標示（翻譯記憶的同一個名字）
KEYS_DOWN = f'<style>.key {{ background: {PRIMARY}; border-color: {PRIMARY}; color: {PANEL}; }}</style>'

STAGE_CSS = f"""<style>
.stage {{ width: 1520px; height: 1120px; border-radius: 0; zoom: {ZOOM}; }}
.keys {{ left: 48px; top: 40px; }}
.screen {{ position: relative; width: 1424px; height: 940px; overflow: hidden; zoom: {ZOOM}; }}
</style>"""


# ---------------------------------------------------------------- 文字

# 日文介面的畫面是英文，其他語言的畫面是日文。
CAPTION = {
    "zh-TW": "請將感測器支架安裝於平坦地面，並與建築物及樹木保持至少十公尺的距離。鄰近的障礙物會減弱風速並遮蔽溫度感測器，降低測量的準確度。",
    "zh-CN": "请将传感器支架安装在平坦的地面上，并与建筑物和树木保持至少十米的距离。附近的障碍物会减弱风速并遮挡温度传感器，降低测量的准确度。",
    "ja": DOCS["ja"]["body"][0],
    "en": DOCS["en"]["body"][0],
}
# 框選畫面上方的提示（src/state.rs、crates/st-platform/src/region.rs）。
PICK_HINT = {
    "zh-TW": "選取擷取範圍　Esc 取消",
    "zh-CN": "选择截取区域　按 Esc 取消",
    "ja": "キャプチャ範囲を選択　Esc でキャンセル",
    "en": "Select the capture region   Esc to cancel",
}
KEEPER = {"ja": "灯台守", "en": "Lighthouse Keeper"}
LINES = {
    "ja": ["ここから先は、誰も戻ってこなかった。", "それでも行くのか？", "ならば、この地図を持っていけ。"],
    "en": ["No one has ever come back from beyond this point.", "Will you go anyway?", "Then take this map with you."],
    "zh-TW": ["從這裡再往前，沒有人回來過。", "即使如此，你還是要去嗎？", "那麼，把這張地圖帶走吧。"],
    "zh-CN": ["从这里再往前，没有人回来过。", "即使如此，你还是要去吗？", "那么，把这张地图带走吧。"],
}
# 覆蓋原文：按下「港の地図を見る」之後的畫面。
MAP_TEXT = {
    "ja": dict(title="港の地図", light="灯台", lounge="待合室", pier="第三桟橋", back="戻る"),
    "en": dict(title="Harbor Map", light="Lighthouse", lounge="Lounge", pier="Pier 3", back="Back"),
}
MEMORY_TITLE = {"zh-TW": "翻譯記憶", "zh-CN": "翻译记忆", "ja": "翻訳メモリ", "en": "Translation memory"}
# 翻譯記憶：兩段不同的劇情提到同一個地名。[ ] 裡是那個名字，和 ui_preview 的 `showcase_memory` 一致。
TERM = {
    "ja": [("第二章", "灯台守", "[潮待ち岬]の灯は、まだ消えていない。"), ("第七章", "ミオ", "夜が明けたら、[潮待ち岬]へ行こう。")],
    "en": [("Chapter 2", "Lighthouse Keeper", "The light on [Tidewait Cape] is still burning."),
           ("Chapter 7", "Mio", "Let’s go to [Tidewait Cape] at daybreak.")],
    "zh-TW": ["[待潮岬]的燈火，尚未熄滅。", "天亮之後，我們去[待潮岬]吧。"],
    "zh-CN": ["[待潮岬]的灯火，尚未熄灭。", "天亮之后，我们去[待潮岬]吧。"],
}


# ---------------------------------------------------------------- 影片

class Film:
    """一格一格加進來，最後存成 GIF。時間以格計。"""

    def __init__(self):
        self.frames = []  # [畫面, 幾格]

    def add(self, image, ticks=1):
        image = image.convert("RGB")
        if self.frames and self.frames[-1][0].tobytes() == image.tobytes():
            self.frames[-1][1] += ticks
        else:
            self.frames.append([image, ticks])

    def save(self, path):
        images = [image for image, _ in self.frames]
        palette = shared_palette(images)
        corners = Image.new("L", SIZE)
        ImageDraw.Draw(corners).rounded_rectangle((0, 0, SIZE[0] - 1, SIZE[1] - 1), 21, fill=255)
        outside = ImageChops.invert(corners)
        clear = COLORS  # 調色盤的最後一格是透明
        out = bytearray(b"GIF89a" + struct.pack("<HHBBB", *SIZE, 0xF7, 0, 0))
        out += bytes(v for color in palette for v in color).ljust(256 * 3, b"\0")
        out += b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00"  # 一直循環
        before = None
        for image, ticks in self.frames:
            now = indexed(image, palette)
            now.paste(clear, mask=outside)
            at, piece = (0, 0), now
            if before:
                changed = ImageChops.difference(now, before).point(lambda v: 255 if v else 0)
                box = changed.getbbox() or (0, 0, 1, 1)
                at, whole = box[:2], now.crop(box)
                # 沒變的地方留透明，通常比較小。
                sparse = Image.new("L", whole.size, clear)
                sparse.paste(whole, mask=changed.crop(box))
                piece = min((whole, sparse), key=lambda p: len(lzw(p)))
                if outside.crop(box).getbbox():
                    piece = sparse
            out += struct.pack("<BBBBHBB", 0x21, 0xF9, 4, 1 << 2 | 1, ticks * TICK // 10, clear, 0)
            out += struct.pack("<BHHHHB", 0x2C, *at, *piece.size, 0) + lzw(piece)
            before = now
        path.write_bytes(out + b";")
        seconds = sum(t for _, t in self.frames) * TICK / 1000
        print(f"{path.relative_to(ROOT)}  {SIZE[0]}x{SIZE[1]}  {len(out) / 1024:.0f} KB  {seconds:.1f} 秒  {len(images)} 格")


def lzw(image):
    """一張索引圖的 GIF 影像資料。"""
    buffer = BytesIO()
    image.save(buffer, "GIF", optimize=False, interlace=0)
    data = buffer.getvalue()
    at = 13 + (3 << (data[10] & 7) + 1 if data[10] & 0x80 else 0)
    while data[at] == 0x21:  # 略過擴充區塊
        at += 2
        while data[at]:
            at += data[at] + 1
        at += 1
    assert data[at] == 0x2C and not data[at + 9] & 0x80
    return data[at + 10:-1]


def shared_palette(images):
    """整支動畫共用的顏色：面積大的純色原樣保留，剩下的（文字邊緣）再歸併。不遞色，前後格才不會閃。"""
    count = Counter()  # 每個顏色在哪一格最多、有幾個像素：只出現一下子的東西也要畫對
    for image in images:
        for n, color in image.getcolors(1 << 24):
            count[color] = max(count[color], n)
    exact = [color for color, n in count.most_common(COLORS // 2) if n > 120]
    rest = [color for color, _ in count.most_common(60000) if color not in exact]
    if rest:
        # 每個顏色的份量取平方根：面積小的強調色也分得到位置。
        pixels = [color for color in rest for _ in range(max(1, min(64, math.isqrt(count[color]) // 4)))]
        strip = Image.new("RGB", (len(pixels), 1))
        strip.putdata(pixels)
        merged = strip.quantize(COLORS - len(exact), Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)
        colors = merged.getpalette()[:3 * (COLORS - len(exact))]
        exact += [tuple(colors[i:i + 3]) for i in range(0, len(colors), 3)]
    return exact[:COLORS]


def indexed(image, palette):
    holder = Image.new("P", (1, 1))
    holder.putpalette([v for color in palette for v in color] + list(palette[0]) * (256 - len(palette)))
    picked = image.quantize(palette=holder, dither=Image.Dither.NONE)
    return Image.frombytes("L", image.size, picked.tobytes()).point(lambda v: v if v < len(palette) else 0)


def ease(t):
    return t * t * (3 - 2 * t)


def ramp(ticks):
    """0 到 1（不含 0、含 1）的漸進。"""
    return [ease((i + 1) / ticks) for i in range(ticks)]


# ---------------------------------------------------------------- 程式的視窗

class Steps:
    """`ui_preview --follow`：換到某一步，等畫面停下來再拍。"""

    def __init__(self, tmp, args):
        self.file = tmp / "step.txt"
        self.file.write_text("", encoding="utf-8")
        self.step = None
        self.preview = Preview(tmp, [*args, "--follow", str(self.file)], PICULET_REDUCED_MOTION="1")

    def __enter__(self):
        return self

    def __exit__(self, *error):
        self.preview.__exit__(*error)

    def window(self, name):
        deadline = time.time() + 20
        while not (found := find_windows(self.preview.pid, WINDOWS[name])):
            if time.time() > deadline:
                raise SystemExit(f"找不到視窗：{name}")
            time.sleep(0.1)
        time.sleep(2.5)
        return found[0]

    def go(self, *step):
        self.file.write_text("\t".join(map(str, step)) + "\n", encoding="utf-8", newline="")

    def shoot(self, hwnd, *step, same=False):
        """換到這一步再拍。`same`：畫面可能和上一步一樣，不用等它改變。"""
        before = last = grab(hwnd)
        if step == self.step:  # 句子比步數短：有幾步的內容相同
            return before
        self.step = step
        self.go(*step)
        deadline = time.time() + (0.6 if same else 4)
        while time.time() < deadline:
            time.sleep(0.06)
            now = grab(hwnd)
            if now == last and now != before:
                return now
            last = now
        if not same:
            raise SystemExit(f"畫面沒有跟著換：{step}")
        return last


class Panel:
    """字幕面板。大小和程式裡一樣慢慢長，貼著下緣、水平置中；進行中的標示會轉。"""

    def __init__(self, x, bottom):
        self.x, self.bottom = x, bottom
        self.size = None
        self.turn = 0

    def draw(self, scene, shot):
        shot = trim(shot)
        if self.size is None:
            self.size = shot.size
        self.size = tuple(b if abs(b - a) < 3 else round(a + (b - a) * 0.5) for a, b in zip(self.size, shot.size))
        w, h = self.size
        radius = round(min(24 * UI, h / 2))
        flat = Image.new("RGB", shot.size, PANEL)
        flat.paste(shot, mask=rounded(shot, round(min(24 * UI, shot.height / 2))).getchannel("A"))
        self.spin(flat)
        face = Image.new("RGB", (w, h), PANEL)
        face.paste(flat)
        at = (round(self.x - w / 2), self.bottom - h)
        scene.paste(rounded(face, radius, BORDER_STRONG, 2), at, rounded(face, radius))
        return at

    def spin(self, flat):
        """把轉圈的標示轉一個角度（減少動態效果時它停著不動）。完成與連續翻譯的標示是對稱的，不用管。"""
        left, size = round(24 * UI), round(22 * UI)
        box = (left - 4, round(16 * UI), left + size, round(16 * UI) + round(33 * UI))
        icon = flat.crop(box)
        blue = ImageChops.difference(icon, Image.new("RGB", icon.size, PRIMARY)).convert("L").point(lambda v: 255 if v < 40 else 0)
        if not (ink := blue.getbbox()):
            return
        middle = ((ink[0] + ink[2] - 1) / 2, (ink[1] + ink[3] - 1) / 2)
        if not self.busy:
            return
        self.turn -= 40
        flat.paste(icon.rotate(self.turn, Image.Resampling.BICUBIC, center=middle, fillcolor=PANEL), box)

    busy = False


# ---------------------------------------------------------------- 場景

def draw(tmp, html, w, h):
    """畫一頁。文字用灰階平滑：ClearType 的彩色邊緣在 GIF 裡會變成雜色。"""
    return render(tmp, html, w, h, "--disable-lcd-text")


def stage(tmp, names, extra="", css=""):
    """舞台：上排是快捷鍵，下面留給螢幕。"""
    html = f'{STAGE_CSS}{css}<div class="stage"><div class="keys">{keys(*names)}</div>{extra}</div>'
    return draw(tmp, html, *SIZE).convert("RGB")


def on_stage(base, screen):
    out = base.copy()
    x, y, w, h = SCREEN
    out.paste(screen, (x, y), rounded(screen, 12))
    return out


def sheet(tmp, cells, w, h, css=""):
    """一次畫好很多格一樣大的東西。"""
    rows = "".join(f'<div style="position:relative; width:{w}px; height:{h}px; overflow:hidden">{cell}</div>' for cell in cells)
    tall = draw(tmp, f"{STAGE_CSS}{css}{rows}", w, h * len(cells))
    return [tall.crop((0, h * i, w, h * (i + 1))) for i in range(len(cells))]


def typed(tmp, lang, text, steps, box, css=""):
    """對話框裡的台詞一個字一個字出現。`box` 是台詞那一塊的位置（螢幕上的像素），回傳 `steps` 張。"""
    x, y, w, h = box
    cells = []
    for i in range(1, steps + 1):
        n = round(len(text) * i / steps)
        cells.append(f'<div lang="{lang}" style="zoom:{ZOOM}; width:{w / ZOOM}px; height:{h / ZOOM}px; background:#0f1830; color:#fff;'
                     f' font-size:46px; line-height:64px">{text[:n]}<span style="visibility:hidden">{text[n:]}</span></div>')
    return [cell.convert("RGB") for cell in sheet(tmp, cells, w, h, css)]


CURSOR = """<svg width="40" height="40" viewBox="0 0 40 40" style="position:absolute; left:0; top:0">
<path d="M4 3v27l7-6 5 11 6-3-5-10h10z" fill="#ffffff" stroke="#14181e" stroke-width="2.5" stroke-linejoin="round"/></svg>"""
CROSS = """<svg width="40" height="40" viewBox="0 0 40 40" style="position:absolute; left:0; top:0">
<path d="M20 4v32M4 20h32" stroke="#14181e" stroke-width="6"/><path d="M20 5v30M5 20h30" stroke="#ffffff" stroke-width="2.5"/></svg>"""


def streamed(text, ticks):
    """逐字到達：每一格看得到幾個字。"""
    return [text[:math.ceil(len(text) * (i + 1) / ticks)] for i in range(ticks)]


# ---------------------------------------------------------------- 擷取到回應

def demo_capture(lang, tmp, film):
    doc = DOCS["ja" if lang == "en" else "en"]
    idle = stage(tmp, ("Ctrl", "Alt", "Space"))
    down = stage(tmp, ("Ctrl", "Alt", "Space"), css=KEYS_DOWN)

    def page(css=""):
        return draw(tmp, document(doc) + css, *SCREEN[2:]).convert("RGB")

    desk = page()
    # 第一段的位置：把它藏起來，看哪裡不一樣。
    ink = ImageChops.difference(desk, page("<style>.first { visibility: hidden; }</style>")).getbbox()
    region = (ink[0] - 18, ink[1] - 14, ink[2] + 18, ink[3] + 14)
    arrow, cross = sheet(tmp, [CURSOR, CROSS], 40, 40)

    # 框選畫面：整個螢幕變暗，拖出來的範圍是亮的，外面一圈 2 像素的框（crates/st-platform/src/region.rs）。
    dim = desk.point(lambda v: v // 2)
    drag = [(round(region[0] + (region[2] - region[0]) * t), round(region[1] + (region[3] - region[1]) * t)) for t in ramp(16)]
    sizes = [f"{x - region[0]} × {y - region[1]}" for x, y in drag]
    labels = sheet(tmp, [pill(text) for text in [PICK_HINT[lang], *sizes]], 520, 40)
    hint, sizes = trim_alpha(labels[0]), [trim_alpha(label) for label in labels[1:]]

    def picking(to=None, size=None, cursor=region[:2]):
        scene = dim.copy()
        if to:
            box = (*region[:2], *to)
            if to[0] - region[0] > 4 and to[1] - region[1] > 4:
                scene.paste(desk.crop(box), box)
                ImageDraw.Draw(scene).rectangle((*region[:2], to[0] - 1, to[1] - 1), outline=PRIMARY, width=3)
                scene.paste(size, (max(to[0], region[0] + size.width) - size.width, to[1] + 8), size)
        scene.paste(hint, ((scene.width - hint.width) // 2, 20), hint)
        scene.paste(cross, (cursor[0] - 20, cursor[1] - 20), cross)
        return scene

    def plain(at):
        scene = desk.copy()
        scene.paste(arrow, (at[0] - 4, at[1] - 3), arrow)
        return scene

    start, rest = region[:2], (region[2] + 60, region[3] + 26)
    film.add(on_stage(idle, plain(start)), 9)
    film.add(on_stage(down, plain(start)), 4)
    film.add(on_stage(idle, picking()), 7)
    for to, size in zip(drag, sizes):
        film.add(on_stage(idle, picking(to, size, to)))
    film.add(on_stage(idle, picking(drag[-1], sizes[-1], drag[-1])), 5)

    args = ["empty", "--lang", lang, "--opacity", "100", "--max-width", "640", "--scale", str(UI)]
    panel = Panel(SCREEN[2] / 2, SCREEN[3] - 26)
    with Steps(tmp, args) as steps:
        hwnd = steps.window("subtitle")

        def show(shot, ticks, busy=True):
            panel.busy = busy
            for _ in range(ticks):
                scene = plain(rest)
                panel.draw(scene, shot)
                film.add(on_stage(idle, scene))

        show(steps.shoot(hwnd, "say", 1, "waiting", ""), 9)
        for text in streamed(CAPTION[lang], 44):
            show(steps.shoot(hwnd, "say", 1, "streaming", text), 1)
        done = steps.shoot(hwnd, "say", 1, "done", CAPTION[lang])
        show(done, 4, busy=False)
        show(done, 1, busy=False)
    film.frames[-1][1] += 24


def document(doc):
    """全螢幕打開的文件。"""
    figure = FIGURE.replace("CLEARANCE", doc["clearance"])
    return f"""{STAGE_CSS}<style>
.bar {{ height: 60px; background: #dfe5ec; color: #3d4756; display: flex; align-items: center; padding: 0 56px; font-size: 24px; }}
.body {{ position: absolute; left: 56px; top: 100px; width: 880px; }}
.chapter {{ font-size: 24px; }}
h1 {{ font-size: 46px; margin: 4px 0 28px; }}
.body p {{ font-size: 30px; line-height: 1.55; }}
.body p + p {{ margin-top: 30px; }}
figure {{ left: 1010px; top: 112px; }}
figure svg {{ width: 360px; height: 396px; }}
figcaption {{ font-size: 21px; }}
</style>
<div class="screen page" lang="{doc["lang"]}">
  <div class="bar">{doc["file"]}</div>
  <div class="body"><div class="chapter">{doc["chapter"]}</div><h1>{doc["title"]}</h1>
    <p class="first">{doc["body"][0]}</p><p>{doc["body"][1]}</p><p>{doc["body"][2]}</p></div>
  <figure>{figure}<figcaption>{doc["figure"]}</figcaption></figure>
</div>"""


def pill(text):
    """框選畫面上的標示。"""
    return (f'<div style="position:absolute; left:0; top:0; height:40px; padding:0 18px; border-radius:20px; background:#171b21;'
            f' color:#eef2f4; font:21px/40px \'Microsoft JhengHei UI\'; white-space:pre">{text}</div>')


def trim_alpha(image):
    return image.crop(image.getchannel("A").getbbox())


# ---------------------------------------------------------------- 連續翻譯

def demo_continuous(lang, tmp, film):
    source = "en" if lang == "ja" else "ja"
    badge = watching_badge(tmp, ["--watch", "active", "--watch-app", "Tidewait.exe", "--showcase", "--lang", lang], 2.4 * ZOOM)
    idle = stage(tmp, ("Ctrl", "Alt", "1"))
    down = stage(tmp, ("Ctrl", "Alt", "1"), css=KEYS_DOWN)
    # 標示放在按鍵右邊：最後一個按鍵的右緣往右一段。
    edge = ImageChops.difference(idle, Image.new("RGB", SIZE, "#222a35")).crop((0, 0, SIZE[0], 90)).getbbox()[2]
    live = idle.copy()
    live.paste(badge, (edge + 22, 52 - badge.height // 2), badge)

    def game(line="", watch=""):
        html = f'{STAGE_CSS}<style>{BOX_CSS}.watch {{ position: absolute; left: 40px; top: 608px; width: 1344px; height: 308px; }}</style>'
        return draw(tmp, f'{html}<div class="screen" lang="{source}">{GAME_ART}{dialog(KEEPER[source], line)}{watch}</div>',
                      *SCREEN[2:]).convert("RGB")

    empty = game(watch=f'<div class="watch">{CORNERS}</div>')
    first = game(LINES[source][0])
    box = (90, 552, 840, 54)  # 台詞那一塊
    arrow_box = (940, 625, 1010, 665)
    hidden = empty.copy()
    hidden.paste("#0f1830", arrow_box)  # 還沒說完：沒有往下的箭頭

    panel = Panel(SCREEN[2] / 2, 435)
    args = ["--watch", "active", "--watch-app", "Tidewait.exe", "--showcase", "--lang", lang, "--opacity", "100",
            "--max-width", "640", "--scale", str(UI)]
    film.add(on_stage(idle, first), 10)
    film.add(on_stage(down, first), 4)
    with Steps(tmp, args) as steps:
        hwnd = steps.window("subtitle")
        shot = grab(hwnd)  # 等待畫面文字
        for i, (line, text) in enumerate(zip(LINES[source], LINES[lang])):
            typing = typed(tmp, source, line, max(6, len(line) // 2 if source == "ja" else len(line) // 4), box)

            def show(shot, ticks=1, words=typing[-1], whole=True):
                for _ in range(ticks):
                    scene = (empty if whole else hidden).copy()
                    scene.paste(words, box[:2])
                    panel.draw(scene, shot)
                    film.add(on_stage(live, scene))

            if i:
                for words in typing:
                    show(shot, words=words, whole=False)
            show(shot, 6)
            for part in streamed(text, 10 if i else 12):
                shot = steps.shoot(hwnd, "say", i + 1, "streaming", part)
                show(shot)
            shot = steps.shoot(hwnd, "say", i + 1, "done", text)
            show(shot, 4)
            film.frames[-1][1] += 10 if i < 2 else 17


# ---------------------------------------------------------------- 覆蓋原文

PLACES = {
    "title": (48, 40, 600, 50, 700, 64, "left", "#ffcf70"),
    "route": (48, 116, 600, 28, 600, 40, "left", "#8fc7f2"),
    "state": (48, 176, 224, 27, 700, 54, "center", "#ffffff"),
    "body": (48, 262, 580, 27, 400, 43, "left", "#f2f5fa"),
    "bring": (724, 84, 270, 30, 700, 42, "left", "#a33c22"),
    "item1": (764, 146, 240, 27, 400, 40, "left", "#3b3026"),
    "item2": (764, 198, 240, 27, 400, 40, "left", "#3b3026"),
    "item3": (764, 250, 240, 27, 400, 40, "left", "#3b3026"),
    "map": (48, 580, 400, 29, 700, 64, "center", "#ffffff"),
}
MAP_PLACES = {
    "title": (48, 40, 600, 50, 700, 64, "left", "#ffcf70"),
    "light": (250, 268, 240, 26, 600, 36, "left", "#f2f5fa"),
    "lounge": (676, 584, 240, 26, 600, 36, "left", "#3b3026"),
    "pier": (520, 404, 200, 26, 600, 36, "left", "#f2f5fa"),
    "back": (48, 608, 180, 26, 700, 56, "center", "#ffffff"),
}


def screen_html(source, art, places, text):
    w, h = SCREEN[2:]
    return (f'<div lang="{source}" style="position:relative; width:{w}px; height:{h}px; overflow:hidden">'
            f'<svg width="{w}" height="{h}" style="position:absolute; left:0; top:0">{art}</svg>{place_text(places, text)}</div>')


NOTICE_ART = """
<rect width="1068" height="705" fill="#182644"/>
<rect x="48" y="176" width="224" height="54" rx="10" fill="#b23c3c"/>
<rect x="684" y="48" width="336" height="440" rx="14" fill="#efe3c8"/>
<g fill="none" stroke="#a33c22" stroke-width="6" stroke-linecap="round" stroke-linejoin="round">
  <path d="M852 348v92M828 364h48M812 408c4 34 22 48 40 48s36-14 40-48"/><circle cx="852" cy="336" r="11"/></g>
<rect x="48" y="580" width="400" height="64" rx="12" fill="#1f7a70"/>
<g fill="#a33c22"><rect x="728" y="158" width="16" height="16" rx="3"/><rect x="728" y="210" width="16" height="16" rx="3"/>
  <rect x="728" y="262" width="16" height="16" rx="3"/></g>"""
MAP_ART = """
<rect width="1068" height="705" fill="#182644"/>
<path d="M0 200h1068v505H0z" fill="#1c4460"/>
<path d="M560 705c-20-70 20-130 110-160 70-24 120-90 210-110 80-18 130-70 188-90v360z" fill="#d9c79f"/>
<path d="M60 360c30-60 110-80 160-40 40 34 20 90-40 104-60 14-146-10-120-64z" fill="#22303f"/>
<g stroke="#8a6a45" stroke-width="20" stroke-linecap="round"><path d="M650 566L510 474M590 526L556 566M550 500L516 540"/></g>
<path d="M428 436C380 400 320 380 250 376" fill="none" stroke="#f2f5fa" stroke-width="5" stroke-linecap="round" stroke-dasharray="2 16"/>
<g stroke="#2f6583" stroke-width="6" stroke-linecap="round"><path d="M300 520h120M180 570h90M700 270h110M860 316h70M420 250h80"/></g>
<path d="M124 360l10-96h36l10 96z" fill="#e8e2d4"/><path d="M128 324l4-30h40l4 30z" fill="#c2503f"/>
<rect x="134" y="238" width="36" height="26" fill="#ffd982"/><path d="M126 240l26-24 26 24z" fill="#394a5f"/>
<path d="M590 620v-46l34-26 34 26v46z" fill="#a33c22"/><path d="M614 620v-26h20v26z" fill="#efe3c8"/>
<g transform="translate(424 428)"><path d="M0 18h64l-12 26H14z" fill="#efe3c8"/><path d="M30-26v42h26z" fill="#ffcf70"/></g>
<rect x="48" y="608" width="180" height="56" rx="12" fill="#1f7a70"/>"""


def demo_overlay(lang, tmp, film):
    source = "en" if lang == "ja" else "ja"
    idle = stage(tmp, ("Ctrl", "Shift", "Space"))
    down = stage(tmp, ("Ctrl", "Shift", "Space"), css=KEYS_DOWN)
    board = draw(tmp, screen_html(source, NOTICE_ART, PLACES, BOARD_TEXT[source]), *SCREEN[2:]).convert("RGB")
    chart = draw(tmp, screen_html(source, MAP_ART, MAP_PLACES, MAP_TEXT[source]), *SCREEN[2:]).convert("RGB")
    board.save(tmp / "board.png")
    write_blocks(tmp / "blocks.txt", board, PLACES, BOARD_TEXT[source], BOARD_TEXT[lang])
    arrow = sheet(tmp, [CURSOR], 40, 40)[0]

    args = ["--overlay", "waiting", "--overlay-image", str(tmp / "board.png"), "--overlay-blocks", str(tmp / "blocks.txt"),
            "--lang", lang, "--scale", str(UI)]
    translated = []
    with Steps(tmp, args) as steps:
        time.sleep(3.5)
        layer, bar = overlay_windows(steps.preview.pid, board.size)
        for done in range(len(PLACES) + 1):
            tools = steps.shoot(bar, done, same=done == 0)
            time.sleep(0.1)
            tools = trim(tools)
            translated.append((cover(board, grab(layer)), rounded(tools, tools.height // 2, BORDER_STRONG, 1)))

    button = (PLACES["map"][0] + 290, PLACES["map"][1] + 40)
    away = (600, 520)

    def show(base, scene, ticks=1, tools=None, at=away, click=0):
        scene = scene.copy()
        if tools:
            scene.paste(tools, (scene.width - 24 - tools.width, scene.height - 24 - tools.height), tools)
        if click:
            ring(scene, at, click)
        scene.paste(arrow, (at[0] - 4, at[1] - 3), arrow)
        film.add(on_stage(base, scene), ticks)

    show(idle, board, 14)
    show(down, board, 4)
    show(idle, board, 4)
    for scene, tools in translated[:-1]:
        show(idle, scene, 3, tools)
    done = translated[-1]
    show(idle, done[0], 26, done[1])
    for t in ramp(9):
        show(idle, done[0], 1, done[1], at=tuple(round(a + (b - a) * t) for a, b in zip(away, button)))
    show(idle, done[0], 4, done[1], at=button)
    for size in (12, 20, 28):
        show(idle, done[0], 1, done[1], at=button, click=size)
    show(idle, chart, 26, at=button)


def ring(scene, at, size):
    k, r = 4, size + 4
    spot = Image.new("L", (2 * r * k, 2 * r * k))
    ImageDraw.Draw(spot).ellipse(((r - size) * k, (r - size) * k, (r + size) * k, (r + size) * k), outline=255, width=4 * k)
    spot = spot.resize((2 * r, 2 * r), Image.Resampling.LANCZOS)
    scene.paste("#ffffff", (at[0] - r, at[1] - r), spot)


# ---------------------------------------------------------------- 翻譯記憶

# 天亮的港口：遠處就是那座海岬與燈塔，碼頭上是穿雨衣的女孩。只用實色。
DAWN_ART = """
<svg viewBox="0 0 1424 940" width="1424" height="940" style="position:absolute; left:0; top:0">
  <rect width="1424" height="940" fill="#35558a"/>
  <rect y="190" width="1424" height="130" fill="#6f86ad"/>
  <rect y="320" width="1424" height="110" fill="#e0b08a"/>
  <rect y="430" width="1424" height="60" fill="#f2cf9c"/>
  <circle cx="700" cy="486" r="70" fill="#ffe3a8"/>
  <g fill="#8da2c4"><path d="M390 138h210a24 24 0 0 1 0 48H390a24 24 0 0 1 0-48zM660 222h150a20 20 0 0 1 0 40H660a20 20 0 0 1 0-40z"/></g>
  <rect y="486" width="1424" height="454" fill="#2f6583"/>
  <g stroke="#5b8ba6" stroke-width="6" stroke-linecap="round"><path d="M560 540h130M690 576h150M470 600h90M780 530h60"/></g>
  <path d="M120 490c40-50 110-70 190-66 70 4 120 30 170 66z" fill="#22303f"/>
  <path d="M262 426l9-110h46l9 110z" fill="#e8e2d4"/><path d="M267 376l3-32h48l3 32z" fill="#c2503f"/>
  <rect x="274" y="288" width="40" height="28" fill="#ffd982"/><path d="M264 290l30-26 30 26z" fill="#394a5f"/>
  <path d="M0 690h1424v250H0z" fill="#6b4f3a"/><g stroke="#523b2a" stroke-width="6"><path d="M0 740h1424M0 800h1424M0 860h1424"/></g>
  <g class="who" transform="translate(964 158)">
    <path d="M-2 560V440c0-110 50-180 130-196h170c80 16 130 86 130 196v120z" fill="#e0b45c" transform="translate(-2 0)"/>
    <path d="M213 290v270" stroke="#b98a35" stroke-width="8"/>
    <g fill="#8a6426"><circle cx="186" cy="346" r="8"/><circle cx="186" cy="396" r="8"/></g>
    <path d="M120 250c30 40 156 40 186 0l-22-28H142z" fill="#c99a41"/>
    <path d="M100 120c0-80 46-124 113-124s113 44 113 124v70c0 30-14 44-34 48H134c-20-4-34-18-34-48z" fill="#4a2f2a"/>
    <path d="M132 112c0-52 34-80 81-80s81 28 81 80v36c0 56-36 92-81 92s-81-36-81-92z" fill="#eec3a0"/>
    <path d="M126 122c14-44 60-60 100-62 30 0 60 18 74 62 4-62-30-104-87-104s-92 42-87 104z" fill="#4a2f2a"/>
    <g fill="#2a2f3a"><circle cx="182" cy="140" r="9"/><circle cx="246" cy="140" r="9"/></g>
    <g fill="#e09a80"><circle cx="160" cy="170" r="11"/><circle cx="268" cy="170" r="11"/></g>
    <path d="M194 188c12 14 28 14 40 0" stroke="#8d4f3d" stroke-width="7" fill="none" stroke-linecap="round"/>
  </g>
</svg>
"""
MEMORY_GAME = (36, 36, 1068, 440)  # 舞台上的遊戲畫面
MEMORY_TABLE = (36, 544, 1068, 260)  # 術語表


def demo_memory(lang, tmp, film):
    source = "en" if lang == "ja" else "ja"
    _, _, w, h = MEMORY_GAME
    css = f"""<style>{BOX_CSS}
.stage .title {{ position: absolute; left: 48px; top: 664px; color: {TEXT}; font-size: 32px; line-height: 44px; font-weight: 600; }}
.screen {{ height: {h / ZOOM}px; }}
.screen > svg {{ top: -96px !important; }}
.moon {{ transform: translateY(60px); }}
.who {{ transform: translate(1062px, 158px); }}
.typing .next {{ display: none; }}
.box {{ top: 366px; height: 186px; }}
.line {{ top: 62px; }}
.chapter {{ position: absolute; left: 36px; top: 28px; padding: 0 22px; border-radius: 10px; background: #14181e; color: #e9edf4;
  font-size: 28px; line-height: 52px; font-weight: 600; }}
b {{ font-weight: inherit; border-radius: 6px; }}
.on b {{ outline: 5px solid {MARK}; outline-offset: 4px; }}
</style>"""
    base = draw(tmp, f'{STAGE_CSS}{css}<div class="stage"><div class="title" lang="{lang}">{MEMORY_TITLE[lang]}</div></div>',
                  *SIZE).convert("RGB")

    def game(nth, on="", line=True):
        chapter, speaker, text = TERM[source][nth]
        text = text.replace("[", "<b>").replace("]", "</b>") if line else ""
        html = (f'{STAGE_CSS}{css}<div class="screen {on}" lang="{source}">{(GAME_ART, DAWN_ART)[nth]}'
                f'<div class="chapter">{chapter}</div>{dialog(speaker, text)}</div>')
        return draw(tmp, html, w, h).convert("RGB")

    # 術語表：設定視窗「翻譯記憶」頁的標題列與前三列。
    args = ["--watch", "active", "--watch-app", "Tidewait.exe", "--showcase", "--lang", lang]  # 正在用這份記憶，打開的明細才會跟著變
    with Steps(tmp, [*args, "--memory", "terms", "--size", "904x600", "--scale", str(UI)]) as steps:
        hwnd = steps.window("settings")
        tables = [memory_table(steps.shoot(hwnd, "terms", n, same=True)) for n in (9, 10)]
    head, row = 41, 66

    def table(t):
        """新的一列從上面推進來（t 從 0 到 1），外面一圈標示。"""
        x, y, w, h = MEMORY_TABLE
        panel = Image.new("RGB", (w, h), PANEL)
        new, shift = tables[1], round(row * (1 - t))
        body = new.crop((0, head, new.width, new.height)) if t else tables[0].crop((0, head, new.width, new.height))
        panel.paste(body, (24, 10 + head - (shift if t else 0)))
        panel.paste(new.crop((0, 0, new.width, head)), (24, 10))
        panel.paste(PANEL, (0, 0, w, 10))
        if t == 1:
            outline(panel, (16, 10 + head + 8, w - 16, 10 + head + row - 7))
        return rounded(panel, 16, BORDER_STRONG, 2)

    grid = {t: table(t) for t in (0, 0.25, 0.6, 0.9, 1)}
    with Steps(tmp, [*args, "--opacity", "100", "--max-width", "660", "--scale", str(UI)]) as steps:
        hwnd = steps.window("subtitle")
        shot = None
        for nth, text in enumerate(TERM[lang] if lang.startswith("zh") else [line for _, _, line in TERM[lang]]):
            plain, marked = game(nth), game(nth, "on")
            panel = Panel(w / 2, 238)
            before, term = text[:text.index("[")], text[text.index("[") + 1:text.index("]")]
            text = text.replace("[", "").replace("]", "")

            def show(scene, shot, ticks, rows, mark=None):
                for _ in range(ticks):
                    out, view = base.copy(), scene.copy()
                    if shot:
                        at = panel.draw(view, shot)
                        if mark:
                            outline(view, (at[0] + mark[0], at[1] + mark[1], at[0] + mark[2], at[1] + mark[3]))
                    out.paste(view, MEMORY_GAME[:2], rounded(view, 12))
                    out.paste(grid[rows], MEMORY_TABLE[:2], grid[rows])
                    film.add(out)

            rows = 1 if nth else 0
            if nth:
                empty = game(nth, "typing", line=False)
                line = TERM[source][nth][2].replace("[", "").replace("]", "")
                for words in typed(tmp, source, line, 12, (90, 324, 840, 48)):
                    cut = empty.copy()
                    cut.paste(words, (90, 324))
                    show(cut, None, 1, rows)
            show(plain, None, 7, rows)
            for part in streamed(text, 12):
                shot = steps.shoot(hwnd, "say", nth + 1, "streaming", part)
                show(plain, shot, 1, rows)
            shot = trim(steps.shoot(hwnd, "say", nth + 1, "done", text))
            show(plain, shot, 5, rows)
            # 名字在字幕的哪裡：只寫到名字前、寫到名字後，兩張的差別。
            upto = [trim(steps.shoot(hwnd, "say", nth + 1, "done", part, same=True)) for part in (before or " ", before + term)]
            ink = ImageChops.difference(*(part.crop((60, 12, part.width - 20, part.height - 12)) for part in upto)).getbbox()
            mark = (ink[0] + 60 - 7, ink[1] + 12 - 6, ink[2] + 60 + 7, ink[3] + 12 + 6)
            if nth:
                show(marked, shot, 1, rows, mark)
                film.frames[-1][1] += 33
            else:
                show(marked, shot, 8, rows, mark)
                for t in (0.25, 0.6, 0.9, 1):
                    show(marked, shot, 1, t, mark)
                film.frames[-1][1] += 19


def memory_table(shot):
    """設定視窗裡標題列（41 像素）與三列術語（各 66 像素）。"""
    return shot.crop((300, 247, 300 + 1020, 247 + 41 + 66 * 3))


def outline(scene, box):
    k = 4
    x0, y0, x1, y1 = box
    ringed = Image.new("L", ((x1 - x0) * k, (y1 - y0) * k))
    ImageDraw.Draw(ringed).rounded_rectangle((0, 0, ringed.width - 1, ringed.height - 1), 8 * k, outline=255, width=4 * k)
    scene.paste(MARK, (x0, y0), ringed.resize((x1 - x0, y1 - y0), Image.Resampling.LANCZOS))


MAKE = dict(zip(DEMOS, (demo_capture, demo_continuous, demo_overlay, demo_memory)))


def build(name, lang, tmp):
    film = Film()
    MAKE[name](lang, tmp, film)
    film.save(HERE / lang / f"{name}.gif")
