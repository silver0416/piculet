"""產生 README 的圖片（四種語言），用法見同一個資料夾的 README.md。

視窗由 `ui_preview` 以假資料繪製，開在另一個看不見的桌面，只擷取這支程式自己開的視窗；有場景的圖再用 Microsoft Edge
的無介面模式合成。
"""

import argparse
import ctypes as C
import sys
import tempfile
from pathlib import Path

sys.dont_write_bytecode = True  # 不在這個資料夾留下 __pycache__

import demos
from common import *

# 各語言譯文長短不同，視窗大小分開給。
RESPONSE_SIZE = {"zh-TW": "520x460", "zh-CN": "520x460", "ja": "560x460", "en": "560x460"}
STILLS = ["hero", "models", "shortcuts", "response", "memory"]
IMAGES = [*STILLS, *demos.DEMOS]


def region(doc):
    figure = FIGURE.replace("CLEARANCE", doc["clearance"])
    body = "".join(f"<p>{p}</p>" for p in doc["body"])
    return (f'<div class="text"><div class="chapter">{doc["chapter"]}</div><h1>{doc["title"]}</h1>{body}</div>'
            f'<figure>{figure}<figcaption>{doc["figure"]}</figcaption></figure>')


def build(lang, tmp, images):
    doc = DOCS["ja" if lang == "en" else "en"]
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
            for name in args.only:
                if name in demos.DEMOS:
                    demos.build(name, lang, Path(tmp))


if __name__ == "__main__":
    main()
