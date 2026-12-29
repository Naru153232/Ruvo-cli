# ruvo-shell-windows

共通 Engine を Win32 の上で動かす、Windows 用のホスト。WebView も WinUI も使わない。
JS は QuickJS で動かし、Engine の描画命令を CPU で描いて GDI で表示する。

**Windows 上のビルド、起動、画面の確認は行っていない。** 確かめたのは、Linux 上の mingw でのビルドと Clippy、単体テスト、
Wine での起動と、操作部品とダイアログの操作である (2026-12-27)。ほかは、ソースに書いた動きの説明である。

## 起動

普段は Windows 上で `ruvo dev windows` を使う。手で動かす場合は、リポジトリのルートで次を実行する。

```powershell
cargo build --release --package ruvo-shell-windows
$env:RUVO_DEV_URL="ws://127.0.0.1:ポート"; $env:RUVO_TOKEN="トークン"; target\release\ruvo-shell-windows.exe
```

ビルドには MSVC（Visual Studio Build Tools の「C++ によるデスクトップ開発」）が要る。QuickJS の C コードも
これでコンパイルする。`ruvo build windows` は、開発サーバーにつながない `Ruvo.exe` と `resources` を
1 つのフォルダに出力する。配布版はコンソールのウィンドウを出さず、起動できない理由をメッセージボックスで示す。

### コンパイラの種類

| ターゲット | 扱い | QuickJS の定義 | 確かめた範囲 (2026-12-26、Linux 上) |
|---|---|---|---|
| `x86_64-pc-windows-msvc`、`aarch64-pc-windows-msvc` | 対応の対象。CLI と `ruvo doctor` はこれを使う | 同梱の生成済み | Rust の型検査と Clippy だけ。C のコードのコンパイルとリンクは未確認 |
| `x86_64-pc-windows-gnu` | ほかの OS での検査用 | 同梱の生成済み | Clippy と、開発用の構成のリンク |
| `x86_64-pc-windows-gnullvm`、`aarch64-pc-windows-gnullvm` | ほかの OS での検査用 | ビルド時に bindgen で作る。libclang が要る | C のコードのコンパイルと Clippy。リンクは未確認 |

`aarch64-pc-windows-gnu` と 32 ビット版には対応しない。GNU の開発用の構成だけは、Wine で起動を確かめた。
Linux から GNULLVM を調べるときは、mingw のヘッダーの場所を
`BINDGEN_EXTRA_CLANG_ARGS_x86_64_pc_windows_gnullvm` で渡す。

出力したフォルダは次のスクリプトで検査できる。まだ実行していない。`--window` を付けると、ウィンドウも開く。

```powershell
node --experimental-strip-types scripts/verify-windows.ts dist\windows --window
node --experimental-strip-types scripts/verify-windows-accessibility.ts dist\windows
```

### Wine での確認

Linux では、GNU の構成を Wine で動かして、操作部品とダイアログを検査できる。X11 の画面とウィンドウマネージャーが要る。

```sh
cargo build --package ruvo-shell-windows --target x86_64-pc-windows-gnu
node --experimental-strip-types scripts/verify-windows-controls.ts target/release/ruvo target/x86_64-pc-windows-gnu/debug/ruvo-shell-windows.exe
```

Wine の部品には、暗い配色、暦の矢印キー、外側を押して閉じる日付の一覧がない。これらは Windows で確かめる。

### マニフェスト

OS の新しい部品 (`comctl32` の版 6) は、実行ファイルのマニフェストで選ぶ。MSVC では `build.rs` がリンカーに埋め込ませる。
GNU の構成には入らないので、同じ場所に `ruvo-shell-windows.exe.manifest` を置く。なければ、すべて Ruvo が描く。

## 構成

Engine の組み立て、依頼の取りまとめ、キーの繰り返し、編集のショートカットは、Linux と共有する
[ruvo-desktop](../ruvo-desktop) にある。ここには Windows だけの処理を置く。

| 場所 | 役割 |
|---|---|
| `src/keys.rs`、`src/wheel.rs` | キーの場所と名前、ホイールの量。Win32 に依存しない |
| `src/win32/mod.rs`、`window.rs` | 倍率の宣言、COM の準備、ウィンドウとメッセージの処理 |
| `src/win32/requests.rs`、`paint.rs` | Engine の依頼の反映、画面の更新に合わせた描画、画素の表示 |
| `src/win32/pointer.rs`、`keyboard.rs`、`cursor.rs` | マウス、指、ペン、キー、文字、カーソル |
| `src/win32/control/` | OS の操作部品。`mod.rs` が画面との対応、`part.rs` が種類ごとの作り方と値、`procedure.rs` が入力の受け渡し |
| `src/win32/dialog.rs`、`dialog_form.rs`、`dialog_color.rs` | 警告、一覧、メニュー、文字の入力、日付、時刻、色のダイアログ |
| `src/win32/common_controls.rs`、`moment.rs` | 版 6 の部品の有無、文字の書体、日付と時刻の変換 |
| `src/win32/ime.rs` | 日本語入力（IMM32） |
| `src/win32/accessibility.rs` | 読み上げ（UI Automation）。木の作り方は ruvo-desktop の `accessibility` にあり、Linux と同じ形 |
| `src/win32/os.rs`、`clipboard.rs`、`picture.rs` | 保存先、言語、クリップボード、WIC による画像の展開 |
| `src/win32/video.rs`、`video_surface.rs`、`video_notify.rs` | Media Foundation による音声と動画の再生、映像の子ウィンドウ、通知の受け取り |
| `src/win32/settings.rs` | 配色、コントラスト、動き、文字の大きさの設定 |
| `src/win32/startup.rs`、`status.rs` | 開発サーバーとの接続、接続の状況とエラーの表示 |

## 実装したこと

- 画面ごとの倍率（Per-Monitor V2）。倍率の違う画面へ移ると、OS が勧める大きさに合わせる
- 画面の更新（`DwmFlush`）に合わせた描画。枠の移動やメニューの間はタイマーで描く
- 最小化で背面、非アクティブで操作不可を Engine に伝え、背面では描画用の領域を手放す
- マウスのボタン、外へ出たこと、押している間の追跡、ホイールと Shift での横スクロール
- 指とペン（`WM_POINTER`）。複数の指を区別し、ペンのボタンは右ボタンとして渡す
- キーの場所（`code`）と、配列に合わせた文字（`key`）。AltGr は修飾キーに数えない
- 入力欄への文字の入力、編集のショートカット、Alt だけを押したときのメニューの抑止
- クリップボードの文字、`%LOCALAPPDATA%` への保存、ユーザーの言語（漢字の字形の選択）
- 暗い配色、コントラスト テーマ、アニメーションを切る設定、テキストのサイズ
- 開発版のエラーの表示。最初の画面が出た後は、直前の画面の上に重ねる
- 日本語入力（IMM32）。変換中の文字は欄の中に Engine が描き、候補はキャレットの下に出す。クリックやフォーカスの移動で変換を終える。パスワードの欄では使わない
- 読み上げ（UI Automation）。AccessKit を通して、役割、名前、値、状態、押下、値の増減、文字の入力を支援技術に渡す。支援技術がつながっていない間は木を作らない
- 音声と動画の再生。映像は描画面の上に子ウィンドウとして重ねる。再生と画面は未確認
- 操作部品。Win32 の部品を、切り抜き用の子ウィンドウに入れて重ねる。背景は描いた画素から塗り、値はアプリが持つ
- 候補つきの入力欄と日付の欄の編集の始まりと終わりを Engine に伝える。Ruvo の入力欄と、同時に入力先にはならない
- ダイアログ。依頼を順に 1 つずつ開き、アプリが取り消すと答えずに閉じる。開いている間も画面を描く

## 未実装

- アイコン、ファイルの選択、通知、位置、カメラなど、端末の機能
- 32 ビット版の Windows
