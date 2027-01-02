/**
 * Rust で書いたホストの入口を宣言する。
 *
 * 主な機能
 * - 共有ライブラリの読み込み
 * - src/bridge.rs の関数の宣言
 *
 * prepareApp のほかは UI スレッドから呼ぶ。ホストは create が返す番号で表し、destroy の後の番号は無視される。
 */
package dev.ruvo.shell;

/** Rust 側の関数。Android の型を使わないので、JVM だけでも試験できる。 */
final class Native {
	/** takeOutput が書く配列の長さ。src/output.rs の ENCODED_SIZE と同じ値にする。 */
	static final int OUTPUT_SIZE = 9;

	/** takeOutput の配列の並び。 */
	static final int OUT_FLAGS = 0;
	static final int OUT_WAKE_DELAY = 1;
	static final int OUT_INPUT_KIND = 2;
	static final int OUT_SELECTION = 3;
	static final int OUT_INPUT_HINTS = 7;
	static final int OUT_FIELD = 8;

	/** OUT_FLAGS の印。src/output.rs と同じ値にする。 */
	static final int FRAME = 1;
	static final int WAKE = 1 << 1;
	static final int INPUT = 1 << 2;
	static final int SHOW_KEYBOARD = 1 << 3;
	static final int RESTART_INPUT = 1 << 4;
	static final int SELECTION = 1 << 5;
	static final int STATUS = 1 << 6;
	static final int RECREATE_SURFACE = 1 << 7;
	static final int TEXT_SELECTION = 1 << 8;

	/** lifecycle に渡す状態。 */
	static final int ACTIVE = 0;
	static final int INACTIVE = 1;
	static final int BACKGROUND = 2;

	/** edit に渡す命令。 */
	static final int SELECT_ALL = 0;
	static final int COPY = 1;
	static final int CUT = 2;
	static final int PASTE = 3;
	static final int UNDO = 4;
	static final int REDO = 5;

	static {
		System.loadLibrary("ruvo_shell_android");
	}

	/** 作らせない。 */
	private Native() {}

	/**
	 * ホストを作り、番号を返す。
	 *
	 * @param config 接続設定のファイルの中身。なければ null
	 * @param metrics 幅、高さ、倍率、左上右下のバーの幅、キーボードの高さ、文字サイズの倍率、
	 *     高コントラスト文字なら 1、折り目の左、上、幅、高さ、状態（なしは 0、平らは 1、半開きは 2）、
	 *     折り目が画面を2つに分けるなら 1。長さは物理ピクセル
	 * @param language ja-JP のような OS の言語
	 * @throws RuntimeException Engine を起動できないとき。文は画面に表示できる
	 */
	static native long create(
			HostCallbacks callbacks,
			String config,
			float[] metrics,
			boolean dark,
			boolean reducedMotion,
			String language);

	/**
	 * 同梱したアプリの JS の評価とフォントの検索を、別のスレッドで始める。開発用 JNI には含めない。
	 *
	 * この関数だけは、UI スレッド以外から呼んでよい。失敗しても伝えず、次の createApp が読み直す。
	 */
	static native void prepareApp(byte[] script, byte[] resources, int memoryClass);

	/** APK に同梱したアプリを起動する。開発用 JNI にはこの入口を含めない。 */
	static native long createApp(
			HostCallbacks callbacks,
			byte[] script,
			byte[] resources,
			float[] metrics,
			boolean dark,
			boolean reducedMotion,
			String language);

	/** 支援技術に公開できる要素一覧を受け取る。 */
	static native String semantics(long id);

	/** 画面上の対象を押す。非表示、無効、破棄済みなら false。 */
	static native boolean activate(long id, long node);

	/** 文字を設定する前に入力欄の編集を始める。閉じたキーボードは出し直さない。 */
	static native boolean startEditing(long id, long node);

	/**
	 * 入力欄の外で選んだ文字の両端を読む。選んでいなければ false。
	 *
	 * @param area 先頭と末尾のキャレットの、左、上、幅、高さを書き込む、長さ8の配列。単位は物理ピクセル
	 */
	static native boolean textSelection(long id, float[] area);

	/** 編集中の欄のキャレットの左、上、幅、高さを、物理ピクセルで書く。編集中でなければ 0 にする。 */
	static native void caret(long id, float[] area);

	/** 選択範囲の先頭か末尾のつまみを動かし始める。 */
	static native void holdSelection(long id, boolean start);

	/** 動かしているつまみを、物理ピクセルの位置に最も近い文字まで動かす。 */
	static native void extendSelection(long id, float x, float y);

	/** 入力欄の外の選択をやめる。 */
	static native void clearSelection(long id);

	/** スライダーを1段階だけ上げるか下げる。アプリが受け取らなければ false。 */
	static native boolean adjust(long id, long node, boolean increase);

	/** 要素を開くか閉じる。変えられなければ false。 */
	static native boolean expand(long id, long node, boolean open);

	/** アプリが用意した支援技術の操作を伝える。アプリが受け取らなければ false。 */
	static native boolean accessibilityAction(long id, long node, String name);

	/** 検査対象の一回分の観測値を当該ホストへ返す。失敗時に位置は渡さない。 */
	static native void locationResult(long id, long token, int code, double latitude,
			double longitude, double accuracy, long timestamp);

	/** 撮影結果の小さな画素列を一度だけ渡す。失敗時には画素を付けない。 */
	static native void captureResult(long id, long token, int code, int width, int height, byte[] pixels);

	/** 通信、機密情報、生体認証、共有の結果を一度だけ渡す。head は応答のヘッダーの JSON。 */
	static native void serviceResult(long id, long token, int code, int kind, int status,
			String head, byte[] body);

	/** アプリのネイティブコードが続けて送る値を渡す。data は JSON。 */
	static native void nativeEvent(long id, String module, String name, String data);

	/** 再生の変化を渡す。番号の意味は ruvo-platform の media.rs と同じ。 */
	static native void mediaEvent(long id, long media, int kind, double value, int width,
			int height);

	/** 許可照会、許可画面、通知投稿の結果を、依頼元に一度だけ返す。 */
	static native void notificationResult(long id, long token, int code);
	/** アプリの通知予約の識別子、時刻、音の指定を渡す。 */
	static native void scheduledNotifications(long id, long token, String items);

	/** アプリを開いたリンクを伝える。 */
	static native void openLink(long id, String url);

	/** 押された通知を伝える。識別子やリンクがなければ空の文字列。 */
	static native void openNotification(long id, String notification, String link);

	/** ホストを終わらせる。 */
	static native void destroy(long id);

	/** 開発サーバーから届いたものを処理する。 */
	static native void receive(long id);

	/** 画面の状態を伝える。引数は create と同じ。 */
	static native void resize(long id, float[] metrics, boolean dark, boolean reducedMotion);

	/** アプリの状態を伝える。 */
	static native void lifecycle(long id, int state);

	/** ウィンドウのフォーカスを伝える。 */
	static native void windowFocus(long id, boolean focused);

	/** 頼まれていた時刻になったことを伝える。 */
	static native void wake(long id);

	/** 描画面を渡す。必ず android.view.Surface か null を渡す。 */
	static native void surface(long id, Object surface);

	/** 重ねた部品の操作。スライダーだけが、始めと終わりも伝える。 */
	static final int CONTROL_START = 0;
	static final int CONTROL_CHANGE = 1;
	static final int CONTROL_END = 2;

	/** 重ねた部品を利用者が動かしたことを伝える。 */
	static native void controlEvent(long id, long node, int phase, float value);

	/** 重ねた部品の、文字の値が変わったことを伝える。 */
	static native void controlText(long id, long node, String text);

	/** 重ねた部品が、文字の入力を受け始めたか、受け終えたことを伝える。 */
	static native void controlFocus(long id, long node, boolean focused);

	/** 警告かメニューへの答えを伝える。選ばずに閉じたら button は -1。 */
	static native void dialogAnswer(long id, long dialog, int button, String text);

	/** OS が求める画面を描き直す。 */
	static native void draw(long id);

	/** 予約された画面を進め、部品と読み上げ情報を更新するか返す。 */
	static native boolean drawFrame(long id);

	/** onTrimMemory の値を伝える。 */
	static native void trimMemory(long id, int level);

	/**
	 * 指、ペン、マウスの操作を伝える。
	 *
	 * @param header 動作、指の位置、押しているボタン、変わったボタン、取り消しか、修飾キー
	 * @param pointers 指ごとの番号と種類
	 * @param values 倍率、ビューの幅と高さ、指ごとの x、y、筆圧、傾き、向き
	 */
	static native void motion(long id, int[] header, int[] pointers, float[] values);

	/**
	 * OS の部品に触れた指が動いたとき、後ろの操作に使うかを返す。true なら、次の motion の触れ始めは
	 * 部品を押さない。
	 *
	 * @param values 倍率、触れ始めの x と y、今の x と y
	 */
	static native boolean takeControl(long id, float[] values);

	/** ホイールの回転を伝える。values は x、y、横と縦の回転、横と縦の1回転の長さ、倍率。 */
	static native boolean scroll(long id, float[] values);

	/** 物理キーを伝え、使ったかを返す。 */
	static native boolean key(
			long id, int keyCode, int unicode, int meta, boolean down, int repeat);

	/** 戻る操作を伝え、アプリが使ったかを返す。 */
	static native boolean goBack(long id);

	/** 画面のキーボードの改行キーか実行キーを伝える。 */
	static native void enter(long id);

	/** 編集の命令を行い、編集中の欄があったかを返す。 */
	static native boolean edit(long id, int command);

	/** 文字を確定する。引数は InputConnection.commitText と同じ。 */
	static native void commitText(long id, String text, int cursor);

	/** 変換中の文字を設定する。引数は InputConnection.setComposingText と同じ。 */
	static native void composeText(long id, String text, int cursor);

	/** 確定済みの範囲を変換中に戻す。 */
	static native void setComposingRegion(long id, int start, int end);

	/** 変換を確定する。 */
	static native void finishComposing(long id);

	/** 選択範囲を変える。 */
	static native void setSelection(long id, int start, int end);

	/** 選択範囲の前後を消す。 */
	static native void deleteSurrounding(long id, int before, int after, boolean codePoints);

	/** 編集中の欄の文字を返し、選択範囲と変換中の範囲を4つの要素に書く。編集中でなければ null。 */
	static native String text(long id, int[] ranges);

	/** Java 側に頼むことを取り出す。 */
	static native void takeOutput(long id, int[] output);

	/** 画面の代わりに表示する説明を返す。なければ null。 */
	static native String status(long id);
}
