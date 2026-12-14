"""產生 README 的圖片（四種語言），用法見同一個資料夾的 README.md。

視窗由 `ui_preview` 以假資料繪製，開在另一個看不見的桌面，只擷取這支程式自己開的視窗；有場景的圖再用 Microsoft Edge
的無介面模式合成。
"""

import argparse
import ctypes as C
import ctypes.wintypes as W
import os
import subprocess
import tempfile
import time
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
EXE = ROOT / "target/debug/examples/ui_preview.exe"
EDGE = Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Microsoft/Edge/Application/msedge.exe"
# 每次重複使用：Edge 設定檔裡的檔案不一定刪得掉，放在要清掉的暫存資料夾會留下殘餘。
EDGE_PROFILE = Path(tempfile.gettempdir()) / "piculet-readme-edge"
LANGS = ["zh-TW", "zh-CN", "ja", "en"]
# 各語言譯文長短不同，視窗大小分開給。
RESPONSE_SIZE = {"zh-TW": "520x460", "zh-CN": "520x460", "ja": "560x460", "en": "560x460"}
WINDOWS = {
    "settings": ("設定", "设置", "Settings"),
    "response": ("回應", "回复", "Response", "応答"),
    "subtitle": (),
}
IMAGES = ["hero", "models", "shortcuts", "response", "continuous", "overlay", "memory"]

# 畫面上的文件：英文介面用日文文件，其他語言用英文文件。內容和 ui_preview 的假譯文一致。
DOCS = {
    "en": dict(
        lang="en",
        file="Field Weather Station – Installation Guide",
        chapter="Chapter 2",
        title="Choosing a Measurement Site",
        body=[
            "Install the sensor mast on level ground, at least ten metres from buildings and trees. "
            "Nearby obstacles slow the wind and shade the temperature sensor, which reduces accuracy.",
            "Keep the rain gauge horizontal and inspect it twice a year. "
            "Leaves and dust can block the funnel and delay readings.",
            "Record the elevation of the site before the first measurement. "
            "The station uses it to convert air pressure to sea level.",
        ],
        figure="Figure 2-1  Minimum clearance",
        clearance="10 m",
    ),
    "ja": dict(
        lang="ja",
        file="屋外気象観測装置 設置ガイド",
        chapter="第 2 章",
        title="観測場所の選び方",
        body=[
            "センサー支柱は平坦な地面に設置し、建物や樹木から 10 メートル以上離してください。"
            "近くの障害物は風を弱め、温度センサーに影を落とすため、測定精度が低下します。",
            "雨量計は水平に保ち、年に 2 回点検してください。落ち葉やほこりが漏斗をふさぐと、測定が遅れます。",
            "最初の測定の前に、設置場所の標高を記録してください。気圧を海面気圧に換算する際に使用します。",
        ],
        figure="図 2-1  障害物との最小距離",
        clearance="10 m",
    ),
}

# 遊戲畫面（自己畫的場景與自編的文字）：日文介面用英文台詞，其他語言用日文台詞。
# 台詞是 ui_preview 的 `lines()` 第一句，字幕顯示的是它的譯文。
GAMES = {
    "ja": dict(speaker="灯台守", line="ここから先は、誰も戻ってこなかった。"),
    "en": dict(speaker="Lighthouse Keeper", line="No one has ever come back from beyond this point."),
}

# 覆蓋原文的畫面：每一塊文字的位置與樣子（x、y、寬、字級、粗細、行高、對齊、字色）。底色由畫面取樣。
BOARD = (680, 852)
BLOCKS = {
    "title": (44, 40, 592, 54, 700, 68, "left", "#ffcf70"),
    "route": (44, 122, 592, 30, 600, 42, "left", "#8fc7f2"),
    "state": (44, 186, 236, 28, 700, 56, "center", "#ffffff"),
    "body": (44, 268, 592, 29, 400, 46, "left", "#f2f5fa"),
    "bring": (84, 464, 380, 32, 700, 44, "left", "#a33c22"),
    "item1": (128, 528, 340, 29, 400, 42, "left", "#3b3026"),
    "item2": (128, 580, 340, 29, 400, 42, "left", "#3b3026"),
    "item3": (128, 632, 340, 29, 400, 42, "left", "#3b3026"),
    "map": (44, 748, 592, 31, 700, 64, "center", "#ffffff"),
}
BOARD_TEXT = {
    "ja": dict(
        title="港からのお知らせ",
        route="第十二便　北の島ゆき",
        state="出航見合わせ",
        body="霧が濃いため、船を出せません。灯台の明かりが見えるまで、待合室でお待ちください。"
             "変更があれば係員がお知らせします。",
        bring="持ち物",
        item1="古い海図",
        item2="毛布とランプ",
        item3="帰りの切符",
        map="港の地図を見る",
    ),
    "en": dict(
        title="Harbor Notice",
        route="Sailing No. 12 to North Isle",
        state="On hold",
        body="No ships can leave in this fog. Please wait in the lounge until you can see the lighthouse. "
             "Staff will announce any changes.",
        bring="What to bring",
        item1="Old sea chart",
        item2="Blanket and lamp",
        item3="Return ticket",
        map="View harbor map",
    ),
    "zh-TW": dict(
        title="港口公告",
        route="第十二班船　開往北島",
        state="暫停出航",
        body="霧勢濃厚，船隻無法出航。看見燈塔的燈光之前，請於候船室等候。如有變更，將由服務人員通知。",
        bring="攜帶物品",
        item1="舊海圖",
        item2="毛毯與提燈",
        item3="回程船票",
        map="查看港口地圖",
    ),
    "zh-CN": dict(
        title="港口公告",
        route="第十二班船　开往北岛",
        state="暂停出航",
        body="雾势浓厚，船只无法出航。看见灯塔的灯光之前，请在候船室等候。如有变更，将由工作人员通知。",
        bring="携带物品",
        item1="旧海图",
        item2="毛毯和提灯",
        item3="回程船票",
        map="查看港口地图",
    ),
}
# 兩張並排時上面的標示。
SIDES = {
    "zh-TW": ("原文", "譯文"),
    "zh-CN": ("原文", "译文"),
    "ja": ("原文", "訳文"),
    "en": ("Original", "Translation"),
}

# 介面的色票（src/ui/theme.rs）。
PANEL, BORDER_STRONG, TEXT, PRIMARY = "#14181e", "#3d4756", "#e9edf4", "#4fb8f5"
BADGE = "#1d3240"  # 「連續翻譯中」的底色：PRIMARY 16% 混進 PANEL

FIGURE = """
<svg viewBox="0 0 300 330" width="282" height="310" fill="none" stroke-linecap="round" stroke-linejoin="round">
  <rect x="0" y="0" width="300" height="330" rx="8" fill="#e6edf4"/>
  <path d="M0 262h300v60a8 8 0 0 1-8 8H8a8 8 0 0 1-8-8z" fill="#cbd8d0"/>
  <path d="M224 262V176l31-26 31 26v86z" fill="#9fb0c0"/>
  <path d="M216 182l39-33 39 33" stroke="#6d8092" stroke-width="6"/>
  <path d="M246 262v-34h18v34z" fill="#6d8092"/>
  <g stroke="#3d4756" stroke-width="5">
    <path d="M92 262V84"/><path d="M62 262l30-40 30 40"/><path d="M60 98h64"/>
    <path d="M92 84V62"/><path d="M72 62h40"/>
  </g>
  <circle cx="68" cy="62" r="9" fill="#2477b3"/><circle cx="116" cy="62" r="9" fill="#2477b3"/>
  <path d="M46 98h28l-6 26H52z" fill="#2477b3"/>
  <rect x="112" y="98" width="24" height="34" rx="4" fill="#ffffff" stroke="#3d4756" stroke-width="3"/>
  <path d="M117 108h14M117 115h14M117 122h14" stroke="#3d4756" stroke-width="2.5"/>
  <g stroke="#3d4756" stroke-width="2.5">
    <path d="M92 290h130"/><path d="M92 280v20M222 280v20"/>
    <path d="M102 284l-10 6 10 6M212 284l10 6-10 6"/>
  </g>
  <rect x="130" y="276" width="54" height="28" rx="6" fill="#cbd8d0"/>
  <text x="157" y="296" text-anchor="middle" font-size="17" font-weight="600" fill="#222a35">CLEARANCE</text>
</svg>
"""

# 框選的那一塊（主視覺的藍色框、回應視窗的縮圖）的大小。
REGION = (856, 506)

CSS = f"""
* {{ box-sizing: border-box; margin: 0; }}
body {{ background: transparent; }}
.page {{ background: #fbfcfd; color: #222a35; font-family: "Segoe UI", "Yu Gothic UI", sans-serif; }}
.page[lang=ja] {{ font-family: "Yu Gothic UI", "Segoe UI", sans-serif; line-break: strict; }}
.region {{ position: relative; width: {REGION[0]}px; height: {REGION[1]}px; }}
.text {{ position: absolute; left: 28px; top: 26px; width: 490px; }}
figure {{ position: absolute; left: 546px; top: 36px; }}
.chapter {{ font-size: 17px; font-weight: 600; color: #2477b3; }}
h1 {{ font-size: 33px; line-height: 1.3; font-weight: 600; margin: 6px 0 20px; }}
p {{ font-size: 20px; line-height: 1.6; color: #3d4756; }}
p + p {{ margin-top: 16px; }}
figcaption {{ font-size: 15px; color: #5f6c7d; margin-top: 12px; white-space: pre; }}
.stage {{ position: relative; background: #222a35; border-radius: 28px; overflow: hidden; }}
.stage img {{ position: absolute; }}
.keys {{ position: absolute; display: flex; align-items: center; gap: 12px; }}
.key {{ height: 60px; padding: 0 24px; display: flex; align-items: center; border-radius: 12px; background: {PANEL};
  border: 2px solid {BORDER_STRONG}; color: {TEXT}; font: 600 24px "Segoe UI"; }}
.c {{ position: absolute; width: 34px; height: 34px; border: 0 solid {PRIMARY}; }}
.tl {{ left: 0; top: 0; border-width: 5px 0 0 5px; border-top-left-radius: 8px; }}
.tr {{ right: 0; top: 0; border-width: 5px 5px 0 0; border-top-right-radius: 8px; }}
.bl {{ left: 0; bottom: 0; border-width: 0 0 5px 5px; border-bottom-left-radius: 8px; }}
.br {{ right: 0; bottom: 0; border-width: 0 5px 5px 0; border-bottom-right-radius: 8px; }}
[lang=ja] {{ font-family: "Yu Gothic UI", "Segoe UI", sans-serif; line-break: strict; }}
[lang=en] {{ font-family: "Segoe UI", sans-serif; }}
[lang=zh-TW] {{ font-family: "Microsoft JhengHei UI", sans-serif; }}
[lang=zh-CN] {{ font-family: "Microsoft YaHei UI", sans-serif; }}
"""
# 框選範圍的四個角。
CORNERS = "".join(f'<i class="c {c}"></i>' for c in ("tl", "tr", "bl", "br"))
# 連續翻譯與覆蓋原文的圖並排一列，大小一樣。
STAGE = (1520, 1120)


# ---------------------------------------------------------------- 擷取視窗

user32, gdi32, kernel32 = C.WinDLL("user32"), C.WinDLL("gdi32"), C.WinDLL("kernel32", use_last_error=True)
DESKTOP = "piculet-readme"


class StartupInfo(C.Structure):
    _fields_ = [("cb", W.DWORD), ("reserved", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR),
                ("numbers", W.DWORD * 8), ("show", W.WORD), ("cb2", W.WORD), ("pointers", C.c_void_p * 4)]


class ProcessInfo(C.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


for fn, res, args in [
    (user32.PrintWindow, W.BOOL, [W.HWND, W.HDC, W.UINT]),
    (user32.PostMessageW, W.BOOL, [W.HWND, W.UINT, W.WPARAM, W.LPARAM]),
    (gdi32.CreateCompatibleDC, W.HDC, [W.HDC]),
    (gdi32.CreateDIBSection, W.HBITMAP, [W.HDC, C.c_void_p, W.UINT, C.POINTER(C.c_void_p), W.HANDLE, W.DWORD]),
    (gdi32.SelectObject, W.HGDIOBJ, [W.HDC, W.HGDIOBJ]),
    (gdi32.DeleteObject, W.BOOL, [W.HGDIOBJ]),
    (gdi32.DeleteDC, W.BOOL, [W.HDC]),
    (user32.CreateDesktopW, W.HANDLE, [W.LPCWSTR, C.c_void_p, C.c_void_p, W.DWORD, W.DWORD, C.c_void_p]),
    (user32.SetThreadDesktop, W.BOOL, [W.HANDLE]),
    (user32.GetWindowLongW, W.LONG, [W.HWND, C.c_int]),
    (kernel32.CreateProcessW, W.BOOL, [W.LPCWSTR, W.LPWSTR, C.c_void_p, C.c_void_p, W.BOOL, W.DWORD, W.LPWSTR,
                                       W.LPCWSTR, C.POINTER(StartupInfo), C.POINTER(ProcessInfo)]),
    (kernel32.TerminateProcess, W.BOOL, [W.HANDLE, W.UINT]),
    (kernel32.WaitForSingleObject, W.DWORD, [W.HANDLE, W.DWORD]),
    (kernel32.CloseHandle, W.BOOL, [W.HANDLE]),
]:
    fn.restype, fn.argtypes = res, args


def use_hidden_desktop():
    """預覽視窗都開在另一個桌面：不會出現在使用者的畫面上，也不搶焦點。要在這支程式碰任何視窗之前呼叫。"""
    desktop = user32.CreateDesktopW(DESKTOP, None, None, 0, 0x10000000, None)  # GENERIC_ALL
    if not desktop or not user32.SetThreadDesktop(desktop):
        raise SystemExit("無法建立拍圖用的桌面")


class Preview:
    """在看不見的桌面上執行的 ui_preview。設定與模型資料夾指到暫存資料夾。"""

    def __init__(self, tmp, args):
        env = {**os.environ, "APPDATA": str(tmp / "appdata"), "LOCALAPPDATA": str(tmp / "localappdata"),
               "PICULET_ALLOW_CAPTURE": "1"}
        block = C.create_unicode_buffer("".join(f"{k}={v}\0" for k, v in sorted(env.items(), key=lambda e: e[0].upper())))
        command = C.create_unicode_buffer(subprocess.list2cmdline([str(EXE), *args]))
        startup, self.info = StartupInfo(desktop=f"winsta0\\{DESKTOP}"), ProcessInfo()
        startup.cb = C.sizeof(startup)
        flags = 0x400 | 0x08000000  # CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW
        if not kernel32.CreateProcessW(None, command, None, None, False, flags, C.cast(block, W.LPWSTR), None,
                                       C.byref(startup), C.byref(self.info)):
            raise SystemExit(f"無法執行 {EXE}：{C.get_last_error()}（先執行 cargo build --example ui_preview）")
        self.pid = self.info.pid

    def __enter__(self):
        return self

    def __exit__(self, *_):
        kernel32.TerminateProcess(self.info.process, 0)
        kernel32.WaitForSingleObject(self.info.process, 5000)
        kernel32.CloseHandle(self.info.process)
        kernel32.CloseHandle(self.info.thread)


def find_windows(pid, words=None):
    """標題有 `words` 其中一個的視窗；`words` 是空的＝沒有標題的，None＝全部。"""
    found = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def visit(hwnd, _):
        owner, rect, title = W.DWORD(), W.RECT(), C.create_unicode_buffer(200)
        user32.GetWindowThreadProcessId(hwnd, C.byref(owner))
        if owner.value == pid and user32.IsWindowVisible(hwnd):
            user32.GetClientRect(hwnd, C.byref(rect))
            user32.GetWindowTextW(hwnd, title, 200)
            named = words is None or (any(w in title.value for w in words) if words else not title.value)
            if named and rect.right > 100 and rect.bottom > 20:
                found.append(hwnd)
        return True

    user32.EnumWindows(visit, 0)
    return found


def grab(hwnd):
    """視窗的內容（實體像素）。視窗被其他視窗遮住也沒關係。"""
    rect = W.RECT()
    user32.GetClientRect(hwnd, C.byref(rect))
    w, h = rect.right, rect.bottom
    header = (C.c_uint32 * 10)(40, w, C.c_uint32(-h).value, 1 | 32 << 16)
    bits, dc = C.c_void_p(), gdi32.CreateCompatibleDC(None)
    bitmap = gdi32.CreateDIBSection(dc, header, 0, C.byref(bits), None, 0)
    old = gdi32.SelectObject(dc, bitmap)
    user32.PrintWindow(hwnd, dc, 3)  # PW_CLIENTONLY | PW_RENDERFULLCONTENT
    gdi32.GdiFlush()
    image = Image.frombuffer("RGB", (w, h), C.string_at(bits, w * h * 4), "raw", "BGRX", 0, 1).copy()
    gdi32.SelectObject(dc, old)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(dc)
    return image


def capture(tmp, window, args, click=None):
    """開 ui_preview、（按一下 click 的位置）擷取一個視窗、關掉它。"""
    with Preview(tmp, args) as preview:
        deadline = time.time() + 20
        while not (found := find_windows(preview.pid, WINDOWS[window])):
            if time.time() > deadline:
                raise SystemExit(f"找不到視窗：{window} {args}")
            time.sleep(0.1)
        hwnd = found[0]
        time.sleep(2.5)
        if click:
            at = click[1] << 16 | click[0]
            for message, buttons in ((0x200, 0), (0x201, 1), (0x202, 0)):  # 只送給這個視窗，不動真的滑鼠
                user32.PostMessageW(hwnd, message, buttons, at)
                time.sleep(0.1)
            user32.PostMessageW(hwnd, 0x2A3, 0, 0)  # WM_MOUSELEAVE
            time.sleep(1)
        return grab(hwnd)


def capture_overlay(tmp, args, board):
    """覆蓋原文：`board` 蓋上譯文之後的樣子，和工具列。"""
    with Preview(tmp, args) as preview:
        time.sleep(3.5)
        layer = bar = None
        for hwnd in find_windows(preview.pid):
            image = grab(hwnd)
            if user32.GetWindowLongW(hwnd, -20) & 0x20:  # WS_EX_TRANSPARENT：滑鼠會穿過去的是覆蓋層
                layer = image
            elif image.height < 200:  # 其他的是墊在底下的假畫面
                bar = image
        if not (layer and bar) or layer.size != board.size:
            raise SystemExit(f"覆蓋原文的視窗不對：{layer and layer.size} {bar and bar.size}")
    # 覆蓋層透明的地方是純黑；色塊的圓角混進了黑色，往內縮 2 像素（色塊和底圖同色，看不出來）。
    red, green, blue = layer.split()
    mask = ImageChops.lighter(ImageChops.lighter(red, green), blue).point(lambda v: 255 if v else 0)
    scene = board.copy()
    scene.paste(layer, mask=mask.filter(ImageFilter.MinFilter(5)))
    return scene, trim(bar)


# ---------------------------------------------------------------- 影像

def rounded(image, radius, border=None, width=0):
    """圓角、四角透明，邊緣一圈細框線。"""
    k, (w, h) = 4, image.size
    mask = Image.new("L", (w * k, h * k))
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, w * k - 1, h * k - 1), radius * k, fill=255)
    out = image.convert("RGB")
    if border:
        ring = mask.copy()
        inner = (width * k, width * k, (w - width) * k - 1, (h - width) * k - 1)
        ImageDraw.Draw(ring).rounded_rectangle(inner, (radius - width) * k, fill=0)
        out.paste(border, mask=ring.resize((w, h), Image.LANCZOS))
    out.putalpha(mask.resize((w, h), Image.LANCZOS))
    return out


def trim(image):
    """切掉四周的純黑（視窗透明的地方）。"""
    return image.crop(image.convert("L").point(lambda v: 255 if v > 8 else 0).getbbox())


def save(image, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    image.save(path, optimize=True)
    print(f"{path.relative_to(ROOT)}  {image.width}x{image.height}  {path.stat().st_size / 1024:.0f} KB")


def render(tmp, html, width, height):
    page, png = tmp / "page.html", tmp / "page.png"
    png.unlink(missing_ok=True)
    page.write_text(f"<!doctype html><meta charset=utf-8><style>{CSS}</style>{html}", encoding="utf-8")
    subprocess.run(
        [str(EDGE), "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars", "--disable-extensions",
         "--allow-file-access-from-files", "--default-background-color=00000000", "--force-device-scale-factor=1",
         f"--user-data-dir={EDGE_PROFILE}", f"--window-size={width},{height}", f"--screenshot={png}", page.as_uri()],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120, check=True,
    )
    return Image.open(png).convert("RGBA")


def region(doc):
    figure = FIGURE.replace("CLEARANCE", doc["clearance"])
    body = "".join(f"<p>{p}</p>" for p in doc["body"])
    return (f'<div class="text"><div class="chapter">{doc["chapter"]}</div><h1>{doc["title"]}</h1>{body}</div>'
            f'<figure>{figure}<figcaption>{doc["figure"]}</figcaption></figure>')


def build(lang, tmp, images):
    doc = DOCS["ja" if lang == "en" else "en"]
    source = "en" if lang == "ja" else "ja"
    out = HERE / lang
    shot = tmp / "shot.png"
    common = ["--lang", lang, "--screenshot", str(shot)]

    w, h = REGION
    html = f'<div class="page region" lang="{doc["lang"]}">{region(doc)}</div>'
    render(tmp, html, w, h).convert("RGB").save(shot)

    frame = dict(radius=20, border=BORDER_STRONG, width=2)
    # 選擇模型與自訂快捷鍵並排一列，高度一樣，要放得下展開的整張快捷鍵卡片。
    pair = ["--size", "760x724", "--scale", "2"]
    if "models" in images:
        models = capture(tmp, "settings", ["empty", "--page", "model", "--picker", "default", *pair, *common],
                         click=(140, 330))  # 「全部」
        save(rounded(models, **frame), out / "models.png")
    if "shortcuts" in images:
        args = ["empty", "--page", "hotkey", "--showcase", "--shortcut-open", "0", *pair, *common]
        save(rounded(capture(tmp, "settings", args), **frame), out / "shortcuts.png")
    if "response" in images:
        args = ["done", "--response-size", RESPONSE_SIZE[lang], "--scale", "2", *common]
        save(rounded(capture(tmp, "response", args), **frame), out / "response.png")
    if "memory" in images:
        args = ["--memory", "terms", "--showcase", "--watch", "active", "--watch-app", "Tidewait.exe", "--ocr-langs", "fake",
                "--size", "760x676", "--scale", "2", *common]
        save(rounded(capture(tmp, "settings", args), **frame), out / "memory.png")

    if "hero" in images:
        panel = capture(tmp, "response", ["summary", "--response-size", "470x372", "--scale", "1.3", *common])
        rounded(panel, 14, BORDER_STRONG, 2).save(tmp / "panel.png")
        caption = trim(capture(tmp, "subtitle", ["caption", "--subtitle", "--opacity", "100", "--max-width", "720",
                                                 "--scale", "1.4", *common]))
        rounded(caption, 33, BORDER_STRONG, 2).save(tmp / "caption.png")
        save(render(tmp, hero(doc, panel.size, caption.size), 1600, 940), out / "hero.png")

    if "continuous" in images:
        watching = ["--watch", "active", "--watch-app", "Tidewait.exe", "--showcase", "--opacity", "100", *common]
        caption = trim(capture(tmp, "subtitle", [*watching, "--max-width", "640", "--scale", "2"]))
        rounded(caption, min(caption.height // 2, 48), BORDER_STRONG, 2).save(tmp / "caption.png")
        # 「連續翻譯中」的標示取自回應視窗左下角：和標示底色相同的範圍。
        footer = capture(tmp, "response", [*watching, "--watch-in", "window", "--response-size", "440x300", "--scale", "2.4"])
        same = ImageChops.difference(footer, Image.new("RGB", footer.size, BADGE)).convert("L").point(lambda v: 255 if v < 3 else 0)
        badge = footer.crop(same.getbbox())
        rounded(badge, badge.height // 2).save(tmp / "badge.png")
        save(render(tmp, continuous(source, caption.size), *STAGE), out / "continuous.png")

    if "overlay" in images:
        board = render(tmp, board_html(source), *BOARD).convert("RGB")
        board.save(tmp / "board.png")
        write_blocks(tmp / "blocks.txt", board, BOARD_TEXT[source], BOARD_TEXT[lang])
        done, bar = capture_overlay(tmp, ["--overlay", "done", "--overlay-image", str(tmp / "board.png"),
                                          "--overlay-blocks", str(tmp / "blocks.txt"), *common], board)
        done.save(tmp / "done.png")
        rounded(bar, bar.height // 2, BORDER_STRONG, 1).save(tmp / "bar.png")
        save(render(tmp, overlay(lang, bar.size), *STAGE), out / "overlay.png")


def keys(*names):
    return "".join(f'<span class="key">{name}</span>' for name in names)


def hero(doc, panel, caption):
    return f"""
<style>
.stage {{ width: 1600px; height: 940px; }}
.keys {{ left: 64px; top: 40px; }}
.doc {{ position: absolute; left: 64px; top: 128px; width: 1010px; height: 680px; border-radius: 14px; overflow: hidden; }}
.bar {{ height: 52px; background: #dfe5ec; color: #3d4756; display: flex; align-items: center; padding: 0 24px; font-size: 17px; }}
.frame {{ position: absolute; left: 24px; top: 72px; }}
</style>
<div class="stage">
  <div class="keys">{keys("Ctrl", "Alt", "Space")}</div>
  <div class="doc page" lang="{doc["lang"]}">
    <div class="bar">{doc["file"]}</div>
    <div class="frame region">{region(doc)}{CORNERS}</div>
  </div>
  <img src="panel.png" style="left:{1564 - panel[0]}px; top:84px">
  <img src="caption.png" style="left:{(1600 - caption[0]) // 2}px; top:{908 - caption[1]}px">
</div>"""


# 自己畫的夜景：燈塔、海與守燈人。只用實色。
GAME_ART = """
<svg viewBox="0 0 1424 940" width="1424" height="940" style="position:absolute; left:0; top:0">
  <rect width="1424" height="940" fill="#182644"/>
  <rect y="210" width="1424" height="150" fill="#1f3054"/>
  <rect y="360" width="1424" height="130" fill="#293c64"/>
  <g fill="#8ea3cc"><circle cx="120" cy="86" r="3"/><circle cx="300" cy="140" r="2"/><circle cx="452" cy="58" r="3"/>
    <circle cx="560" cy="120" r="2"/><circle cx="886" cy="64" r="3"/><circle cx="1330" cy="42" r="3"/>
    <circle cx="208" cy="246" r="2"/><circle cx="96" cy="330" r="2"/></g>
  <circle cx="720" cy="88" r="52" fill="#f3e3b8"/>
  <circle cx="698" cy="74" r="9" fill="#e6d19c"/><circle cx="738" cy="104" r="13" fill="#e6d19c"/>
  <path d="M372 238L1424 130V392L372 262z" fill="#4a5a78"/>
  <path d="M372 244L1424 200V322L372 257z" fill="#6c7585"/>
  <rect y="490" width="1424" height="450" fill="#1c4460"/>
  <g stroke="#2f6583" stroke-width="6" stroke-linecap="round"><path d="M560 530h130M760 560h150M640 606h90M1330 540h60M780 650h120"/></g>
  <path d="M0 560C60 500 130 486 200 484h270c50 10 70 46 110 78 40 30 60 60 70 120V940H0z" fill="#22303f"/>
  <path d="M0 600c80-60 170-76 260-74 120 2 190 60 240 130 40 60 60 130 70 284H0z" fill="#1a2531"/>
  <path d="M300 486l16-196h84l16 196z" fill="#e8e2d4"/>
  <path d="M308 392l5-52h90l5 52z" fill="#c2503f"/><path d="M302 466l4-40h104l4 40z" fill="#c2503f"/>
  <rect x="300" y="276" width="116" height="16" rx="4" fill="#394a5f"/>
  <rect x="326" y="226" width="64" height="50" fill="#ffd982"/><path d="M358 226v50" stroke="#394a5f" stroke-width="5"/>
  <path d="M314 228l44-40 44 40z" fill="#394a5f"/>
  <path d="M346 486v-32a12 12 0 0 1 24 0v32z" fill="#394a5f"/>
  <g transform="translate(964 158)">
    <path d="M66 286L-14 152" stroke="#2a4569" stroke-width="54" stroke-linecap="round"/>
    <path d="M-14 560V420c0-116 44-192 124-208h110c88 16 130 92 130 208v140z" fill="#31507a"/>
    <path d="M150 208h130l-16 70-50 34-48-34z" fill="#e3d8c2"/>
    <path d="M213 306v250" stroke="#1f3556" stroke-width="8"/>
    <g fill="#e0b45c"><circle cx="186" cy="346" r="8"/><circle cx="186" cy="396" r="8"/></g>
    <path d="M128 92c0-62 36-96 86-96s86 34 86 96v44c0 60-40 100-86 100s-86-40-86-100z" fill="#e2b08c"/>
    <path d="M126 118c16 18 30 22 46 20 20-10 64-10 84 0 16 2 30-2 46-20v36c0 70-42 112-88 112s-88-42-88-112z" fill="#d9dde2"/>
    <path d="M190 170c14 8 34 8 48 0" stroke="#8d5f49" stroke-width="7" fill="none" stroke-linecap="round"/>
    <g fill="#2a2f3a"><circle cx="182" cy="104" r="8"/><circle cx="246" cy="104" r="8"/></g>
    <path d="M112 54c6-64 50-92 102-92s96 28 102 92z" fill="#27406a"/>
    <rect x="94" y="52" width="240" height="22" rx="11" fill="#1f3556"/><circle cx="214" cy="18" r="13" fill="#e0b45c"/>
    <circle cx="-34" cy="118" r="22" fill="#e2b08c"/>
    <g transform="translate(-118 130)">
      <path d="M48 8c0-30 52-30 52 0" stroke="#8a93a3" stroke-width="8" fill="none"/>
      <rect x="30" y="6" width="88" height="18" rx="6" fill="#39465a"/><rect x="38" y="24" width="72" height="92" fill="#ffd982"/>
      <path d="M74 44c22 26 18 54 0 54s-22-28 0-54z" fill="#e8873c"/>
      <path d="M38 24v92M110 24v92" stroke="#39465a" stroke-width="8"/><rect x="26" y="114" width="96" height="20" rx="6" fill="#39465a"/>
    </g>
  </g>
</svg>
"""


def continuous(source, caption):
    """遊戲畫面＋置頂字幕；框起來的是連續翻譯的固定範圍。"""
    game = GAMES[source]
    return f"""
<style>
.stage {{ width: {STAGE[0]}px; height: {STAGE[1]}px; }}
.keys {{ left: 48px; top: 40px; }}
.keys img {{ position: static; margin-left: 16px; }}
.game {{ position: absolute; left: 48px; top: 132px; width: 1424px; height: 940px; border-radius: 16px; overflow: hidden; }}
.box {{ position: absolute; left: 64px; top: 664px; width: 1296px; height: 228px; border-radius: 16px; background: #0f1830; border: 4px solid #8fa3d4; }}
.name {{ position: absolute; left: 36px; top: -36px; height: 64px; padding: 0 32px; display: flex; align-items: center;
  border-radius: 12px; background: #2c467d; border: 4px solid #8fa3d4; color: #ffe2a3; font-size: 32px; font-weight: 700; }}
.line {{ position: absolute; left: 52px; right: 52px; top: 68px; color: #fff; font-size: 46px; line-height: 64px; }}
.next {{ position: absolute; right: 34px; bottom: 26px; }}
.watch {{ position: absolute; left: 40px; top: 608px; width: 1344px; height: 308px; }}
</style>
<div class="stage">
  <div class="keys">{keys("Ctrl", "Alt", "1")}<img src="badge.png"></div>
  <div class="game" lang="{source}">{GAME_ART}
    <div class="box"><div class="name">{game["speaker"]}</div><div class="line">{game["line"]}</div>
      <svg class="next" width="30" height="22"><path d="M0 0h30L15 22z" fill="#8fa3d4"/></svg></div>
    <div class="watch">{CORNERS}</div>
  </div>
  <img src="caption.png" style="left:{(STAGE[0] - caption[0]) // 2}px; top:{132 + 580 - caption[1]}px">
</div>"""


def board_html(source):
    """覆蓋原文的原畫面：遊戲裡的港口公告。"""
    text = BOARD_TEXT[source]
    rows = "".join(
        f'<div style="position:absolute; left:{x}px; top:{y}px; width:{w}px; font-size:{size}px; font-weight:{weight};'
        f' line-height:{line}px; text-align:{align}; color:{color}">{text[key]}</div>'
        for key, (x, y, w, size, weight, line, align, color) in BLOCKS.items()
    )
    marks = "".join(f'<rect x="92" y="{y}" width="16" height="16" rx="3" fill="#a33c22"/>' for y in (541, 593, 645))
    return f"""
<div lang="{source}" style="position:relative; width:{BOARD[0]}px; height:{BOARD[1]}px; overflow:hidden">
  <svg width="{BOARD[0]}" height="{BOARD[1]}" style="position:absolute; left:0; top:0">
    <rect width="680" height="852" fill="#182644"/>
    <rect x="44" y="186" width="236" height="56" rx="10" fill="#b23c3c"/>
    <rect x="44" y="436" width="592" height="272" rx="14" fill="#efe3c8"/>
    <g fill="none" stroke="#a33c22" stroke-width="6" stroke-linecap="round" stroke-linejoin="round">
      <path d="M548 492v96M524 508h48M508 560c4 34 22 48 40 48s36-14 40-48"/><circle cx="548" cy="480" r="11"/></g>
    <rect x="44" y="748" width="592" height="64" rx="12" fill="#1f7a70"/>{marks}
  </svg>{rows}
</div>"""


def write_blocks(path, board, sources, translations):
    """從畫面量出每一塊原文的筆畫範圍、底色與行數，寫成 `--overlay-blocks` 的檔案。"""
    rows = [f"{board.width} {board.height}"]
    for key, (x, y, w, size, weight, line, align, color) in BLOCKS.items():
        if align == "center":  # 按鈕與標籤：避開圓角
            x, y, w, line = x + 12, y + 10, w - 24, line - 20
        area = board.crop((x, y, x + w, y + line * 3 if key == "body" else y + line))
        background = max(area.getcolors(area.width * area.height))[1]
        ink = ImageChops.difference(area, Image.new("RGB", area.size, background)).convert("L").point(lambda v: 255 if v > 40 else 0)
        left, top, right, bottom = ink.getbbox()
        # 一列一列看有沒有筆畫，斷開的地方就是換行。
        filled = [ink.crop((0, r, ink.width, r + 1)).getbbox() is not None for r in range(top, bottom)] + [False]
        heights, run = [], 0
        for on in filled:
            run, done = (run + 1, 0) if on else (0, run)
            if done > size * 0.5:
                heights.append(done)
        rows.append("\t".join(map(str, [
            x + left - 3, y + top - 3, right - left + 6, bottom - top + 6, max(heights), int(weight >= 600), align.replace("left", "start"),
            "%02x%02x%02x" % background, color.lstrip("#"), len(heights), sources[key], translations[key],
        ])))
    path.write_text("\n".join(rows), encoding="utf-8")


def overlay(lang, bar):
    """左邊原文、右邊蓋上譯文。"""
    before, after = SIDES[lang]
    return f"""
<style>
.stage {{ width: {STAGE[0]}px; height: {STAGE[1]}px; }}
.side {{ position: absolute; top: 36px; font-size: 32px; line-height: 48px; font-weight: 600; color: {TEXT}; }}
.stage .shot {{ top: 104px; border-radius: 16px; }}
.keys {{ left: 48px; top: 1008px; }}
</style>
<div class="stage" lang="{lang}">
  <div class="side" style="left:48px">{before}</div><div class="side" style="left:792px">{after}</div>
  <img class="shot" src="board.png" style="left:48px"><img class="shot" src="done.png" style="left:792px">
  <svg style="position:absolute; left:740px; top:508px" width="40" height="44" fill="none" stroke="{PRIMARY}" stroke-width="6"
    stroke-linecap="round" stroke-linejoin="round"><path d="M4 22h32M22 6l16 16-16 16"/></svg>
  <div class="keys">{keys("Ctrl", "Alt", "Space")}</div>
  <img src="bar.png" style="left:{STAGE[0] - 48 - bar[0]}px; top:{1038 - bar[1] // 2}px">
</div>"""


def main():
    parser = argparse.ArgumentParser(description="產生 README 的圖片")
    parser.add_argument("langs", nargs="*", default=LANGS, help="只做這些語言（預設全部）")
    parser.add_argument("--only", metavar="圖", nargs="+", choices=IMAGES, default=IMAGES, help=f"只做這幾張：{'、'.join(IMAGES)}")
    args = parser.parse_args()
    user32.SetProcessDpiAwarenessContext(C.c_void_p(-4))
    use_hidden_desktop()
    with tempfile.TemporaryDirectory(prefix="piculet-readme-") as tmp:
        for lang in args.langs:
            build(lang, Path(tmp), args.only)


if __name__ == "__main__":
    main()
