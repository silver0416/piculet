<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/header-light.svg">
  <img alt="Piculet" src="assets/brand/header-dark.svg" height="72">
</picture>

<p>常驻于系统托盘的 Windows 原生屏幕截取 AI 助手，通过 OpenRouter 模型实时翻译、解答与摘要屏幕内容。</p>

<p>
  <a href="https://github.com/silver0416/piculet/releases/latest"><img alt="最新版本" src="https://img.shields.io/github/v/release/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <a href="LICENSE"><img alt="许可证" src="https://img.shields.io/github/license/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <img alt="操作系统" src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-2B323D?style=flat-square">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-Edition%202024-2B323D?style=flat-square">
</p>

<p>
  <a href="README.md">English</a> ·
  <a href="README.zh-TW.md">繁體中文</a> ·
  <strong>简体中文</strong> ·
  <a href="README.ja.md">日本語</a>
</p>

</div>

<p align="center">
  <img src="assets/readme/zh-CN/demo-capture.gif" alt="框选画面上的文字，并以置顶字幕显示译文" width="760">
</p>

## 下载

**[下载安装版（Piculet-Setup.exe，Windows x64）](https://github.com/silver0416/piculet/releases/latest/download/Piculet-Setup.exe)**（推荐大多数用户使用）

**[下载免安装版（Piculet.exe，Windows x64）](https://github.com/silver0416/piculet/releases/latest/download/Piculet.exe)**

历史版本、校验文件与第三方许可清单请见 [GitHub Releases](https://github.com/silver0416/piculet/releases/latest)。

- **安装版**（推荐）：仅为当前用户安装，无需管理员权限；会创建开始菜单快捷方式，并可选择创建桌面快捷方式；可在 Windows“**设置 → 应用**”中卸载。
- **免安装版**：单个可执行文件，放入任意可写入的文件夹（例如 `D:\Tools\Piculet\`）即可直接运行；请勿放在需要管理员权限的目录（如 `Program Files`），以免无法执行应用内更新。
- **更新与设置**：两种版本均支持应用内更新，且设置互通。
- **系统要求**：Windows 10（2004 及以上）或 Windows 11，64 位（x64）。
- **SmartScreen 提示**：由于安装程序与可执行文件均未进行代码签名，首次运行时 Windows SmartScreen 可能会弹出警告；点击“**更多信息**”→“**仍要运行**”即可继续。
- **校验文件哈希**：可从 Releases 页面下载 `SHA256SUMS.txt`，并在 PowerShell 中执行以下命令核对输出（请将文件名替换为您下载的文件）：
  ```powershell
  Get-FileHash .\Piculet-Setup.exe -Algorithm SHA256
  ```
- **卸载方式**：
  - **安装版**：在 Windows“**设置 → 应用**”中卸载 Piculet；卸载时会询问是否同时删除设置、翻译记忆和已下载的 OCR 模型。
  - **免安装版**：先在“设置 → 常规”中关闭“开机时自动启动”，在系统托盘右键菜单中选择“退出”，然后删除 `Piculet.exe`、设置目录 `%APPDATA%\Piculet` 以及模型目录 `%LOCALAPPDATA%\Piculet`（如曾下载 PaddleOCR 模型）。

## 特色功能

### 截取与回复

按下快捷键并框选画面上的文字，译文便会逐字显示在置顶字幕中，且不会抢走应用程序或游戏的焦点。内容较长时可改用回复窗口阅读，并可复制、更换提示词重新生成，或查看此前的结果。

<p align="center">
  <img src="assets/readme/zh-CN/response.png" alt="回复窗口界面" width="560"><br>
  <sub>回复窗口</sub>
</p>

### 连续翻译

只需划定一次对话框的区域、按一次快捷键，之后每换一句台词，字幕便会自动更新为新的译文，直到您停止为止。

<p align="center">
  <img src="assets/readme/zh-CN/demo-continuous.gif" alt="台词逐句更换时，置顶字幕自动更新译文" width="760">
</p>

### 覆盖原文

菜单、公告与物品列表的译文直接显示在原文所在位置，并采用与画面相符的底色与文字颜色。您可以随时切换回原文；画面变化时，译文会自动关闭。

<p align="center">
  <img src="assets/readme/zh-CN/demo-overlay.gif" alt="译文覆盖在原文位置，画面变化后自动关闭" width="760">
</p>

### 翻译记忆

使用 AI 模型进行连续翻译时，Piculet 会记住各个应用程序或游戏中名称与术语的译法，第二章提到的地名，到了第七章仍是同一个译名。所有条目均可查看、编辑与锁定。

<p align="center">
  <img src="assets/readme/zh-CN/demo-memory.gif" alt="地名加入翻译记忆后，在后续章节沿用相同译名" width="760">
</p>

<p align="center">
  <img src="assets/readme/zh-CN/memory.png" alt="翻译记忆界面" width="560"><br>
  <sub>翻译记忆的术语列表</sub>
</p>

### 其他功能

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/readme/zh-CN/models.png" alt="选择模型界面"><br>
      <strong>无需 API 密钥即可翻译</strong><br>
      选择 Google 翻译或 Microsoft 翻译即可免费使用；添加 API 密钥后，可使用 OpenRouter 的所有模型。
    </td>
    <td width="50%" valign="top">
      <img src="assets/readme/zh-CN/shortcuts.png" alt="自定义快捷键界面"><br>
      <strong>为每种用途设置快捷键</strong><br>
      每组快捷键均可指定专属的提示词、模型、截取区域与显示方式，例如一组翻译游戏字幕，另一组摘要文档。
    </td>
  </tr>
</table>

## 功能

- **灵活屏幕截取**：支持截取光标所在屏幕、冻结画面手动框选及固定区域截取，且 Piculet 自身窗口不会出现在截图中。
- **自定义快捷键配置集**：可添加多组全局快捷键，分别绑定独立的提示词、模型、截取区域、发送内容与显示方式，触发时不影响常规设置。
- **OpenRouter 模型浏览**：按提供商分类浏览并搜索全部模型，显示上下文长度与价格，支持自定义常用模型列表和推理强度调节。
- **本地文字识别（OCR）**：内置 Windows OCR（支持多语言并行识别并由决策模型或本地规则择优），也可按需下载 PaddleOCR 模型，仅发送纯文本。
- **免费翻译服务**：模型可改选 Google 翻译或 Microsoft 翻译，无需 API 密钥即可翻译识别出的文字。
- **连续翻译**：持续监视固定区域，台词一换就自动翻译，适用于视觉小说等逐句显示的游戏。
- **覆盖原文**：将译文直接绘制在原文所在位置，并采用从画面取样的底色与文字颜色。
- **翻译记忆**：按应用程序记住术语、角色与当前情境，使译名前后一致；所有条目均可查看、编辑与锁定。
- **置顶字幕与回复窗口**：置顶字幕不抢占焦点，支持拖动、缩放及外观自定义；回复窗口支持流式查看、复制、重新生成和历史记录。
- **内置与自定义提示词**：提供翻译、解答、摘要、解释、提取文字五组可修改与还原的内置提示词，支持 `{lang}` 目标语言替换。
- **多语言与应用内更新**：支持繁體中文、简体中文、日本語与 English 即时切换，内置更新检查、SHA-256 校验与重启自动替换。

## 开始使用

1. 前往 [OpenRouter](https://openrouter.ai/keys) 获取 API 密钥。
2. 运行 `Piculet.exe`（首次启动会自动打开设置窗口），在“模型”页粘贴 API 密钥并点击“验证”。
3. 关闭设置窗口使其常驻系统托盘，按下快捷键即可截取画面并获取回复。

模型选择“Google 翻译”或“Microsoft 翻译”时无需 API 密钥；这两项服务仅翻译本地识别出的文字。

### 默认快捷键

| 快捷键 | 作用域 | 功能 |
| --- | --- | --- |
| `Ctrl+Shift+Space` | 全局 | 屏幕截取（光标所在屏幕或固定区域） |
| `Ctrl+Alt+Space` | 全局 | 区域截取（冻结画面后拖拽框选；`Esc` 或右键取消） |
| `Esc` | 字幕／窗口显示时 | 关闭置顶字幕或隐藏窗口 |
| `Ctrl+C` | 回复窗口 | 复制回复内容 |
| `Ctrl+R` | 回复窗口 | 使用同一张截图重新生成 |
| `Ctrl+.` | 回复窗口 | 停止当前流式回复 |

系统托盘图标的右键菜单同样提供“立即截取”、“打开设置”和“退出”（检测到新版本时会在顶部显示“更新至 v…”）。连续翻译进行中时，菜单会另外显示“停止连续翻译”。

## 隐私与费用

Piculet 不包含任何遥测、统计分析或崩溃上报，仅在以下场景建立网络连接：

| 目标服务 | 触发时机 | 发送内容 |
| --- | --- | --- |
| **OpenRouter** (`openrouter.ai`) | 触发截取并生成回复 | 发送内容设为“屏幕截图”时发送截图和提示词；设为“文字识别（OCR）”时仅发送本地识别出的纯文本和提示词，**截图不会离开本机**。请求由 OpenRouter 转发至所选模型提供商。 |
| **OpenRouter Decisions API** | 开启 Windows 多语言识别且各语言结果不同时 | 仅发送各语言识别出的纯文本候选版本（不发送截图），由决策模型挑选最准确的结果。 |
| **OpenRouter**（连续翻译与翻译记忆） | 使用 AI 模型进行连续翻译期间 | 每一句新台词以本地识别出的文字发送，并附上同一轮此前最多 16 句的原文与译文，以及该应用程序翻译记忆中相关的条目。每翻译 8 句会另外发送一次请求，内容为最近的台词与当前的记忆，供模型更新记忆。每小时最多发送 600 次。 |
| **Google 翻译** (`translate.googleapis.com`、`clients5.google.com`) 与 **Microsoft 翻译** (`edge.microsoft.com`、`www.bing.com`) | 模型选择翻译服务并触发截取时 | 仅发送本地识别出的文字与目标语言（不发送截图，也无需 API 密钥）。使用的是这些服务的公开网页端点而非正式 API，可能受到次数限制或在无通知的情况下变更；所选服务不可用时，Piculet 会改用另一项服务重试。 |
| **OpenRouter 公开接口** | 启动、打开模型列表或点击“验证” | 拉取公开模型列表（不含密钥与用户数据）；点击“验证”时携带 API 密钥查询账户状态与剩余额度。 |
| **GitHub** (`api.github.com` / `github.com`) | 自动或手动检查更新、下载更新 | 仅查询最新版本信息（`User-Agent: Piculet/<版本>`，不含任何用户标识），可在“设置 → 常规 → 版本与更新”中关闭自动检查；仅在用户点击“下载更新”时下载可执行文件。 |
| **Hugging Face** (`huggingface.co`) | 用户在“截取”页手动下载 PaddleOCR 模型 | 仅下载三个锁定版本的 PP-OCRv5 mobile 模型文件（约 21 MB），并进行 SHA-256 校验。 |

- **本地文件**：设置保存在 `%APPDATA%\Piculet\settings.json`，**OpenRouter API 密钥以明文存储于该文件中**，请勿将其分享给他人或提交到版本控制。回复历史仅保存在内存中，程序退出后不会写入磁盘。翻译记忆按应用程序保存在 `%APPDATA%\Piculet\memory`（可执行文件名、最近的窗口标题、术语、角色与情境摘要），在您于“设置 → 翻译记忆”清除前会一直保留。
- **费用说明**：Piculet 为免费开源软件；模型调用与决策模型请求产生的费用由 OpenRouter 按实际用量直接向您的账户收取。Google 翻译与 Microsoft 翻译不收费。启用翻译记忆时，连续翻译每 8 句会多一次模型请求。

## 设置说明

<details>
<summary>展开查看全部设置页与选项说明</summary>

### 常规

- **界面语言**：支持繁體中文、简体中文、日本語与 English，默认为“系统默认”（按 Windows 首选语言采用首个受支持的语言，均不支持时使用英文）。未修改的内置提示词会随界面语言切换，目标语言保持不变。
- **开机时自动启动**：开机时携带 `--background` 参数启动并在系统托盘待命，不弹出设置窗口。
- **版本与更新**：支持自动检查更新（启动后及每 24 小时一次，可关闭）、应用内下载并显示进度、校验 SHA-256 与可执行文件标记，以及点击“重启并更新”自动替换主程序并清理旧版；更新不影响 `%APPDATA%\Piculet` 与 `%LOCALAPPDATA%\Piculet`。

### 模型

- **默认模型**：未单独指定模型的截取均使用此模型，初始值为 `google/gemini-3.8-flash`。
- **常用模型**：点击星标添加或移除常用模型，在设置页中可直接切换。
- **选择模型**：列出 OpenRouter 全部模型，支持按提供商筛选、按名称或 ID 搜索，并展示上下文长度与每百万 Token 价格；也可直接输入列表之外的完整模型 ID。
- **推理强度**：调节支持推理的模型的思考深度；当模型不支持完全关闭推理时，“关闭”会自动改为该模型支持的最低等级。
- **翻译服务**：“Google 翻译”与“Microsoft 翻译”列在模型选择列表中，无需 API 密钥。两者始终使用本地识别出的文字，且仅翻译为目标语言；提示词、前文与翻译记忆均不适用。

### 提示词

内置提示词支持修改和一键还原，也可添加与删除自定义提示词。内容中的 `{lang}` 会自动替换为“目标语言”。

| 提示词 | 用途 |
| --- | --- |
| 翻译 | 将画面中的文字翻译为目标语言，仅输出译文 |
| 解答 | 直接给出题目答案，并附最多三句话说明理由 |
| 摘要 | 整理为三至五个要点 |
| 解释 | 用简明语言解释画面内容 |
| 提取文字 | 逐字提取画面中的所有文字 |

### 截取

- **屏幕截图**：将图像发送给支持视觉输入的模型，可设置最大边长、图像格式（JPEG／PNG）及 JPEG 质量。
- **文字识别（OCR）**：在本地提取文字后仅发送纯文本，可使用纯文本模型，但图表、照片与排版不会发送。
  - **Windows 内置**（默认）：无需下载，单次识别一种语言（可在设置页安装尚未安装的 Windows 语言包）。开启“多语言识别”后并行使用所有已安装语言识别，结果不一致时交由决策模型（默认 `typesafe/jev-1.14`，仅收取输入费用）择优；超时 8 秒、出错、拒答或留空停用时自动改用本地规则。
  - **PaddleOCR**：单个模型同时识别繁体中文、简体中文、日文与英文。点击“下载”后保存至 `%LOCALAPPDATA%\Piculet\models`（约 21 MB）；首次使用需要加载时间，闲置两分钟后自动释放内存。

### 快捷键

- **屏幕截取**：可选“光标所在屏幕”或“固定区域”。使用固定区域时可点击“选择／重新选择”框定范围，或开启“下次执行时重新选择”（触发一次后自动关闭）。
- **区域截取**：画面冻结后拖拽框选任意区域，松开即发送。
- **自定义快捷键**：每组可单独设置名称、按键组合、提示词、模型、截取区域（光标所在屏幕、手动选择或专属固定区域）、发送内容与显示方式；未指定项继承常规设置。
- **连续翻译**：适用于截取专属固定区域的自定义快捷键。按下快捷键开始监视该区域，再按一次停止（也可通过托盘菜单停止，或关闭置顶字幕）。逐字显示的台词会等到显示完毕才发送；同一句再次出现时沿用此前的译文；触发其他截取时会自动停止监视。

### 显示与字幕

- **回复窗口**：支持设置背景不透明度（20%–100%），并提供复制、切换提示词重新生成及历史记录。
- **置顶字幕**：不抢占焦点，可设置自动隐藏秒数（或停用）、位置、字体、字号、字重、文字颜色、文字描边、面板边框、背景不透明度（0%–100%）和显示完成图标。背景不透明度为 0% 时，鼠标悬停或拖动期间会临时显示黄色边框以便定位；支持拖动移动、拖拽边角调整尺寸以及滚轮滚动。
- **覆盖原文**：在本地识别文字后，将各区块的译文覆盖在原位置，并采用从画面取样的底色与文字颜色。此显示方式固定进行翻译（不使用所选提示词），可切换“显示原文”与“显示译文”，下方画面变化时会自动关闭。搭配连续翻译时改用置顶字幕显示。

### 翻译记忆

- **自动记忆**（默认开启）：使用 AI 模型进行连续翻译时，Piculet 会为开始时位于前台的应用程序（按可执行文件名区分）保存一份记忆，内容包括固定译法的术语、角色的译名与说话语气，以及当前情境的简短摘要。每一句仅附上与其相关的条目，并在每翻译 8 句后请模型更新记忆。
- **查看与编辑**：可浏览已有记忆的应用程序，搜索、添加、编辑或删除术语与角色，修改情境摘要，或清除某个应用程序的记忆。您添加或修改过的条目会被锁定，自动更新不会更改已锁定的条目；解除锁定即可交还自动更新。
- **其他截取**：单次截取与覆盖原文也会附上文字中出现的术语与角色（不含情境摘要）。使用翻译服务时不会使用记忆。

</details>

## 从源码构建

需要 Windows 10/11（x64）、Rust 1.92 及以上（edition 2024）与 Windows SDK（MSVC 工具链）。

```powershell
cargo build --release
.\target\release\piculet.exe
```

以上构建的可执行文件需要 [Visual C++ 可再发行程序包](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)。发行版本使用以下命令构建，不需要该程序包：

```powershell
cargo build --release --config .cargo/portable.toml --target x86_64-pc-windows-msvc
```

### 开发与测试命令

```powershell
# 运行全部单元测试
cargo test --workspace

# 运行静态检查
cargo clippy --workspace --all-targets

# 使用模拟数据预览界面（demo|empty|waiting|thinking|streaming|done|failed|history）
cargo run --example ui_preview -- streaming

# 使用模拟数据预览“选择模型”界面
cargo run --example picker_preview -- --many

# 平台冒烟测试（截图、快捷键、系统托盘）
cargo run -p st-platform --example smoke
```

<details>
<summary>环境变量与项目结构</summary>

### 环境变量

| 环境变量 | 作用 |
| --- | --- |
| `PICULET_API_BASE` | 覆盖 OpenRouter API 地址（例如指向本地模拟服务器进行测试） |
| `PICULET_UPDATE_API` | 仅调试版生效：覆盖更新检查 API 地址以进行端到端更新测试 |
| `PICULET_TRANSLATE_API` | 仅调试版生效：覆盖翻译服务的端点地址（例如本地模拟服务器） |
| `PICULET_ALLOW_CAPTURE=1` | 关闭窗口防截图保护（用于截取应用自身界面） |
| `PICULET_REDUCED_MOTION=1` | 强制关闭界面动画（默认跟随 Windows 系统设置） |
| `PICULET_SLOW_MOTION` | 仅调试版生效：将动画放慢指定倍率（1–100）以便查看中间帧 |
| `RUST_LOG` | 调试版控制台日志级别，默认为 `warn` |
| `APPDATA` | 设置目录根路径，测试时可指向临时目录 |
| `LOCALAPPDATA` | PaddleOCR 模型目录根路径，测试时可指向临时目录 |

### 项目结构

| 路径 | 说明 |
| --- | --- |
| `src/main.rs` | 程序入口、单实例保护与系统事件分发 |
| `src/state.rs` | 应用状态及截取、发送、流式响应流程 |
| `src/watch.rs` | 连续翻译：监视、发送节奏、前文与翻译记忆更新 |
| `src/overlay.rs` | 覆盖原文：逐区块的翻译请求与画面变化时自动关闭 |
| `src/update.rs` | 应用内自动更新状态机与调度 |
| `src/windows.rs` | 设置窗口、回复窗口与置顶字幕的创建和定位 |
| `src/ui/` | GPUI 界面、主题样式、组件、动画与提供商图标 |
| `crates/st-config` | 设置数据模型、内置提示词与 `settings.json` 读写 |
| `crates/st-i18n` | 界面语言管理、系统语系检测与 `tr!` 宏 |
| `crates/st-ocr` | 本地文字识别：Windows OCR、引擎调度、闲置释放与排版 |
| `crates/st-paddle` | PaddleOCR PP-OCRv5 mobile（静态链接 ONNX Runtime）推理与下载 |
| `crates/st-openrouter` | OpenRouter 流式与 Decisions API 客户端 |
| `crates/st-platform` | Windows 平台层：截图、框选、全局快捷键、托盘与开机自启 |
| `crates/st-update` | GitHub Releases 检查、SHA-256 校验与可执行文件自替换 |
| `crates/st-translate` | Google 翻译与 Microsoft 翻译客户端，含端点回退 |
| `crates/st-watch` | 区域监视：画面变化检测、等待文字显示完毕与台词事件 |
| `crates/st-overlay` | 覆盖原文的文字区块排版与颜色取样 |
| `crates/st-memory` | 按应用程序保存的翻译记忆：存储、取用与模型更新 |

</details>

## 参与贡献

欢迎提交 Issue 或 Pull Request。构建方法、多语言规范与测试约定请见 [CONTRIBUTING.md](CONTRIBUTING.md)；安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告。

## 许可与第三方内容

Piculet 采用 [Apache License 2.0](LICENSE) 许可（版权声明与摘要见 [NOTICE](NOTICE)）。

- **Rust 依赖与静态链接库**：每个发布版本均附带完整许可清单 `THIRD-PARTY-LICENSES.html`（含静态链接的 [Microsoft ONNX Runtime](https://github.com/microsoft/onnxruntime)，MIT 许可）；亦可在本地运行 `cargo about generate about.hbs` 生成。
- **界面图标**：`assets/icons/` 来自 [Lucide](https://lucide.dev)（ISC 许可），部分源自 Feather（MIT 许可），详见 [assets/icons/LICENSE](assets/icons/LICENSE)。
- **提供商图标**：`assets/providers/` 为改编自 [LobeHub Icons](https://github.com/lobehub/lobe-icons) 的单色 SVG（MIT 许可），详见 [assets/providers/LICENSE](assets/providers/LICENSE)；各标识商标归原公司所有。
- **PaddleOCR 模型**：PP-OCRv5 mobile 模型（[PaddlePaddle](https://huggingface.co/PaddlePaddle)，Apache-2.0 许可）不随程序分发，仅在用户手动下载时从 Hugging Face 获取。
