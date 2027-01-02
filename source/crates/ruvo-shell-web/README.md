# ruvo-shell-web

共通 Engine を WebAssembly で動かす Web ホスト。画面は 1 枚の canvas に Canvas 2D で描き、
アプリの JS はブラウザ自身の JS で実行する。React などの UI フレームワークや DOM の部品は使わない。

## ビルドと配信

```sh
rustup target add wasm32-unknown-unknown
cargo build --release --package ruvo-shell-web --target wasm32-unknown-unknown
```

`web/` の中身すべてと、できた `ruvo_shell_web.wasm` を `ruvo-shell-web.wasm` という名前で
同じ場所に置いて HTTP で配信する。wasm-bindgen などの追加ツールや JS のビルドは要らない。
wasm の Content-Type は `application/wasm` にする。

`ruvo build web` の配布版では、Engine のコンパイル、画面の部品、アプリと素材の取得を
並行して進める。配布先がサブディレクトリのときは `web.base` を設定する。
Wasm を別途 `<link rel="preload" as="fetch">` で取得すると、ブラウザによっては
二重に転送される。[Web の起動と配布](../../docs/decisions/web-startup.md)を参照。

開発時は `ruvo dev web` を使う。接続先は起動中の CLI が同一オリジンの
`/__ruvo/dev.json` で提供する。ページは再読み込みのたびに設定を取得し、
接続用トークンを URL、ログ、ブラウザのストレージに残さない。

## 構成

| 場所 | 役割 |
|---|---|
| `src/text/` | `measureText` の結果を使った行の分割、キャレット、選択範囲 |
| `src/edit.rs` | ブラウザの入力欄の変化を Engine の編集操作に直す |
| `src/wasm/` | Engine の trait の実装と、JS との境界（wasm32 だけでビルド） |
| `web/` | イベントの監視、Canvas への描画、IME、開発サーバーへの接続 |

依存関係の理由とコストは [DEPENDENCIES.md](../../DEPENDENCIES.md) に記録している。

## テスト

```sh
cargo test --package ruvo-shell-web
node --test crates/ruvo-shell-web/tests/web/*.mjs
```

## 制限

- 開発版は評価に eval を使うため、CSP で eval を禁じたページでは動かない。同梱版は使わないが、
  WebAssembly のために `script-src` に `'wasm-unsafe-eval'` が要る。
- 右から左へ書く文字では、段落の向きを最初の文字から決める。つながる文字の途中の位置は、
  前の部分だけを測って求めるため、字形によってはわずかにずれる。
- フォントは TTF、OTF、TTC に対応する。TTC は書体ごとに分けて渡すため、
  共有する字形の分だけメモリを多く使う。分けた後の合計が 256 MiB を超えるものは読めない。
- 複数行の入力欄では、変換候補がキャレットと別の行に出ることがある。
- 文字の大きさは、ブラウザの設定と iOS の設定に合わせる。Android の端末側の設定には
  対応していない。
- 画面の文字は、マウス、キーボード、指の長押しで選んでコピーできる。指で押すメニューからの
  コピーには、HTTPS か localhost のページが要る。
- クリップボードの読み取りは入力欄への貼り付けだけに対応する。
