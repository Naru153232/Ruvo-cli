// アプリの名前、アイコン、起動画面の色。Ruvo の compiler が ruvo.config.ts の値に差し替える。
// ここに書くのは、compiler を通さないとき (単体テスト) の既定値。

/** 設定の `name`。 */
export const appName: string = "Ruvo";

/** 設定の `icon` を `Image` に渡せる形にしたもの。指定がなければ undefined。 */
export const appIcon: string | undefined = undefined;

/** 設定の `splash.backgroundColor`。指定がなければ undefined。 */
export const splashColor: string | undefined = undefined;
