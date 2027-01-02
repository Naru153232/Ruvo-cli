/**
 * Rust 側から呼ばれる処理を定義する。
 *
 * 主な機能
 * - 開発サーバーから届いたことの通知
 * - クリップボードの読み書き
 * - 画像の読み込み
 * - 画面の設定
 */
package dev.ruvo.shell;

/** Rust 側が使う Android の機能。名前と型は src/bridge.rs の呼び出しと合わせる。 */
interface HostCallbacks {
	/** 開発サーバーから何か届いた。通信用のスレッドから呼ばれる。 */
	void onServerEvent();

	/** アプリのヒープの目安を MiB で返す。Android 以外では既定の上限を使う。 */
	default int memoryClass() {
		return 0;
	}

	/** 同梱した application.js を読み直す。開発用のホストと、読めないときは null。 */
	default byte[] applicationScript() {
		return null;
	}

	/** このアプリの内部ストレージを返す。外部ストレージの権限は不要。 */
	String storageDirectory();

	/** クリップボードの文字列を返す。なければ null。 */
	String readClipboard();

	/** 対応する操作をビットで返す。1 はコピー、2 は触覚。 */
	int deviceSupport();

	/** 検査済みの URL を開くアプリを起動する。 */
	boolean openUrl(String url);

	/** クリップボードへ文字列を書く。OS に拒否されたら false。 */
	boolean writeClipboard(String text);

	/**
	 * 画面の設定を置き換える。
	 *
	 * @param statusBarContent バーの文字の色。0 は OS の配色、1 は明るい文字、2 は暗い文字
	 * @param orientation 0 は端末に従う、1 は縦、2 は横
	 */
	void setScreen(boolean statusBarHidden, int statusBarContent, int orientation,
			boolean keepAwake);

	/** 概算の位置を取得できる構成と OS かを調べる。 */
	boolean supportsLocation();

	/** 位置を取得せず許可状態を返す。 */
	int locationPermission();

	/** 前面での一度の測位を予約する。 */
	boolean startLocation(long token);

	/** 対応する測位を中止する。 */
	void cancelLocation(long token);

	/** カメラの有無を調べる。権限もファイルも要求しない。 */
	boolean supportsCamera();

	/** 撮影画面を開く依頼を次の UI イベントへ回す。 */
	boolean startCapture(long token);

	/** 撮影前の予約、または結果待ちを中止する。 */
	void cancelCapture(long token);

	/** 通信、機密情報、生体認証、共有のうち使える種類を返す。 */
	int serviceSupport();

	/** アプリのネイティブコードの機能の名前を、JSON の配列で返す。含まない構成では空。 */
	default String nativeModules() {
		return "[]";
	}

	/** 種類ごとの依頼を受け付ける。結果は Native.serviceResult で返す。 */
	boolean startService(int kind, long token, String request);

	/** 番号の合う依頼を取り消す。 */
	void cancelService(long token);

	/** WebSocket の結果を受け取る。どのスレッドから呼んでもよい。json が false なら値はない。 */
	void socketResult(long token, int code, boolean json, byte[] body);

	/** 端末が通知に対応するかを許可状態とは独立に確認する。 */
	boolean supportsNotifications();

	/** 受け付けた場合は UI スレッドで後から結果を通知する。 */
	boolean startNotification(long token, int action, String title, String body, String id,
			String link, int badge, long at);

	/** 未処理の通知を取り消す。 */
	void cancelNotification(long token);

	/** ウィジェットを含む構成と、置ける端末かを調べる。 */
	boolean supportsWidgets();

	/** ウィジェットの表示を差し替える。0 は成功、1 は設定にない名前、2 は失敗。 */
	int updateWidget(String name, String content);

	/** 音声と動画を再生できる構成かを返す。 */
	boolean supportsMedia();

	/** 再生の準備を始める。data が null なら url から読む。受け付けなければ false。 */
	boolean openMedia(long id, String url, byte[] data);

	/** 開いた再生に指示する。番号の意味は ruvo-platform の media.rs と同じ。 */
	void controlMedia(long id, int command, double value);

	/** 描画面の上に重ねる表示を置き換える。並びは ruvo-platform の Overlay::encode と同じ。 */
	void setOverlays(double[] values);

	/** アプリの UI 部品の一覧を置き換える。座標は論理ピクセルの JSON。 */
	void setNativeViews(String json);

	/** OS の部品の標準の大きさ。並びは SystemControls.sizes と同じ。 */
	String controlSizes();

	/** OS の部品の一覧を置き換える。座標は論理ピクセルの JSON。 */
	void setControls(String json);

	/** 警告かメニューを開く。中身は dialog.rs と同じ JSON。 */
	void openDialog(String json);

	/** 開いた警告かメニューを、答えを待たずに閉じる。 */
	void closeDialog(long id);

	/** 指定した種類の触覚フィードバックをビューに依頼する。 */
	boolean impact(int style);

	/**
	 * 画像ファイルの中身を読む。
	 *
	 * @param size 展開した幅、高さ、EXIF の向き（1〜8、不明なら 0）、縮める前の幅、高さを書き込む、長さ5の配列
	 * @param max 展開した画像の、長い辺の上限。1以上
	 * @return アルファを乗算済みの RGBA。向きは直さず、受け取った側が直す。読めなければ null
	 */
	byte[] decodeImage(byte[] data, int[] size, int max);
}
