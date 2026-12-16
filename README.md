<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/header-light.svg">
  <img alt="Piculet" src="assets/brand/header-dark.svg" height="72">
</picture>

<p>A native Windows system-tray AI screen assistant that captures your screen and streams translations, answers, or summaries via OpenRouter.</p>

<p>
  <a href="https://github.com/silver0416/piculet/releases/latest"><img alt="Latest Release" src="https://img.shields.io/github/v/release/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <img alt="Platform" src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-2B323D?style=flat-square">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-Edition%202024-2B323D?style=flat-square">
</p>

<p>
  <strong>English</strong> ·
  <a href="README.zh-TW.md">繁體中文</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a>
</p>

</div>

<p align="center">
  <img src="assets/readme/en/demo-capture.gif" alt="Selecting text on the screen and reading its translation in a subtitle" width="760">
</p>

## Download

**[Download the installer (Piculet-Setup.exe, Windows x64)](https://github.com/silver0416/piculet/releases/latest/download/Piculet-Setup.exe)** (recommended)

**[Download the portable version (Piculet.exe, Windows x64)](https://github.com/silver0416/piculet/releases/latest/download/Piculet.exe)**

See [GitHub Releases](https://github.com/silver0416/piculet/releases/latest) for release notes, checksums, and third-party license notices.

- **Installer** (recommended): Installs Piculet for the current user only and does not require administrator rights. It adds a Start menu shortcut and an entry in Windows **Settings → Apps** for uninstalling, and can also create a desktop shortcut if you choose.
- **Portable**: Single standalone executable with no installer. Place it in any writable folder (for example `D:\Tools\Piculet\`) and run it directly. Avoid protected folders such as `Program Files` so in-app updates can replace the binary without elevation.
- **Updates and settings**: Both editions support in-app updates and share the same settings.
- **System requirements**: Windows 10 (version 2004 or later) or Windows 11, 64-bit (x64).
- **Windows SmartScreen**: The installer and the executable are not code-signed, so SmartScreen may show a warning on first launch. Click **More info** → **Run anyway** to continue.
- **Verify integrity**: Download `SHA256SUMS.txt` from the release page and compare it against the output of the following command (replace the file name with the one you downloaded):
  ```powershell
  Get-FileHash .\Piculet-Setup.exe -Algorithm SHA256
  ```
- **Uninstall**:
  - **Installer**: Uninstall Piculet from Windows **Settings → Apps**. You will be asked whether to also delete your settings, translation memory, and downloaded OCR models.
  - **Portable**: Disable **Launch at startup** under **Settings → General**, select **Quit** from the system tray menu, and delete `Piculet.exe`, `%APPDATA%\Piculet` (settings), and `%LOCALAPPDATA%\Piculet` (optional PaddleOCR models).

## Highlights

### Capture and response

Press a shortcut and drag over any text on the screen. The translation streams into an always-on-top subtitle that never takes focus away from your app or game. For longer answers, use the response window to read, copy, regenerate with another prompt, or look back at earlier results.

<p align="center">
  <img src="assets/readme/en/response.png" alt="Response window" width="560"><br>
  <sub>Response window</sub>
</p>

### Continuous translation

Mark the dialogue box once and press the shortcut once. From then on, the subtitle follows every new line by itself until you stop it.

<p align="center">
  <img src="assets/readme/en/demo-continuous.gif" alt="The subtitle updating by itself as each line of dialogue changes" width="760">
</p>

### Over the original

Menus, notices, and item lists are translated right where they are, in colors that match the screen. You can switch back to the original at any time, and the translation closes by itself when the screen changes.

<p align="center">
  <img src="assets/readme/en/demo-overlay.gif" alt="Translations covering the original text, then closing when the screen changes" width="760">
</p>

### Translation memory

During continuous translation with an AI model, Piculet remembers how the names and terms of each app or game were translated, so a place mentioned in chapter 2 still has the same name in chapter 7. Every entry can be reviewed, edited, and locked.

<p align="center">
  <img src="assets/readme/en/demo-memory.gif" alt="A place name entering translation memory and keeping the same translation in a later chapter" width="760">
</p>

<p align="center">
  <img src="assets/readme/en/memory.png" alt="Translation memory" width="560"><br>
  <sub>Terms in translation memory</sub>
</p>

### More

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/readme/en/models.png" alt="Model picker"><br>
      <strong>Translate without an API key</strong><br>
      Choose Google Translate or Microsoft Translator to translate for free, or add an API key to use any OpenRouter model.
    </td>
    <td width="50%" valign="top">
      <img src="assets/readme/en/shortcuts.png" alt="Custom shortcuts"><br>
      <strong>A shortcut for each task</strong><br>
      Give each shortcut its own prompt, model, capture area, and display mode: one for game subtitles, another for summarizing documents.
    </td>
  </tr>
</table>

## Features

- **Flexible screen capture**: Capture the monitor under the cursor, drag to select a region on a frozen screen, or reuse a fixed region; Piculet windows are excluded from captures.
- **Custom shortcut profiles**: Create multiple global shortcuts, each bound to its own prompt, model, capture area, content mode, and display mode without changing your default settings.
- **OpenRouter model browser**: Browse and search all OpenRouter models by provider with context length and pricing, manage favorite models, and configure reasoning effort.
- **Local OCR**: Extract text locally with built-in Windows OCR (including multilingual recognition with a decision model or local fallback) or optional PaddleOCR models so screenshots stay on your machine.
- **Free translation services**: Choose Google Translate or Microsoft Translator in place of an AI model to translate recognized text without an API key.
- **Continuous translation**: Watch a fixed region and translate each new line of dialogue as it appears, for visual novels and other games that show one line at a time.
- **Over-the-original display**: Draw each translation on top of the text it replaces, using the background and text colors sampled from the screen.
- **Translation memory**: Remember terms, characters, and the current situation per application so translations stay consistent; every entry can be reviewed, edited, and locked.
- **Subtitle overlay and response window**: Display responses as a non-focus-stealing, resizable floating subtitle or in a full response window with copy, regenerate, and session history.
- **Built-in and custom prompts**: Edit or reset five built-in prompts (Translate, Answer, Summarize, Explain, Extract text) with `{lang}` substitution, or add your own.
- **Multilingual UI and in-app updates**: Switch immediately between Traditional Chinese, Simplified Chinese, Japanese, and English, and update in-app with SHA-256 verification.

## Getting Started

1. Create an API key at [OpenRouter](https://openrouter.ai/keys).
2. Run `Piculet.exe` (Settings opens automatically on first run), paste your API key under **Models**, and click **Verify**.
3. Close the Settings window to leave Piculet running in the system tray, then press a shortcut to capture and stream a response.

No API key is needed if you select **Google Translate** or **Microsoft Translator** as the model; these services translate locally recognized text only.

### Default Shortcuts

| Shortcut | Scope | Action |
| --- | --- | --- |
| `Ctrl+Shift+Space` | Global | Screen capture (monitor under cursor or fixed region) |
| `Ctrl+Alt+Space` | Global | Region capture (drag on frozen screen; `Esc` or right-click to cancel) |
| `Esc` | Active subtitle / window | Dismiss subtitle overlay or hide window |
| `Ctrl+C` | Response window | Copy response text |
| `Ctrl+R` | Response window | Regenerate from the same screenshot |
| `Ctrl+.` | Response window | Stop the active stream |

The system tray menu also provides **Capture now**, **Open settings**, and **Quit** (plus **Update to v…** at the top when a newer release is available). While continuous translation is running, the menu also shows **Stop continuous translation**.

## Privacy and Cost

Piculet includes no telemetry, analytics, or crash reporting. Network requests are made only in the following cases:

| Destination | When | Data Sent |
| --- | --- | --- |
| **OpenRouter** (`openrouter.ai`) | When you trigger a capture | In **Screenshot** mode, sends the captured image and prompt. In **Text recognition (OCR)** mode, OCR runs locally and only the extracted text and prompt are sent—**screenshots never leave your computer**. Requests are routed by OpenRouter to your chosen model's provider. |
| **OpenRouter Decisions API** | When Windows multilingual OCR produces differing outputs | Sends only the candidate OCR text strings (never the screenshot) to select the best recognition result. |
| **OpenRouter** (continuous translation and memory) | While continuous translation runs with an AI model | Each new line is sent as locally recognized text, together with up to 16 earlier lines of the same session (source and translation) and the matching entries of the application's translation memory. After every 8 translated lines, one additional request sends the recent lines and the current memory so the model can update it. At most 600 requests are sent per hour. |
| **Google Translate** (`translate.googleapis.com`, `clients5.google.com`) and **Microsoft Translator** (`edge.microsoft.com`, `www.bing.com`) | When you capture with a translation service selected as the model | Sends only the locally recognized text and the target language (never the screenshot, and no API key). These are the services' public web endpoints rather than an official API, so they may be rate-limited or change without notice. If the selected service is unavailable, Piculet retries with the other one. |
| **OpenRouter metadata endpoints** | On startup, opening the model picker, or clicking **Verify** | Fetches public model lists (no key or user data). Clicking **Verify** sends your API key to check account status and remaining credits. |
| **GitHub** (`api.github.com` / `github.com`) | Update checks and user-initiated update downloads | Queries the latest release metadata (`User-Agent: Piculet/<version>`, no user identifiers). Automatic checks can be disabled under **Settings → General → Version and updates**. Downloads occur only when you click **Download update**. |
| **Hugging Face** (`huggingface.co`) | When you click **Download** for PaddleOCR | Downloads three pinned PP-OCRv5 mobile model files (~21 MB) and verifies their SHA-256 hashes. |

- **Local storage**: Settings are saved in `%APPDATA%\Piculet\settings.json`. **Your OpenRouter API key is stored in plaintext in this file**—do not share it or commit it to version control. Response history is held in memory only and is cleared when the app exits. Translation memory is saved per application in `%APPDATA%\Piculet\memory` (executable name, last window title, terms, characters, and summary) and is kept until you clear it under **Settings → Memory**.
- **Cost**: Piculet is free and open source. Model inference and decision-model usage are billed directly to your OpenRouter account according to the models you choose. Google Translate and Microsoft Translator are free of charge. Translation memory adds one model request for every 8 lines translated continuously.

## Settings Reference

<details>
<summary>Expand all settings sections</summary>

### General

- **Interface language**: Supports Traditional Chinese, Simplified Chinese, Japanese, and English. Defaults to **System default** (matches the first supported entry in your Windows preferred languages, falling back to English). Unmodified built-in prompts follow the UI language while the target language remains unchanged.
- **Launch at startup**: Starts Piculet with `--background` so it stays in the system tray without opening Settings.
- **Version and updates**: Checks GitHub Releases automatically after startup and once every 24 hours (can be turned off). Supports in-app download with progress, SHA-256 and executable marker verification, and **Restart and update** to replace the binary and clean up the previous executable while keeping `%APPDATA%\Piculet` and `%LOCALAPPDATA%\Piculet` intact.

### Models

- **Default model**: Used whenever a capture does not specify an override (initial default: `google/gemini-3.8-flash`).
- **Favorite models**: Pin or unpin models with the star toggle for quick switching.
- **Select model**: Browse all OpenRouter models grouped by provider, search by name or ID, inspect context window and per-million-token pricing, or enter any custom model ID directly.
- **Reasoning effort**: Configures thinking depth for reasoning-capable models. When a model does not allow disabling reasoning completely, **Off** selects its lowest supported effort level.
- **Translation services**: **Google Translate** and **Microsoft Translator** are listed in the model picker and need no API key. They always work from locally recognized text and translate into the target language only; prompts, previous lines, and translation memory do not apply.

### Prompts

Built-in prompts can be edited or restored to defaults, and custom prompts can be added or removed. `{lang}` is replaced with your configured **Target language**.

| Prompt | Purpose |
| --- | --- |
| Translate | Translates visible text into the target language only |
| Answer | Provides the answer directly followed by up to three sentences of explanation |
| Summarize | Condenses screen content into three to five bullet points |
| Explain | Explains what is on screen in plain language |
| Extract text | Transcribes visible text verbatim |

### Capture

- **Screenshot**: Sends the captured image to a vision-capable model, with configurable max dimension, image format (JPEG/PNG), and JPEG quality.
- **Text recognition (OCR)**: Extracts text locally and sends plain text only, enabling text-only models (charts, photos, and layout are not transmitted).
  - **Windows built-in** (default): Requires no download and recognizes one language at a time (additional Windows OCR language packs can be installed from Settings). Enabling **Multilingual recognition** runs all installed languages in parallel and uses a decision model (default `typesafe/jev-1.14`, input tokens only) when outputs differ, falling back to local scoring on an 8-second timeout, error, refusal, or when left blank.
  - **PaddleOCR**: Single model recognizing Traditional Chinese, Simplified Chinese, Japanese, and English simultaneously. Downloaded on demand (~21 MB) to `%LOCALAPPDATA%\Piculet\models` and unloaded after two minutes of idle time.

### Shortcuts

- **Screen capture**: Targets either the monitor with the cursor or a fixed region. Fixed regions can be reselected manually or via **Reselect on next use** (automatically turns off after one capture).
- **Region capture**: Freezes the screen so you can drag to select any rectangle and send immediately on release.
- **Custom shortcuts**: Each entry configures its own name, key combination, prompt, model, capture mode (screen, manual selection, or its own fixed region), content mode, and display mode. Any unset field inherits your general settings.
- **Continuous translation**: Available on a custom shortcut that captures its own fixed region. Press the shortcut to start watching the region and press it again to stop (or use the tray menu, or dismiss the subtitle). Piculet waits for text that appears letter by letter to finish before sending it, reuses the earlier translation when a line reappears, and stops watching when you trigger any other capture.

### Display and Subtitle

- **Response window**: Configurable background opacity (20%–100%) with copy, prompt-switching regeneration, and in-session history.
- **Subtitle**: Always-on-top, non-focus-stealing overlay with configurable auto-hide timeout, position, font family, font size, font weight, text color, text outline, panel border, background opacity (0%–100%), and completion icon. At 0% opacity, hovering or dragging temporarily highlights the panel bounds with a yellow outline; drag to reposition, drag edges or corners to resize, and scroll long responses.
- **Over the original**: Recognizes the text locally, then covers each block with its translation at the same position, using the background and text colors sampled from the screen. This mode always translates (the selected prompt is not used), lets you switch between **Show original** and **Show translation**, and closes by itself when the screen underneath changes. With continuous translation, the subtitle is used instead.

### Memory

- **Automatic memory** (on by default): During continuous translation with an AI model, Piculet keeps a memory for the application that was in the foreground when you started, identified by its executable name. It holds terms with fixed translations, characters with their translated names and manner of speaking, and a short summary of the current situation. Only the entries relevant to a line are sent with it, and the model is asked to update the memory after every 8 translated lines.
- **Review and edit**: Browse the applications that have a memory; search, add, edit, or delete terms and characters; edit the summary; or clear an application's memory. Entries you add or change are locked, and automatic updates never alter a locked entry. Unlock an entry to hand it back to automatic updates.
- **Other captures**: Single captures and the over-the-original display also include remembered terms and characters that appear in the captured text (the summary is not included). Memory is not used with translation services.

</details>

## Building from Source

Requires Windows 10/11 (x64), Rust 1.92+ (edition 2024), and the Windows SDK (MSVC toolchain).

```powershell
cargo build --release
.\target\release\piculet.exe
```

This build requires the [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist). Release binaries are built with the following command and do not need it:

```powershell
cargo build --release --config .cargo/portable.toml --target x86_64-pc-windows-msvc
```

### Development Commands

```powershell
# Run workspace unit tests
cargo test --workspace

# Run Clippy checks
cargo clippy --workspace --all-targets

# Preview UI with fixture data (demo|empty|waiting|thinking|streaming|done|failed|history)
cargo run --example ui_preview -- streaming

# Preview the model picker with fixture data
cargo run --example picker_preview -- --many

# Platform smoke test (capture, hotkeys, system tray)
cargo run -p st-platform --example smoke
```

<details>
<summary>Environment Variables and Project Structure</summary>

### Environment Variables

| Variable | Description |
| --- | --- |
| `PICULET_API_BASE` | Override the OpenRouter API base URL (for example, a local mock server) |
| `PICULET_UPDATE_API` | Debug builds only: override the update API base URL for end-to-end update testing |
| `PICULET_TRANSLATE_API` | Debug builds only: override the translation service endpoints (for example, a local mock server) |
| `PICULET_ALLOW_CAPTURE=1` | Allow Piculet windows to appear in screenshots (useful for documentation captures) |
| `PICULET_REDUCED_MOTION=1` | Force-disable UI animations (otherwise follows Windows system settings) |
| `PICULET_SLOW_MOTION` | Debug builds only: slow down animations by a factor (1–100) for frame inspection |
| `RUST_LOG` | Console log level in debug builds (default: `warn`) |
| `APPDATA` | Base directory for settings; redirect to a temp folder during testing |
| `LOCALAPPDATA` | Base directory for PaddleOCR models; redirect to a temp folder during testing |

### Project Structure

| Path | Responsibility |
| --- | --- |
| `src/main.rs` | Entry point, single-instance guard, system event dispatch |
| `src/state.rs` | Application state and capture → request → stream lifecycle |
| `src/watch.rs` | Continuous translation: watching, pacing, previous-line context, and translation memory updates |
| `src/overlay.rs` | Over-the-original display: per-block translation requests and dismissal when the screen changes |
| `src/update.rs` | In-app update state machine and scheduler |
| `src/windows.rs` | Settings, response, and subtitle window creation and positioning |
| `src/ui/` | GPUI views, theme tokens, components, animations, and provider icons |
| `crates/st-config` | Settings schema, built-in prompts, and `settings.json` persistence |
| `crates/st-i18n` | Locale state, OS language detection, and `tr!` macro |
| `crates/st-ocr` | Local OCR: Windows OCR, engine scheduling, idle unloading, and layout |
| `crates/st-paddle` | PaddleOCR PP-OCRv5 mobile (statically linked ONNX Runtime) inference and download |
| `crates/st-openrouter` | OpenRouter streaming and Decisions API client |
| `crates/st-platform` | Windows platform layer: capture, region picker, global hotkeys, tray, and autostart |
| `crates/st-update` | GitHub Releases check, SHA-256 verification, and executable self-replacement |
| `crates/st-translate` | Google Translate and Microsoft Translator clients with endpoint fallback |
| `crates/st-watch` | Region watching: change detection, waiting for text to settle, and line events |
| `crates/st-overlay` | Text block layout and color sampling for the over-the-original display |
| `crates/st-memory` | Per-application translation memory: storage, recall, and model-driven updates |

</details>

## Contributing

Bug reports and pull requests are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for build setup, localization rules, and testing guidelines, and [SECURITY.md](SECURITY.md) for private vulnerability reporting.

## License and Third-Party Notices

Piculet is licensed under the [Apache License 2.0](LICENSE) (see [NOTICE](NOTICE)).

- **Rust dependencies and statically linked libraries**: Full license texts are published as `THIRD-PARTY-LICENSES.html` with each release (including statically linked [Microsoft ONNX Runtime](https://github.com/microsoft/onnxruntime), MIT License), or can be generated locally with `cargo about generate about.hbs`.
- **UI icons**: `assets/icons/` are from [Lucide](https://lucide.dev) (ISC License), with select icons derived from Feather (MIT License); see [assets/icons/LICENSE](assets/icons/LICENSE).
- **Provider icons**: `assets/providers/` are monochrome SVGs derived from [LobeHub Icons](https://github.com/lobehub/lobe-icons) (MIT License); see [assets/providers/LICENSE](assets/providers/LICENSE). All depicted trademarks belong to their respective owners.
- **PaddleOCR models**: PP-OCRv5 mobile models ([PaddlePaddle](https://huggingface.co/PaddlePaddle), Apache-2.0 License) are not bundled with Piculet and are downloaded from Hugging Face only at the user's request.
