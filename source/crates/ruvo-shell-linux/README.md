# ruvo-shell-linux

共通 Engine を Wayland と X11 の上で動かす、Linux 用のホスト。WebView も GTK も使わない。
JS は QuickJS で動かし、Engine の描画命令を CPU で描いて共有メモリで表示する。

仮想の画面で起動と基本の操作を確認した ([対応状況](../../docs/platform-support.md))。以下は、ソースに書いた動きの説明で、すべてを確かめたわけではない。

## 起動

普段は `ruvo dev linux` を使う。手で動かす場合は、リポジトリのルートで次を実行する。

```bash
cargo build --release --package ruvo-shell-linux
RUVO_DEV_URL=ws://127.0.0.1:ポート RUVO_TOKEN=トークン target/release/ruvo-shell-linux
```

ビルドには C コンパイラーが要る。Wayland、X11、キー配列のライブラリは実行時に読み込む。
`ruvo build linux` は、開発サーバーにつながない実行ファイルと `resources` を1つのフォルダに出力する。

出力したフォルダは次のスクリプトで検査できる。`--window` を付けると、ウィンドウも開く。開発版の画面操作は [verify-linux-ui.ts](../../scripts/verify-linux-ui.ts) で調べる。

```bash
node --experimental-strip-types scripts/verify-linux.ts dist/linux --window
```

## 構成

Engine の組み立て、依頼の取りまとめ、キーの繰り返し、編集のショートカットは、Windows と共有する
[ruvo-desktop](../ruvo-desktop) にある。ここには Linux だけの処理を置く。

| 場所 | 役割 |
|---|---|
| `src/linux/mod.rs`、`app.rs` | イベントループの開始と、出来事の振り分け |
| `src/linux/screen.rs` | ウィンドウと Engine の状態、開発サーバーとの接続 |
| `src/linux/requests.rs`、`clock.rs`、`canvas.rs` | Engine の依頼の反映、描く時期、画素の表示 |
| `src/linux/input.rs`、`keyboard.rs`、`keys.rs`、`ime.rs` | マウス、タッチ、キー、日本語入力 |
| `src/linux/os.rs`、`picture.rs` | クリップボード、保存先、言語、画像の展開 |
| `src/linux/video.rs`、`video_pipeline.rs`、`video_gst.rs`、`video_picture.rs` | GStreamer による音声と動画の再生、関数の読み込み、描いた画素への重ね合わせ |
| `src/linux/settings.rs` | 配色、コントラスト、動き、文字の大きさの設定 |
| `src/linux/status.rs` | 接続の状況とエラーの表示 |
| `src/linux/accessibility.rs` | Orca などの支援技術との接続 |

## 動き

- 描画は Engine が求めたときだけ行う。Wayland では画面の更新の知らせに、X11 では画面の更新の間隔に合わせる。
- 変換中のキーは IME だけに渡す。確定の Enter はアプリに届かない。パスワードの欄では変換を使わない。
- 更新に失敗したときは、最後の正常な画面を残し、その上に理由を表示する。
- 表示の設定は XDG Desktop Portal から読み、変わるとすぐ反映する。ポータルがなければ標準の設定で動く。
- アプリのデータは `$XDG_DATA_HOME`、なければ `~/.local/share` に置く。
- 支援技術がつながっていない間は、読み上げの情報を作らない。

## 制限

- ウィンドウは1つだけ。画像は import したものだけを表示する。
- 支援技術には入力欄の値を伝えるが、キャレットの位置と選択範囲は伝えない。
- ほかのウィンドウに隠れたことは X11 だけで分かる。
- Wayland のデスクトップがアプリからのクリップボードの操作に対応していない場合は、X11 の互換機能を使う。
- ウィンドウの枠をアプリ側で描くデスクトップでは、題名の日本語が表示されない可能性がある。
- 中クリックでの貼り付け、通知、位置、カメラ、アイコンの設定には対応していない。
