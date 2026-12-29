# ruvo-shell-ios

共通 Engine を UIKit の上で動かす、iOS / iPadOS 用の開発ホスト。Xcode プロジェクトも WebView も使わない。
JS は JavaScriptCore で動かし、Engine の描画命令を CPU で描いて `CALayer` に表示する。

開発サーバーから受け取ったコードを動かすもので、配布用のアプリには使わない。

## ビルドと起動

普段は `ruvo dev ios` を使う。手で動かす場合は、macOS と Xcode を用意し、リポジトリのルートで次を実行する。

```bash
TARGET=aarch64-apple-ios-sim   # Intel の Mac では x86_64-apple-ios
rustup target add $TARGET
IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build --package ruvo-shell-ios --target $TARGET

APP=target/$TARGET/debug/Ruvo.app
mkdir -p $APP
cp target/$TARGET/debug/ruvo-shell-ios crates/ruvo-shell-ios/Info.plist $APP/
codesign --force --sign - $APP

xcrun simctl install booted $APP
SIMCTL_CHILD_RUVO_DEV_URL=ws://127.0.0.1:ポート SIMCTL_CHILD_RUVO_TOKEN=トークン \
	xcrun simctl launch --console-pty --terminate-running-process booted dev.ruvo.shell
```

接続先として受け付けるのは、端末自身を指す `ws://` のアドレスだけである。

## 構成

| 場所 | 役割 |
|---|---|
| `src/viewport.rs` | キーボードに隠れる高さの計算 |
| `src/pointers.rs` | 指と pointerId の対応 |
| `src/keys.rs` | 物理キーの名前 |
| `src/back.rs` | 端からのスワイプで戻る距離と速度の判定 |
| `src/capture.rs` | 撮影した写真を縮小する寸法の計算 |
| `src/speech.rs` | VoiceOver が読む値と補足 |
| `src/ios/` | UIKit との接続。iOS 向けのときだけビルドする |

`src/ios/` 以外は、どの OS でも `cargo test -p ruvo-shell-ios` で確認できる。
`src/ios/` は、Mac がなくても次のコマンドで型を検査できる。

```bash
cargo clippy -p ruvo-shell-ios --target aarch64-apple-ios-sim -- -D warnings
```

型の検査だけでは、ジェネリックな関数を実体化したときのエラーは見つからない。変更後は Mac でビルドも確認する。

## 動き

- 描画は Engine が求めたときだけ行う。`CADisplayLink` は、それ以外の間は止めておく。
- Engine の処理中は UIKit を動かさない。依頼をためておき、処理が終わってから反映する。
  UIKit がキーボードを出す途中で文字を読み返しても、Engine を二重に借用しないためである。
- 取り消しとやり直しは、OS の窓口 (`NSUndoManager`) を通して Engine の履歴を使う。OS 側には記録しない。
- トラックパッド、ホイール、ポインターの重なりは、指とは別に受け取る。
- 通知センターなどが重なっている間 (Inactive) は描画を続ける。背面では描画と通信を止める。
- iOS は背面のソケットを予告なく切るため、背面へ回るときに自分で閉じ、前面に戻ると再接続する。
- panic は UIKit に伝えず、内容を表示して終了する。

## 制限

- 画像は import したものだけを表示する。展開は別のスレッドで1枚ずつ行い、終わったものから画面に現れる。
- 支援技術に要素、オンとオフなどの状態、変化の通知を公開し、押下、増減、閉じる操作を受け取る。VoiceOver での読み上げは未検証。
- 撮影はシミュレーターでは写真選択で代用する。実機のカメラと許可の画面は未検証。
- 位置の取得は、設定で位置を選んだ同梱版だけで使える。許可の画面と測位は未検証。
- 選択範囲のつまみと編集メニューは未対応。
- トラックパッドとホイールのスクロールに慣性はない。指を離すと止まる。
- 実機は未対応。署名と、端末の外にある開発サーバーへの安全な接続が必要になる。
- 毎回画面全体を CPU で描く。3倍の画面では、描画用と表示用に約12〜14MBずつ使う。いずれ Metal の描画に置き換える。
