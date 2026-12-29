# ruvo-js-jsc

共通 Engine の JS を JavaScriptCore で動かす。macOS と iOS のホストが共用する。
OS に付属する JavaScriptCore の公開 C API だけを使い、追加の依存はない。

Mac では `cargo test -p ruvo-js-jsc` で確認できる。
Linux では WebKitGTK 版を使って、同じテストを動かせる。

```bash
sudo apt install libjavascriptcoregtk-4.1-dev
cargo test -p ruvo-js-jsc --features gtk
```

Apple 以外で `gtk` を付けない場合、このクレートは空になる。ワークスペース全体のビルドを通すためである。
