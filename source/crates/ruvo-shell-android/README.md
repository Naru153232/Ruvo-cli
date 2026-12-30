# ruvo-shell-android

Ruvo のアプリを Android の1つの Activity で動かす、開発版と同梱版のホスト。WebView は使わない。
以下の表と手順は開発版のもの。同梱版は `ruvo build android` で作り、アプリ ID は設定の `appId` で決める。省略すると `dev.ruvo.app.local` を共用する。[違い](../../docs/decisions/packaging.md) を参照。

| 項目 | 値 |
|---|---|
| アプリ ID / Activity | `dev.ruvo.shell` / `dev.ruvo.shell/.MainActivity` |
| 共有ライブラリ | `libruvo_shell_android.so`(16 KB ページに整列) |
| 対応 | Android 8.0(API 26)以降、`arm64-v8a` と `x86_64` |
| `hello` の platform | `android` |
| logcat のタグ | `Ruvo` |

## 構成

- `location/` は概算の位置を明示し SDK も使用する同梱版だけに加える。API 30 以降で押下からの一件だけを受け付ける。[設計と制限](../../docs/decisions/location.md) を参照。
- `camera/` は撮影機能を使うアプリと開発用ホストに加える。端末の撮影画面が返した小さな画像だけを受け取り、読み取り権限やカメラ権限を追加しない。[設計と制限](../../docs/decisions/camera.md) を参照。
- `notifications/` は通知を使うアプリと開発用ホストに加える。許可照会、OS の確認画面、即時投稿を担当する。
- `pages/` は `WebView` か `PdfView` を使うアプリと開発用ホストに加える。Web のページと PDF を描画面の上に重ねる。[設計と制限](../../docs/decisions/native-pages.md) を参照。
- `java/`: Android の API に触れる薄い層。Activity、描画面、IME の接続、TalkBack への要素の公開、値の読み取りを行う。
- `development/` と `packaged/`: アプリのコードの入手方法。前者は開発サーバーに接続し、後者は APK の中のファイルを読む。
- `src/bridge.rs`: `Native.java` に対応する JNI の入口。
- `src/host.rs`: Engine、QuickJS、文字、CPU 描画、開発サーバーとの接続を組み合わせる。JNI に依存しない。
- `src/startup.rs`: 同梱版の起動で、画面を待たずに始められる処理を別のスレッドで進める。
- `src/picture.rs`: 写真に記録された撮影方向の反映。
- `src/window.rs`: ANativeWindow への転送と logcat。Android だけでコンパイルする。
- ほかの `src/`: タッチ、キー、IME、画面の大きさの変換。

Engine と JNI は UI スレッドだけで動く。通信用のスレッドは、届いたことを UI スレッドに知らせるだけである。
例外は同梱版の起動である。`MainActivity` の最初に呼ぶ `AppSource.prepare` が、共有ライブラリの読み込み、JS の評価、
フォントの検索を別のスレッドで始め、UI スレッドは大きさが決まってからできあがったものを受け取る。最初の画面を描き終える
まで OS に表示の完了を伝えない点は変えていないので、`am start -W` の `TotalTime` は最初の描画までを含む。
Rust から Java への依頼は `takeOutput` でまとめて受け取る。Engine の処理中に IME が文字を読み返して、
処理が重なるのを防ぐためである。

## APK の作成と起動

JDK 17 以降、Android SDK(API 35 以降の platform、build-tools 35 以降)、NDK、libclang(QuickJS の
bindgen が使う)が要る。普段は CLI が `ruvo-android-package` の Rust API を呼ぶ。手で作る場合:

```sh
rustup target add aarch64-linux-android
cargo run -p ruvo-android-package -- arm64-v8a /tmp/Ruvo.apk
adb install -r /tmp/Ruvo.apk
adb shell am start -W -n dev.ruvo.shell/.MainActivity
```

### 開発サーバーの接続設定

起動する前に、アプリ専用領域の `files/ruvo-dev.json` へ標準入力で書く。引数、Intent、環境変数、ログには
接続先もトークンも出さない。

```sh
adb reverse tcp:PORT tcp:PORT
adb shell "run-as dev.ruvo.shell sh -c 'umask 077; mkdir -p files; cat > files/ruvo-dev.json'" < 設定ファイル
```

中身は `{"url":"ws://127.0.0.1:PORT","token":"..."}`。接続先は端末自身(ループバック)に限る。
アプリは起動時に1回だけ読む。設定を変えたら `am force-stop dev.ruvo.shell` の後に起動し直す。

## 試験

`cargo test -p ruvo-shell-android` は、本物の Engine と QuickJS を Android なしで動かす。JDK があれば
`tests/jni.rs` がデスクトップの JVM から共有ライブラリを読み込み、接続、描画の依頼、文字の入力まで確かめる。
描画面、logcat、実際の IME と回転は、端末での確認が要る。

## まだできないこと

- `import` していない画像(URL やパス)の表示。
- 入力欄の選択範囲のハンドルと、コピーなどのメニューの表示。表示した文字の選択では出る。
- 右から左へ書く文字での、選択のハンドルの向き。
- IME への文字の位置の通知(CursorAnchorInfo)と、戻る操作の途中の予告表示。
- 開発版での位置の取得。共用のアプリ ID に権限が付くため、対応させない。
  [理由と試し方](../../docs/decisions/location.md) を参照。
- 高コントラスト文字の設定は Android 16 以降だけで読む。それより前は公開 API がない。
- 配布用の鍵による署名と AAB。今の APK はローカルの開発用の鍵で署名する。
