# ruvo-shell-macos

共通 Engine を AppKit の上で動かす、macOS 用の開発ホスト。Xcode プロジェクトも WebView も使わない。
JS は JavaScriptCore で動かし、Engine の描画命令を CPU で描いて `CALayer` に表示する。

開発サーバーから受け取ったコードを動かすもので、配布用のアプリには使わない。

## ビルドと起動

普段は `ruvo dev macos` を使う。手で動かす場合は、リポジトリのルートで次を実行する。

```bash
cargo build --release --package ruvo-shell-macos
RUVO_DEV_URL=ws://127.0.0.1:ポート RUVO_TOKEN=トークン target/release/ruvo-shell-macos
```

実行ファイルをそのまま起動する。.app にまとめる必要はない。接続先として受け付けるのは、
この Mac 自身を指す `ws://` のアドレスだけである。

## 構成

| 場所 | 役割 |
|---|---|
| `src/keys.rs`、`src/keyboard.rs` | 物理キーの名前と、押されているキーの管理 |
| `src/commands.rs` | AppKit の編集コマンドと Engine の命令の対応 |
| `src/mouse.rs` | マウスのボタンとスクロール量の解釈 |
| `src/picture.rs` | 画像を展開する大きさと向きの決定 |
| `src/announce.rs` | 自動で読み上げる内容の決定 |
| `src/focus.rs`、`src/geometry.rs` | 支援技術に知らせるフォーカスの移動の判定と、座標の変換 |
| `src/macos/` | AppKit との接続。macOS 向けのときだけビルドする |

`src/macos/` 以外は、どの OS でも `cargo test -p ruvo-shell-macos` で確認できる。
`src/macos/` は、Mac がなくても次のコマンドで型を検査できる。

```bash
cargo clippy -p ruvo-shell-macos --target aarch64-apple-darwin -- -D warnings
cargo rustc -p ruvo-shell-macos --bin ruvo-shell-macos --target aarch64-apple-darwin -- --emit=obj
```

2つ目は機械語の生成まで進める。ジェネリクスの実体化の失敗は、型の検査だけでは見つからないためである。
Mac 以外では、最後のリンクだけが失敗する。

## 動き

- 描画は Engine が求めたときだけ行う。`CADisplayLink`（macOS 14 より前ではタイマー）は、
  それ以外の間は止めておく。ウィンドウの大きさを変えている間は、変わるたびにすぐ描く。
- Engine の処理中は AppKit を動かさない。依頼をためておき、処理が終わってから反映する。
  IME が処理の途中で文字を読み返しても、Engine を二重に借用しないためである。
- キーは、アプリの `onKeyDown`、AppKit の編集コマンドの順に渡す。変換中のキーは IME だけに渡すので、
  確定の Enter はアプリに届かない。
- アプリが変換中の文字を同じ値で書き戻しても、変換は続く。違う値にしたときだけ変換を終える。
- 最小化や非表示、ほかのウィンドウに完全に隠れた状態を背面とみなし、描画とタイマーを止める。
  開発サーバーとの接続は保つので、見えない間の変更も反映される。
- キーボードでフォーカスを移すと、VoiceOver などの支援技術にも移った先を知らせる。
- チェック、選択、開閉、量、見出しの深さと補足も支援技術に伝える。スライダーは支援技術から増減できる。
  `aria-live` を指定した要素は、内容が変わると読み上げる。急ぎのものは、現れたときにも読み上げる。
- 「コントラストを上げる」の設定は、CSS の `prefers-contrast` に反映する。
- 「編集」メニューの「取り消す」「やり直す」は、入力欄で元に戻せるときだけ使える。変換中は使えない。
- ウィンドウとメニューには、`ruvo.config.ts` の `name` を表示する。開発版では「Ruvo」になる。
- 撮影は、`Camera` を使う同梱版だけがウィンドウのシートで行う。カメラはシートを開いている間だけ動かし、写真はファイルに保存しない。
- 位置は、同梱版で使うことを明示したアプリだけが、押下ごとに一度だけ求める。背面に移ると中止する。
- ウィンドウの題名、大きさ、全画面と、「編集」の前後に加えるメニューは、アプリが決められる。
- ウィンドウを閉じると終了する。
- panic は AppKit に伝えず、内容を表示して終了する。

## 制限

- 画像は、アプリに `import` したものだけを表示できる。形式は AppKit が読めるもの（PNG、JPEG、HEIC、GIF の1枚目など）。
  写真に記録された向きは反映する。1辺が 4096 ピクセルを超える画像は縮めて使う。
- 複数行の入力欄で Page Up と Page Down を押しても、1画面分は動かない。Option と一緒に押すと、文字の先頭と末尾に動く。
- 複数のウィンドウは未対応。
- 毎回画面全体を CPU で描く。いずれ Metal の描画に置き換える。
