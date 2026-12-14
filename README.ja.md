<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/brand/header-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/brand/header-light.svg">
  <img alt="Piculet" src="assets/brand/header-dark.svg" height="72">
</picture>

<p>通知領域に常駐する Windows ネイティブの画面キャプチャ AI アシスタント。OpenRouter 経由で画面の翻訳・解答・要約をリアルタイムに表示します。</p>

<p>
  <a href="https://github.com/silver0416/piculet/releases/latest"><img alt="最新リリース" src="https://img.shields.io/github/v/release/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <a href="LICENSE"><img alt="ライセンス" src="https://img.shields.io/github/license/silver0416/piculet?style=flat-square&color=4FB8F5"></a>
  <img alt="対応 OS" src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-2B323D?style=flat-square">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-Edition%202024-2B323D?style=flat-square">
</p>

<p>
  <a href="README.md">English</a> ·
  <a href="README.zh-TW.md">繁體中文</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <strong>日本語</strong>
</p>

</div>

<p align="center">
  <img src="assets/readme/ja/hero.png" alt="Piculet の字幕オーバーレイと応答ウィンドウ">
</p>

## ダウンロード

**[最新版をダウンロード（Piculet.exe / Windows x64）](https://github.com/silver0416/piculet/releases/latest/download/Piculet.exe)**

リリースノートやチェックサム、サードパーティライセンス一覧は [GitHub Releases](https://github.com/silver0416/piculet/releases/latest) から入手できます。

- **インストール不要**：単一の実行ファイルです。書き込み可能な任意のフォルダ（例：`D:\Tools\Piculet\`）に配置して実行してください。アプリ内更新を正常に動作させるため、`Program Files` など管理者権限が必要なフォルダは避けてください。
- **動作環境**：Windows 10（バージョン 2004 以降）または Windows 11、64 ビット（x64）。
- **SmartScreen 警告について**：コード署名が施されていないため、初回起動時に Windows SmartScreen の警告が表示される場合があります。「**詳細情報**」→「**実行**」をクリックして起動してください。
- **ハッシュ値の検証**：リリースページから `SHA256SUMS.txt` を取得し、PowerShell で以下の出力と照合できます。
  ```powershell
  Get-FileHash .\Piculet.exe -Algorithm SHA256
  ```
- **アンインストール**：「設定 → 一般」で「Windows の起動時に自動起動」をオフにし、通知領域の右クリックメニューから「終了」を選んだあと、`Piculet.exe`、設定フォルダ `%APPDATA%\Piculet`、モデルフォルダ `%LOCALAPPDATA%\Piculet`（PaddleOCR をダウンロードした場合）を削除します。

## 主な機能

- **柔軟な画面キャプチャ**：カーソルのある画面全体、静止画面での範囲ドラッグ選択、固定範囲のキャプチャに対応し、Piculet 自身のウィンドウは写り込みません。
- **カスタムショートカットとプロファイル**：複数のグローバルショートカットを追加し、プロンプト・モデル・キャプチャ範囲・送信内容・表示方法を個別に割り当てられます（既定設定は変更されません）。
- **OpenRouter モデル一覧**：プロバイダー別の閲覧や名前・ID 検索、コンテキスト長・料金の確認、お気に入りモデルの管理、推論レベルの設定に対応しています。
- **ローカル文字認識（OCR）**：Windows 標準 OCR（多言語同時認識＋判定モデルまたはローカル規則による選択）と、必要に応じてダウンロードできる PaddleOCR に対応し、テキストのみを送信できます。
- **無料の翻訳サービス**：AI モデルの代わりに Google 翻訳または Microsoft 翻訳を選ぶと、API キーなしで認識したテキストを翻訳できます。
- **連続翻訳**：固定範囲を監視し、台詞が切り替わるたびに自動で翻訳します。ビジュアルノベルなど、1 行ずつ表示されるゲームに向いています。
- **原文に重ねる表示**：訳文を原文の位置にそのまま描画し、画面から取得した背景色と文字色を使います。
- **翻訳メモリ**：アプリごとに用語・人物・現在の状況を記憶して訳語を一貫させます。すべての項目を確認・編集・ロックできます。
- **字幕と応答ウィンドウ**：フォーカスを奪わない最前面字幕（移動・リサイズ・外観カスタマイズ対応）と、コピー・再生成・履歴参照を備えた応答ウィンドウを切り替えられます。
- **組み込み・カスタムプロンプト**：翻訳・解答・要約・解説・テキスト抽出の 5 種類の編集・復元可能なプロンプトに加え、`{lang}` 置換に対応したカスタムプロンプトを作成できます。
- **多言語 UI とアプリ内更新**：繁體中文・简体中文・日本語・English を即時切り替えでき、SHA-256 検証付きのアプリ内更新に対応しています。

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/ja/models.png" alt="モデル選択画面"><br>
      <sub>モデル一覧とお気に入り</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/ja/shortcuts.png" alt="カスタムショートカット画面"><br>
      <sub>カスタムショートカットと個別設定</sub>
    </td>
  </tr>
</table>

<p align="center">
  <img src="assets/readme/ja/response.png" alt="応答ウィンドウ" width="560"><br>
  <sub>ストリーミング応答ウィンドウ</sub>
</p>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/readme/ja/continuous.png" alt="連続翻訳の画面"><br>
      <sub>連続翻訳と字幕</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/readme/ja/overlay.png" alt="「原文に重ねる」の画面"><br>
      <sub>原文に重ねる</sub>
    </td>
  </tr>
</table>

<p align="center">
  <img src="assets/readme/ja/memory.png" alt="翻訳メモリの画面" width="560"><br>
  <sub>翻訳メモリの用語一覧</sub>
</p>

## はじめに

1. [OpenRouter](https://openrouter.ai/keys) で API キーを取得します。
2. `Piculet.exe` を起動し（初回は設定ウィンドウが開きます）、「モデル」タブに API キーを貼り付けて「検証」を押します。
3. 設定ウィンドウを閉じると通知領域に常駐します。ショートカットキーを押すと画面をキャプチャして応答を表示します。

モデルに「Google 翻訳」または「Microsoft 翻訳」を選んだ場合、API キーは不要です。これらのサービスはローカルで認識したテキストのみを翻訳します。

### 既定のショートカットキー

| ショートカット | 適用範囲 | 動作 |
| --- | --- | --- |
| `Ctrl+Shift+Space` | グローバル | 画面キャプチャ（カーソルのある画面または固定範囲） |
| `Ctrl+Alt+Space` | グローバル | 範囲キャプチャ（画面を静止してドラッグ選択。`Esc` または右クリックで中止） |
| `Esc` | 字幕・ウィンドウ表示中 | 字幕を閉じる／ウィンドウを非表示にする |
| `Ctrl+C` | 応答ウィンドウ | 応答テキストをコピー |
| `Ctrl+R` | 応答ウィンドウ | 同じスクリーンショットから再生成 |
| `Ctrl+.` | 応答ウィンドウ | 生成中のストリーミングを停止 |

通知領域アイコンの右クリックメニューからも「今すぐキャプチャ」「設定を開く」「終了」（新バージョンがある場合は最上部に「v… に更新」）を実行できます。連続翻訳の実行中は、メニューに「連続翻訳を停止」も表示されます。

## プライバシーと料金

Piculet にはテレメトリ、利用状況の分析、クラッシュレポート送信は一切含まれていません。外部通信は以下の場合のみ発生します。

| 通信先 | タイミング | 送信される内容 |
| --- | --- | --- |
| **OpenRouter** (`openrouter.ai`) | キャプチャ実行時 | 送信内容が「スクリーンショット」の場合は画像とプロンプトを送信します。「文字認識（OCR）」の場合はローカルで抽出したテキストとプロンプトのみを送信し、**スクリーンショットは端末外に送信されません**。リクエストは OpenRouter から選択したモデルのプロバイダーへ転送されます。 |
| **OpenRouter Decisions API** | Windows 多言語認識で言語ごとの結果が異なる場合 | 各言語で認識されたテキスト候補のみを送信し（画像は送信しません）、判定モデルで最も適切な結果を選択します。 |
| **OpenRouter**（連続翻訳と翻訳メモリ） | AI モデルで連続翻訳を実行している間 | 新しい台詞ごとに、ローカルで認識したテキストを送信します。同じセッションの直前最大 16 行（原文と訳文）と、そのアプリの翻訳メモリのうち関連する項目も併せて送信します。8 行翻訳するごとに、直近の台詞と現在のメモリを送信してモデルに更新させるリクエストを 1 回追加で行います。送信は 1 時間あたり最大 600 回です。 |
| **Google 翻訳** (`translate.googleapis.com`、`clients5.google.com`) および **Microsoft 翻訳** (`edge.microsoft.com`、`www.bing.com`) | モデルに翻訳サービスを選んでキャプチャしたとき | ローカルで認識したテキストと翻訳先言語のみを送信します（スクリーンショットは送信せず、API キーも不要です）。正式な API ではなく各サービスの公開 Web エンドポイントを利用するため、回数制限を受けたり予告なく変更されたりする場合があります。選択したサービスが利用できない場合は、もう一方のサービスで再試行します。 |
| **OpenRouter 公開エンドポイント** | 起動時・モデル一覧表示時・「検証」押下時 | 公開モデル一覧の取得（API キーや個人データは送信しません）。「検証」押下時のみ API キーを送信して残高と有効性を確認します。 |
| **GitHub** (`api.github.com` / `github.com`) | 自動・手動の更新確認、更新のダウンロード | 最新リリース情報の照会のみ（`User-Agent: Piculet/<バージョン>`、識別情報なし）。「設定 → 一般 → バージョンと更新」で自動確認をオフにできます。ダウンロードはユーザーが「更新をダウンロード」を押したときのみ実行されます。 |
| **Hugging Face** (`huggingface.co`) | 「キャプチャ」設定で PaddleOCR をダウンロードしたとき | バージョン固定の PP-OCRv5 mobile モデル 3 ファイル（約 21 MB）のみを取得し、SHA-256 を検証します。 |

- **ローカル保存**：設定は `%APPDATA%\Piculet\settings.json` に保存されます。**OpenRouter の API キーはこのファイル内に平文で保存されるため**、他者との共有やバージョン管理への追加は避けてください。応答履歴はメモリ内のみに保持され、終了時に破棄されます。翻訳メモリはアプリごとに `%APPDATA%\Piculet\memory` へ保存され（実行ファイル名、直近のウィンドウタイトル、用語、人物、要約）、「設定 → 翻訳メモリ」で消去するまで保持されます。
- **料金**：Piculet 本体は無料のオープンソースソフトウェアです。モデル推論および判定モデルの利用料は、OpenRouter からユーザーのアカウントへ直接請求されます。Google 翻訳と Microsoft 翻訳は無料です。翻訳メモリを有効にすると、連続翻訳 8 行ごとにモデルへのリクエストが 1 回追加されます。

## 設定リファレンス

<details>
<summary>各設定タブの項目一覧を展開</summary>

### 一般

- **表示言語**：繁體中文・简体中文・日本語・English に対応。既定は「システムの既定」（Windows の優先言語リストから最初に対応する言語を選び、非対応の場合は英語）。未編集の組み込みプロンプトは表示言語に連動し、出力言語は変更されません。
- **Windows の起動時に自動起動**：`--background` 引数付きで起動し、設定ウィンドウを開かずに通知領域へ常駐します。
- **バージョンと更新**：起動後および 24 時間ごとの自動確認（オン／オフ可）、進捗表示付きのアプリ内ダウンロード、SHA-256 と実行ファイル識別子の検証、「再起動して更新」による自動置換と旧バイナリの削除に対応しています。`%APPDATA%\Piculet` と `%LOCALAPPDATA%\Piculet` は保持されます。

### モデル

- **既定のモデル**：個別にモデル指定がないキャプチャで使用されます（初期値：`google/gemini-3.8-flash`）。
- **お気に入りのモデル**：星アイコンで追加・削除し、設定画面から素早く切り替えられます。
- **モデルを選択**：OpenRouter の全モデルをプロバイダー別に閲覧し、名前・ID 検索やコンテキスト長・100 万トークンあたり料金の確認ができます。一覧外のモデル ID を直接入力することも可能です。
- **推論レベル**：推論対応モデルの思考の深さを設定します。完全なオフに対応していないモデルでは「オフ」選択時に最低レベルが適用されます。
- **翻訳サービス**：「Google 翻訳」と「Microsoft 翻訳」はモデル選択の一覧に表示され、API キーは不要です。常にローカルで認識したテキストを使い、翻訳先言語への翻訳のみを行います。プロンプト、前の行、翻訳メモリは適用されません。

### プロンプト

組み込みプロンプトは編集・既定値への復元が可能で、カスタムプロンプトも自由に追加・削除できます。本文中の `{lang}` は「出力言語」に置換されます。

| プロンプト | 用途 |
| --- | --- |
| 翻訳 | 画面内のテキストを出力言語へ翻訳し、訳文のみを出力 |
| 解答 | 問題の答えを直接示し、3 文以内で理由を説明 |
| 要約 | 画面内容を 3〜5 個の要点に整理 |
| 解説 | 画面の内容を分かりやすく簡潔に説明 |
| テキスト抽出 | 画面内の文字をそのまま書き出し |

### キャプチャ

- **スクリーンショット**：画像入力対応モデルへ画像を送信します。最大辺、画像形式（JPEG／PNG）、JPEG 品質を設定できます。
- **文字認識（OCR）**：ローカルで文字を抽出してテキストのみを送信するため、テキスト専用モデルも利用できます（図表・写真・レイアウトは送信されません）。
  - **Windows 標準**（既定）：ダウンロード不要で、1 回につき 1 言語を認識します（未導入の Windows OCR 言語パックも設定画面から追加可能）。「多言語認識」を有効にすると導入済みの全言語で並列認識し、結果が異なる場合のみ判定モデル（既定：`typesafe/jev-1.14`、入力トークンのみ課金）で選択します。8 秒タイムアウト・エラー・拒否・空欄時はローカル規則へフォールバックします。
  - **PaddleOCR**：1 つのモデルで繁体字・簡体字・日本語・英語を同時に認識します。「ダウンロード」後に `%LOCALAPPDATA%\Piculet\models` へ保存され（約 21 MB）、2 分間未使用時にメモリから自動解放されます。

### ショートカット

- **画面キャプチャ**：「カーソルのある画面」または「固定範囲」を選択できます。固定範囲は手動で再選択できるほか、「次回実行時に再選択」（1 回実行後に自動でオフ）も利用できます。
- **範囲キャプチャ**：画面を静止した状態で任意の矩形をドラッグ選択し、離すと即座に送信します。
- **カスタムショートカット**：名前、キー割り当て、プロンプト、モデル、キャプチャ範囲（画面・手動選択・専用の固定範囲）、送信内容、表示方法を個別に設定できます。未指定の項目は既定設定を引き継ぎます。
- **連続翻訳**：専用の固定範囲をキャプチャするカスタムショートカットで利用できます。ショートカットを押すとその範囲の監視を開始し、もう一度押すと停止します（通知領域のメニューや字幕を閉じる操作でも停止できます）。1 文字ずつ表示される台詞は表示が終わってから送信し、同じ行が再び表示されたときは以前の訳文を再利用します。ほかのキャプチャを実行すると監視は自動的に停止します。

### 表示・字幕

- **応答ウィンドウ**：背景不透明度（20%–100%）、コピー、プロンプト変更での再生成、セッション内履歴に対応しています。
- **字幕**：最前面表示かつフォーカスを奪わないオーバーレイです。自動非表示の秒数（またはオフ）、位置、フォント、文字サイズ、太さ、文字色、文字の縁取り、パネル枠線、背景不透明度（0%–100%）、完了アイコンの表示を設定できます。不透明度 0% 時はホバーまたはドラッグ中に黄色の枠を一時表示し、ドラッグ移動・端のドラッグによるリサイズ・スクロールに対応しています。
- **原文に重ねる**：ローカルで文字を認識したあと、各ブロックの訳文を同じ位置に重ね、画面から取得した背景色と文字色で描画します。この表示方法では常に翻訳を行い（選択中のプロンプトは使いません）、「原文を表示」と「訳文を表示」を切り替えられます。下の画面が変化すると自動的に閉じます。連続翻訳では代わりに字幕で表示します。

### 翻訳メモリ

- **自動記憶**（既定でオン）：AI モデルで連続翻訳を行うと、開始時に前面にあったアプリ（実行ファイル名で識別）のメモリを保持します。内容は、訳し方を固定した用語、人物の訳名と口調、現在の状況の短い要約です。各行にはその行に関連する項目だけを添え、8 行翻訳するごとにモデルへメモリの更新を依頼します。
- **確認と編集**：メモリのあるアプリを一覧し、用語と人物の検索・追加・編集・削除、要約の編集、アプリ単位の消去ができます。追加または変更した項目はロックされ、自動更新がロック済みの項目を書き換えることはありません。ロックを解除すると自動更新に戻せます。
- **その他のキャプチャ**：単発のキャプチャと原文に重ねる表示でも、テキストに現れる用語と人物を添えます（要約は含みません）。翻訳サービスの利用時はメモリを使いません。

</details>

## ソースからビルド

Windows 10/11（x64）、Rust 1.92 以上（edition 2024）、Windows SDK（MSVC ツールチェーン）が必要です。

```powershell
cargo build --release
.\target\release\piculet.exe
```

上記でビルドした実行ファイルには [Visual C++ 再頒布可能パッケージ](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist)が必要です。リリース版は次のコマンドでビルドされ、このパッケージは不要です。

```powershell
cargo build --release --config .cargo/portable.toml --target x86_64-pc-windows-msvc
```

### 開発・テスト用コマンド

```powershell
# ワークスペース全体のユニットテストを実行
cargo test --workspace

# Clippy による静的解析
cargo clippy --workspace --all-targets

# モックデータで UI をプレビュー（demo|empty|waiting|thinking|streaming|done|failed|history）
cargo run --example ui_preview -- streaming

# モックデータでモデル選択画面をプレビュー
cargo run --example picker_preview -- --many

# プラットフォームのスモークテスト（キャプチャ・ホットキー・通知領域）
cargo run -p st-platform --example smoke
```

<details>
<summary>環境変数とプロジェクト構成</summary>

### 環境変数

| 環境変数 | 用途 |
| --- | --- |
| `PICULET_API_BASE` | OpenRouter API のベース URL を差し替え（ローカルモックサーバーでのテスト等） |
| `PICULET_UPDATE_API` | デバッグビルド専用：更新 API のベース URL を差し替えて E2E 更新テストを実行 |
| `PICULET_TRANSLATE_API` | デバッグビルド専用：翻訳サービスのエンドポイントを差し替える（ローカルのモックサーバーなど） |
| `PICULET_ALLOW_CAPTURE=1` | 自ウィンドウのキャプチャ除外を無効化（ドキュメント用スクリーンショット撮影向け） |
| `PICULET_REDUCED_MOTION=1` | UI アニメーションを強制無効化（既定は Windows の視覚効果設定に従う） |
| `PICULET_SLOW_MOTION` | デバッグビルド専用：アニメーション速度を指定倍率（1–100）で減速 |
| `RUST_LOG` | デバッグビルドのコンソールログレベル（既定：`warn`） |
| `APPDATA` | 設定フォルダの基準パス。テスト時は一時フォルダへ差し替え可能 |
| `LOCALAPPDATA` | PaddleOCR モデルの基準パス。テスト時は一時フォルダへ差し替え可能 |

### プロジェクト構成

| パス | 役割 |
| --- | --- |
| `src/main.rs` | エントリーポイント、単一インスタンス制御、システムイベント配送 |
| `src/state.rs` | アプリ状態とキャプチャ〜リクエスト〜ストリーミング処理 |
| `src/watch.rs` | 連続翻訳：監視、送信間隔、前の行の文脈、翻訳メモリの更新 |
| `src/overlay.rs` | 原文に重ねる表示：ブロック単位の翻訳リクエストと画面変化時の自動終了 |
| `src/update.rs` | アプリ内更新の状態管理と定期チェック |
| `src/windows.rs` | 設定・応答・字幕ウィンドウの生成と配置 |
| `src/ui/` | GPUI ビュー、テーマ定義、コンポーネント、アニメーション、プロバイダーアイコン |
| `crates/st-config` | 設定スキーマ、組み込みプロンプト、`settings.json` の読み書き |
| `crates/st-i18n` | 言語状態、OS 言語検出、`tr!` マクロ |
| `crates/st-ocr` | ローカル OCR（Windows OCR、エンジン制御、アイドル解放、レイアウト整形） |
| `crates/st-paddle` | PaddleOCR PP-OCRv5 mobile（ONNX Runtime 静的リンク）の推論とダウンロード |
| `crates/st-openrouter` | OpenRouter ストリーミングおよび Decisions API クライアント |
| `crates/st-platform` | Windows プラットフォーム層（キャプチャ、範囲選択、ホットキー、通知領域、自動起動） |
| `crates/st-update` | GitHub Releases 確認、SHA-256 検証、実行ファイル自己置換 |
| `crates/st-translate` | Google 翻訳・Microsoft 翻訳クライアント（エンドポイントのフォールバック付き） |
| `crates/st-watch` | 範囲の監視：変化の検出、文字表示の完了待ち、台詞イベント |
| `crates/st-overlay` | 原文に重ねる表示のためのテキストブロック配置と色の取得 |
| `crates/st-memory` | アプリ別の翻訳メモリ：保存、参照、モデルによる更新 |

</details>

## コントリビュート

不具合報告や Pull Request を歓迎します。ビルド手順・多言語対応ルール・テスト方針は [CONTRIBUTING.md](CONTRIBUTING.md)、脆弱性の非公開報告は [SECURITY.md](SECURITY.md) をご覧ください。

## ライセンスとサードパーティ表記

Piculet は [Apache License 2.0](LICENSE) の下で公開されています（著作権表記と概要は [NOTICE](NOTICE) を参照してください）。

- **Rust 依存クレートおよび静的リンクライブラリ**：各リリースに完全版 `THIRD-PARTY-LICENSES.html` を同梱しています（静的リンクされた [Microsoft ONNX Runtime](https://github.com/microsoft/onnxruntime) / MIT ライセンスを含む）。ローカルでは `cargo about generate about.hbs` で生成できます。
- **UI アイコン**：`assets/icons/` は [Lucide](https://lucide.dev)（ISC ライセンス）および一部 Feather 由来アイコン（MIT ライセンス）を使用しています。詳細は [assets/icons/LICENSE](assets/icons/LICENSE) を参照してください。
- **プロバイダーアイコン**：`assets/providers/` は [LobeHub Icons](https://github.com/lobehub/lobe-icons)（MIT ライセンス）由来のモノクロ SVG です。詳細は [assets/providers/LICENSE](assets/providers/LICENSE) を参照してください。各ロゴの商標はそれぞれの権利者に帰属します。
- **PaddleOCR モデル**：PP-OCRv5 mobile モデル（[PaddlePaddle](https://huggingface.co/PaddlePaddle)、Apache-2.0 ライセンス）はアプリ本体に同梱されず、ユーザーがダウンロードを選択した場合のみ Hugging Face から取得されます。
