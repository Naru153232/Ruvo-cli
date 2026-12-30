/**
 * アプリの画面を1枚の描画面として表示し、入力を受け取る。
 *
 * 主な機能
 * - ホストの作成と終了
 * - 描画面の受け渡しと、画面更新に合わせた描画
 * - 画面の状態、タッチ、キー、IME の受け渡し
 * - Rust 側の依頼の反映
 *
 * Rust 側を呼んだ後は必ず flush を呼び、その間に出た依頼を反映する。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.Vibrator;
import android.os.VibratorManager;
import android.util.SparseArray;
import android.view.Choreographer;
import android.view.HapticFeedbackConstants;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.ViewStructure;
import android.view.WindowInsets;
import android.view.autofill.AutofillValue;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** 描画面と入力。UI スレッドだけで使う。 */
final class RuvoView extends SurfaceView
		implements SurfaceHolder.Callback2, HostCallbacks, Choreographer.FrameCallback {
	/** 説明の表示を受け持つ相手。 */
	interface StatusListener {
		/** 表示する説明を受け取る。消すときは null。 */
		void onStatus(String message);
	}

	/** ステータスバーや向きなど、ウィンドウの設定を受け持つ相手。 */
	interface ScreenListener {
		/** 引数の意味は HostCallbacks.setScreen と同じ。 */
		void onScreen(boolean statusBarHidden, int statusBarContent, int orientation,
				boolean keepAwake);
	}

	/** 明示的に有効にした同梱版だけが持つ、一回分の位置の窓口。 */
	interface Positioning {
		/** 構成と OS を調べる。 */
		boolean available();

		/** 許可を求めず現在の状態を返す。 */
		int permission();

		/** 前面で一回の測位を予約する。 */
		boolean start(long token);

		/** 依頼した測位を取り消す。 */
		void cancel(long token);

		/** 許可画面の結果を受け取る。 */
		boolean receive(int code, String[] permissions, int[] results);

		/** 許可後、操作可能に戻った時点で測位に進む。 */
		void resume();

		/** 画面を破棄するときは結果の返却も止める。 */
		void close();
	}

	/** 標準の撮影画面に連携する。同梱しないときは実装クラスをコンパイルしない。 */
	interface Camera {
		/** 端末のカメラの有無を調べる。 */
		boolean available();

		/** 撮影操作を予約する。 */
		boolean start(long token);

		/** 予約を取り消し、後から届く結果を破棄する。 */
		void cancel(long token);

		/** 要求に対応する OS の結果だけを受け付ける。 */
		boolean receive(int request, int result, Intent data);
	}

	/** 端末の通知窓口。使わない配布版では実装クラスをコンパイルしない。 */
	interface Notifications {
		/** 通知サービスの有無を返す。 */
		boolean available();

		/** 要求を受け付け、後で UI スレッドに結果を返す。 */
		boolean start(long token, int action, String title, String body, String id, String link,
				int badge, long at);

		/** 処理を始める前の取り消しを受け付ける。 */
		void cancel(long token);

		/** OS での選択が保留していた要求に対応するか確かめる。 */
		boolean receive(int code, String[] permissions, int[] results);
	}

	/** 通信、機密情報、生体認証、共有の窓口。使わない種類は実装クラスをコンパイルしない。 */
	interface Service {
		/** ホストがセンサーと端末の状態を受け持つ機能の名前か。 */
		static boolean ownsDevice(String module) {
			return "motion".equals(module) || "system".equals(module);
		}

		/** 画面が隠れている間は、続けて届く値を止める。 */
		default void setHidden(boolean hidden) {}

		/** 結果の番号。src/bridge/service.rs と同じ値にする。 */
		int OK = 0;
		int CANCELLED = 1;
		int DENIED = 2;
		int UNAVAILABLE = 3;
		int TIMEOUT = 4;
		int TOO_LARGE = 5;
		int CORRUPT = 6;
		int IO = 7;

		/** 依頼と結果の種類。 */
		int HTTP = 0;
		int SECRET = 1;
		int DONE = 2;
		int FILE = 3;
		int CLIPBOARD_TEXT = 4;
		int CLIPBOARD_IMAGE = 5;
		int JSON = 6;
		int IMAGE = 7;

		/** 端末で使えるかを返す。画面や許可の確認は出さない。 */
		boolean available();

		/** UI スレッドで受け付ける。結果は、戻った後に serviceResult へ渡す。 */
		boolean start(long token, org.json.JSONObject request);

		/** UI 部品の一覧を置き換える。部品を持つ窓口だけが実装する。 */
		default void views(String json) {}

		/** 許可画面の結果を引き取る。 */
		default boolean permissionResult(int code) {
			return false;
		}

		/** 番号の合う依頼を取り消す。 */
		void cancel(long token);

		/** 画面の破棄に合わせて後始末する。 */
		void close();

		/** アプリのネイティブコードの機能の名前を、JSON の配列で返す。 */
		default String modules() {
			return "[]";
		}

		/** 開いた画面が閉じた通知を引き取る。 */
		default boolean receive(int request) {
			return false;
		}

		/** 結果の内容も要る画面は、こちらを置き換える。 */
		default boolean receive(int request, int result, android.content.Intent data) {
			return receive(request);
		}
	}

	/** 音声と動画の再生。使わない配布版では実装クラスをコンパイルしない。 */
	interface Media {
		/** 開いて準備を始める。data が null なら url から読む。受け付けなければ false。 */
		boolean open(long id, String url, byte[] data);

		/** 開いた再生に指示する。番号の意味は ruvo-platform の media.rs と同じ。 */
		void control(long id, int command, double value);

		/** 動画を映す先を変える。null なら映さない。 */
		void setSurface(long id, android.view.Surface surface);

		/** 動画の縦横の画素数。分からなければ 0。 */
		int[] videoSize(long id);

		/** すべて止めて手放し、以後は通知しない。 */
		void close();
	}

	/** 描画面の上に重ねる表示。使わない配布版では実装クラスをコンパイルしない。 */
	interface Overlays {
		/** 一覧を置き換える。並びは ruvo-platform の Overlay::encode と同じで、論理ピクセル。 */
		void update(double[] values);

		/** 動画の大きさが分かった、または変わった。 */
		void resized(long media);

		/** すべて外す。 */
		void close();
	}

	/** ホーム画面のウィジェットの窓口。設定しないアプリでは実装クラスをコンパイルしない。 */
	interface Widgets {
		/** 端末がウィジェットに対応するかを返す。 */
		boolean available();

		/** 表示を保存し、置かれているものを描き直す。0 は成功、1 は設定にない名前、2 は失敗。 */
		int update(String name, String content);
	}

	private final StatusListener listener;
	private final ScreenListener screen;
	private final Keyboard keyboard;
	private final Notifications notifications;
	private final Positioning positioning;
	private final Camera camera;
	private final Widgets widgets;
	/** 通信、機密情報、生体認証、共有の順。使わないものは null。 */
	private final Service[] services;
	/** センサーと端末の状態。使わないアプリでは null。 */
	private final Service device;
	/** 写真の選択と保存。使わないアプリでは null。 */
	private final Service photos;
	/** バックグラウンドの予約。使わないアプリでは null。 */
	private final Service background;
	/** 連絡先とカレンダー。使わないアプリでは null。 */
	private final Service contacts;
	private final Service calendar;
	/** Web のページと PDF の表示。使わない配布版では空。 */
	private final Service[] pages;
	private final Media media;
	private final Overlays overlays;
	private final SystemControls controls;
	private final SystemDialogs dialogs;
	private final Accessibility accessibility;
	private final FoldObserver fold;
	private final SelectionHandles selection = new SelectionHandles(this);

	/** 最後に触れたのが、マウスではなく指かペンか。 */
	private boolean touched;
	private final Handler handler = new Handler(Looper.getMainLooper());
	private final Runnable wake = this::onWake;
	private final int[] output = new int[Native.OUTPUT_SIZE];

	/** ホストの番号。大きさが決まるまでと、終了した後は 0。 */
	private long host;

	/** 起動に失敗したか終了した。もう一度は作らない。 */
	private boolean finished;

	/** ホストを作る前に届いたリンク。最後の一件だけを開く。 */
	private String pendingLink;

	/** ホストを作る前に押された通知の識別子とリンク。最後の一件だけを伝える。 */
	private String[] pendingNotification;

	private int lifecycle = Native.INACTIVE;
	private WindowInsets insets;
	private boolean frameScheduled;
	private boolean flushing;
	private boolean hasSurface;

	/** 描画面を作り直すために、隠している。 */
	private boolean recreating;

	/** 濁点のように次の文字と組み合わさるキーの状態。 */
	private final DeadKeys deadKeys = new DeadKeys(KeyCharacterMap::getDeadChar);

	/** 描画面と、説明やウィンドウの設定を受け持つ相手を用意する。 */
	RuvoView(Activity context, StatusListener listener, ScreenListener screen) {
		super(context);
		this.listener = listener;
		this.screen = screen;
		keyboard = new Keyboard(this);
		notifications = DeviceFeatures.notifications(this, context, handler);
		camera = DeviceFeatures.camera(this, context, handler);
		positioning = DeviceFeatures.location(this, context, handler);
		widgets = DeviceFeatures.widgets(context);
		services = new Service[] {
			DeviceFeatures.network(this, context, handler),
			DeviceFeatures.secrets(this, context, handler),
			DeviceFeatures.biometrics(this, context, handler),
			DeviceFeatures.share(this, context, handler),
			DeviceFeatures.picker(this, context, handler),
			DeviceFeatures.clipboardData(this, context, handler),
			DeviceFeatures.appNative(this, context, handler),
		};
		device = DeviceFeatures.device(this, context, handler);
		photos = DeviceFeatures.photos(this, context, handler);
		background = DeviceFeatures.background(this, context, handler);
		contacts = DeviceFeatures.contacts(this, context, handler);
		calendar = DeviceFeatures.calendar(this, context, handler);
		pages = java.util.stream.Stream.of(
				DeviceFeatures.webView(this, context, handler),
				DeviceFeatures.pdf(this, context, handler))
				.filter(java.util.Objects::nonNull).toArray(Service[]::new);
		media = DeviceFeatures.media(this, context, handler);
		overlays = media == null ? null : DeviceFeatures.overlays(this, context, media);
		controls = new SystemControls(this);
		dialogs = new SystemDialogs(this, handler);
		accessibility = new Accessibility(this);
		fold = new FoldObserver(context, handler, this::updateMetrics);
		setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
		setFocusable(true);
		setFocusableInTouchMode(true);
		// 画面全体を1つの要素として扱うので、OS のフォーカスの枠は出さない。
		setDefaultFocusHighlightEnabled(false);
		getHolder().addCallback(this);
	}

	/** ホストの番号を返す。0 は「なし」で、渡しても無視される。 */
	long hostId() {
		return host;
	}

	/** アプリの状態を伝える。 */
	void setLifecycle(int state) {
		lifecycle = state;

		if (device != null) {
			device.setHidden(state == Native.BACKGROUND);
		}

		// ホストを作る前に呼ぶと、別のスレッドで進めている共有ライブラリの読み込みを待ってしまう。
		if (host != 0) {
			Native.lifecycle(host, state);
		}

		if (positioning != null && state == Native.ACTIVE) {
			positioning.resume();
		}

		flush();
	}

	/** メモリの不足を伝える。 */
	void trimMemory(int level) {
		Native.trimMemory(host, level);
		flush();
	}

	/** 戻る操作を伝え、アプリが使ったかを返す。 */
	boolean goBack() {
		boolean used = Native.goBack(host);

		flush();
		return used;
	}

	/** アプリを開いたリンクを伝える。起動中なら、ホストができてから伝える。 */
	void openLink(String link) {
		if (host == 0) {
			pendingLink = link;
			return;
		}

		Native.openLink(host, link);
		flush();
	}

	/** 利用者が押した通知を伝える。起動中なら、ホストができてから伝える。 */
	void openNotification(String id, String link) {
		if (host == 0) {
			pendingNotification = new String[] { id, link };
			return;
		}

		Native.openNotification(host, id, link);
		flush();
	}

	/** ホストを終わらせる。 */
	void shutDown() {
		finished = true;

		if (positioning != null) {
			positioning.close();
		}

		if (overlays != null) {
			overlays.close();
		}

		if (media != null) {
			media.close();
		}

		controls.close();
		dialogs.closeAll();
		fold.close();

		if (photos != null) {
			photos.close();
		}

		if (device != null) {
			device.close();
		}

		if (background != null) {
			background.close();
		}

		if (contacts != null) {
			contacts.close();
		}

		if (calendar != null) {
			calendar.close();
		}

		for (Service page : pages) {
			page.close();
		}

		for (Service service : services) {
			if (service != null) {
				service.close();
			}
		}

		selection.hide();
		handler.removeCallbacksAndMessages(null);
		Choreographer.getInstance().removeFrameCallback(this);
		Native.destroy(host);
		host = 0;
	}

	/** 画面の状態を伝える。最初に大きさが決まったときは、ホストを作る。 */
	void updateMetrics() {
		if (finished || getWidth() == 0 || getHeight() == 0) {
			return;
		}

		WindowMetrics metrics = new WindowMetrics(this, insets);

		fold.write(metrics.values);

		if (host != 0) {
			Native.resize(host, metrics.values, metrics.dark, metrics.reducedMotion);
			flush();
			return;
		}

		String language =
				getResources().getConfiguration().getLocales().get(0).toLanguageTag();

		try {
			host = AppSource.create(getContext(), this, metrics, language);
		} catch (RuntimeException error) {
			finished = true;
			listener.onStatus(error.getMessage());
			return;
		}

		Native.lifecycle(host, lifecycle);

		if (hasSurface) {
			Native.surface(host, getHolder().getSurface());
		}

		if (pendingLink != null) {
			Native.openLink(host, pendingLink);
			pendingLink = null;
		}

		if (pendingNotification != null) {
			Native.openNotification(host, pendingNotification[0], pendingNotification[1]);
			pendingNotification = null;
		}

		fold.startLater();
		flush();
	}

	/**
	 * Rust 側の依頼を反映する。
	 *
	 * IME への通知は同期で問い合わせを返すことがある。その中で再び呼ばれたら、外側が続きを行う。
	 */
	void flush() {
		if (host == 0 || flushing || keyboard.isBatching()) {
			return;
		}

		flushing = true;

		try {
			do {
				Native.takeOutput(host, output);
				apply(output[Native.OUT_FLAGS]);
				// 描画の依頼は描くまで残るので、繰り返す理由にしない。
			} while (host != 0 && (output[Native.OUT_FLAGS] & ~Native.FRAME) != 0);
		} finally {
			flushing = false;
		}
	}

	/** 1回分の依頼を反映する。 */
	private void apply(int flags) {
		if ((flags & Native.FRAME) != 0 && !frameScheduled) {
			frameScheduled = true;
			Choreographer.getInstance().postFrameCallback(this);
		}

		if ((flags & Native.WAKE) != 0) {
			handler.removeCallbacks(wake);
			int delay = output[Native.OUT_WAKE_DELAY];

			if (delay >= 0) {
				handler.postDelayed(wake, delay);
			}
		}

		if ((flags & Native.STATUS) != 0) {
			listener.onStatus(Native.status(host));
		}

		if ((flags & Native.RECREATE_SURFACE) != 0) {
			recreateSurface();
		}

		if ((flags & Native.TEXT_SELECTION) != 0) {
			selection.update(touched);
		}

		keyboard.apply(flags, output);
	}

	/** 描画面を作り直す。隠すと OS が捨てるので、捨てられてから出し直す。 */
	private void recreateSurface() {
		if (hasSurface) {
			recreating = true;
			setVisibility(INVISIBLE);
		}
	}

	/** 作り直すために隠した画面を出し直す。隠すと外れるフォーカスも戻す。 */
	private void showAgain() {
		setVisibility(VISIBLE);
		requestFocus();
	}

	/** 頼まれていた時刻になった。 */
	private void onWake() {
		Native.wake(host);
		flush();
	}

	/** 画面更新に合わせて1回描く。続きが必要なら、描いた後の依頼で再び予約される。 */
	@Override
	public void doFrame(long frameTimeNanos) {
		frameScheduled = false;
		Native.draw(host);
		controls.apply();
		accessibility.afterDraw();
		flush();
	}

	/** 描画面ができた。 */
	@Override
	public void surfaceCreated(SurfaceHolder holder) {
		hasSurface = true;

		if (host != 0) {
			Native.surface(host, holder.getSurface());
		}

		flush();
	}

	/** 描画面の大きさが変わった。画素の大きさは描くときに合わせる。 */
	@Override
	public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
		updateMetrics();
	}

	/** OS が画面を表示する前に、新しい大きさの内容を求めている。回転中の乱れを防ぐ。 */
	@Override
	public void surfaceRedrawNeeded(SurfaceHolder holder) {
		updateMetrics();

		// ここで描くので、予約してある同じ内容の描画はやめる。続きが要れば flush が予約し直す。
		if (frameScheduled) {
			frameScheduled = false;
			Choreographer.getInstance().removeFrameCallback(this);
		}

		Native.draw(host);
		controls.apply();
		accessibility.afterDraw();
		flush();
	}

	/** 描画面がなくなる。戻った後は触れてはならないので、すぐに手放す。 */
	@Override
	public void surfaceDestroyed(SurfaceHolder holder) {
		hasSurface = false;
		Native.surface(host, null);
		flush();

		if (recreating) {
			recreating = false;
			handler.post(this::showAgain);
		}
	}

	/** 大きさが変わった。 */
	@Override
	protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
		super.onSizeChanged(width, height, oldWidth, oldHeight);
		// 配置の途中で説明の表示などを変えると反映されないので、終わってから伝える。
		handler.post(this::updateMetrics);
	}

	/** バー、切り欠き、キーボードに隠れる幅が変わった。 */
	@Override
	public WindowInsets onApplyWindowInsets(WindowInsets insets) {
		this.insets = insets;
		updateMetrics();
		return insets;
	}

	/** ウィンドウのフォーカスが変わった。 */
	@Override
	public void onWindowFocusChanged(boolean focused) {
		super.onWindowFocusChanged(focused);
		Native.windowFocus(host, focused);

		if (positioning != null && focused) {
			positioning.resume();
		}

		// 通知領域から変えた設定は、アプリが止まらずに変わるので、戻ったときに読み直す。
		if (focused) {
			updateMetrics();
		}

		flush();
	}

	/** 指とペン、押している間のマウスの操作。 */
	@Override
	public boolean onTouchEvent(MotionEvent event) {
		int action = event.getActionMasked();

		if (action == MotionEvent.ACTION_DOWN) {
			requestFocus();
			touched = event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE;
			selection.setPressing(true);
		}

		forwardTouch(event);
		return true;
	}

	/**
	 * OS の部品の上で動いた指を後ろの操作に使うなら、触れ始めから渡して true を返す。
	 *
	 * 部品で文字を入力していても、スクロールでは入力先を動かさない。
	 */
	boolean takeTouch(MotionEvent start, MotionEvent now) {
		if (!MotionReader.takeControl(host, this, start, now)) {
			return false;
		}

		touched = true;
		selection.setPressing(true);
		MotionReader.send(host, this, start);
		forwardTouch(now);
		return true;
	}

	/** 取り上げた指の続きを伝える。 */
	void forwardTouch(MotionEvent event) {
		int action = event.getActionMasked();

		MotionReader.send(host, this, event);
		flush();

		if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
			selection.setPressing(false);
		}
	}

	/** Android に通常の View と同じ方法で、共通 Engine の要素を公開する。 */
	@Override
	public android.view.accessibility.AccessibilityNodeProvider getAccessibilityNodeProvider() {
		return accessibility;
	}

	/** マウスのホバー。タッチ探索を利用中は、指の下の要素を読み上げる。 */
	@Override
	public boolean onHoverEvent(MotionEvent event) {
		if (accessibility != null && accessibility.explore(event)) {
			return true;
		}

		MotionReader.send(host, this, event);
		flush();
		return true;
	}

	/** マウスのボタンとホイール。 */
	@Override
	public boolean onGenericMotionEvent(MotionEvent event) {
		boolean used;

		switch (event.getActionMasked()) {
			case MotionEvent.ACTION_SCROLL:
				used = MotionReader.scroll(host, this, event);
				break;
			case MotionEvent.ACTION_BUTTON_PRESS:
			case MotionEvent.ACTION_BUTTON_RELEASE:
				MotionReader.send(host, this, event);
				used = true;
				break;
			default:
				return super.onGenericMotionEvent(event);
		}

		flush();
		return used;
	}

	/** キーが押された。 */
	@Override
	public boolean onKeyDown(int keyCode, KeyEvent event) {
		return key(keyCode, event, true) || super.onKeyDown(keyCode, event);
	}

	/** キーが離された。 */
	@Override
	public boolean onKeyUp(int keyCode, KeyEvent event) {
		return key(keyCode, event, false) || super.onKeyUp(keyCode, event);
	}

	/** キーを伝え、使われたかを返す。 */
	private boolean key(int keyCode, KeyEvent event, boolean down) {
		int unicode = event.getUnicodeChar();

		if ((unicode & KeyCharacterMap.COMBINING_ACCENT) != 0) {
			if (down) {
				deadKeys.press(unicode & KeyCharacterMap.COMBINING_ACCENT_MASK);
			}

			return true;
		}

		unicode = deadKeys.apply(keyCode, unicode, down);

		boolean used =
				Native.key(
						host,
						keyCode,
						unicode,
						event.getMetaState(),
						down,
						event.getRepeatCount());

		flush();
		return used;
	}

	/** 編集中の欄がある間だけ、文字の入力先になる。 */
	@Override
	public boolean onCheckIsTextEditor() {
		return keyboard.isEditing();
	}

	/** IME の接続を作る。 */
	@Override
	public InputConnection onCreateInputConnection(EditorInfo info) {
		return keyboard.connect(info);
	}

	/** 編集中の欄を自動入力に公開する。 */
	@Override
	public void onProvideAutofillVirtualStructure(ViewStructure structure, int flags) {
		super.onProvideAutofillVirtualStructure(structure, flags);
		keyboard.autofill().describe(structure);
	}

	/** 自動入力で選ばれた値を受け取る。 */
	@Override
	public void autofill(SparseArray<AutofillValue> values) {
		keyboard.autofill().fill(values);
	}

	/** 開発サーバーから届いたものを、UI スレッドで処理する。 */
	@Override
	public void onServerEvent() {
		handler.post(
				() -> {
					Native.receive(host);
					flush();
				});
	}

	/** OS がこのアプリだけに割り当てた保存先を返す。 */
	@Override
	public String storageDirectory() {
		return DeviceFeatures.STORAGE ? getContext().getFilesDir().getAbsolutePath() : null;
	}

	/** クリップボードの文字列を返す。 */
	@Override
	public String readClipboard() {
		ClipData clip = clipboard().getPrimaryClip();

		if (clip == null || clip.getItemCount() == 0) {
			return null;
		}

		CharSequence text = clip.getItemAt(0).coerceToText(getContext());

		return text == null ? null : text.toString();
	}

	/** 書き込みの窓口と触覚のハードウェアがあるかを調べる。 */
	@Override
	@SuppressWarnings("deprecation")
	public int deviceSupport() {
		int flags = clipboard() != null ? 1 : 0;

		if (!DeviceFeatures.HAPTICS) {
			return flags;
		}

		Vibrator vibrator;

		if (Build.VERSION.SDK_INT >= 31) {
			VibratorManager manager = getContext().getSystemService(VibratorManager.class);

			vibrator = manager == null ? null : manager.getDefaultVibrator();
		} else {
			vibrator = getContext().getSystemService(Vibrator.class);
		}

		if (vibrator != null && vibrator.hasVibrator()) {
			flags |= 2;
		}

		return flags;
	}

	/** 検査済みの URL を開くアプリを起動する。開くアプリがなければ false。 */
	@Override
	public boolean openUrl(String url) {
		try {
			Intent intent = new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url));

			intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
			getContext().startActivity(intent);
			return true;
		} catch (RuntimeException failure) {
			return false;
		}
	}

	/** クリップボードへ文字列を書く。テキストをログに送らない。 */
	@Override
	public boolean writeClipboard(String text) {
		ClipboardManager manager = clipboard();

		if (manager == null) {
			return false;
		}

		try {
			manager.setPrimaryClip(ClipData.newPlainText("Ruvo", text));
			return true;
		} catch (SecurityException denied) {
			return false;
		}
	}

	/** 許可画面から戻った直後も、前面で操作できるようになるまで測位しない。 */
	boolean activeForLocation() {
		return !finished && lifecycle == Native.ACTIVE && isAttachedToWindow() && hasWindowFocus();
	}

	/** 測位の利用可否を調べる。 */
	@Override
	public boolean supportsLocation() {
		return positioning != null && !finished && positioning.available();
	}

	/** 位置の許可状態を調べる。4 は未対応。 */
	@Override
	public int locationPermission() {
		return supportsLocation() ? positioning.permission() : 4;
	}

	/** 測位を予約する。 */
	@Override
	public boolean startLocation(long token) {
		return supportsLocation() && positioning.start(token);
	}

	/** まだ完了していない測位を止める。 */
	@Override
	public void cancelLocation(long token) {
		if (positioning != null) {
			positioning.cancel(token);
		}
	}

	/** 端末と同梱版の両方がカメラに対応する場合だけ撮影を有効にする。 */
	@Override
	public boolean supportsCamera() {
		return camera != null && !finished && camera.available();
	}

	/** 撮影画面は JNI から戻った後に開始する。 */
	@Override
	public boolean startCapture(long token) {
		return camera != null && !finished && camera.start(token);
	}

	/** 中止された依頼への返答を取り消す。 */
	@Override
	public void cancelCapture(long token) {
		if (camera != null) {
			camera.cancel(token);
		}
	}

	/** このビューから依頼した結果かどうかを確かめる。 */
	boolean captureResult(int request, int result, Intent data) {
		return camera != null && !finished && camera.receive(request, result, data);
	}

	/** 使える種類をビットで返す。1 は通信、2 は機密情報、4 は生体認証、8 は共有、16 はファイルの選択、32 はクリップボード。 */
	@Override
	public int serviceSupport() {
		int flags = 0;

		for (int index = 0; index < services.length; index++) {
			if (services[index] != null && !finished && services[index].available()) {
				flags |= 1 << index;
			}
		}

		return flags;
	}

	/** アプリのネイティブコードを含まなければ、空の一覧を返す。 */
	@Override
	public String nativeModules() {
		Service code = services[services.length - 1];

		String names = code == null || finished ? "[]" : code.modules();

		if (finished) {
			return names;
		}

		java.util.List<String> own = new java.util.ArrayList<>();

		if (device != null) {
			own.add("\"motion\",\"system\"");
		}

		if (background != null && background.available()) {
			own.add("\"background\"");
		}

		if (photos != null) {
			own.add("\"photos\"");
		}

		if (contacts != null) {
			own.add("\"contacts\"");
		}

		if (calendar != null) {
			own.add("\"calendar\"");
		}

		for (Service page : pages) {
			own.add("\"" + page.modules() + "\"");
		}

		if (own.isEmpty()) {
			return names;
		}

		String list = String.join(",", own);

		return names.length() <= 2 ? "[" + list + "]" : "[" + list + "," + names.substring(1);
	}

	/** アプリのネイティブコードが続けて送る値を Engine に渡す。終了した後の値は捨てる。 */
	void nativeEvent(String module, String name, String data) {
		if (host == 0 || finished) {
			return;
		}

		Native.nativeEvent(host, module, name, data);
		flush();
	}

	/** 種類ごとの窓口に渡す。内容は記録しない。 */
	@Override
	public boolean startService(int kind, long token, String request) {
		boolean own = kind == services.length - 1
				&& (device != null || background != null || photos != null
						|| contacts != null || calendar != null || pages.length > 0);

		if (kind < 0 || kind >= services.length || (services[kind] == null && !own) || finished) {
			return false;
		}

		try {
			org.json.JSONObject body = new org.json.JSONObject(request);

			// 端末の状態とバックグラウンドは、アプリのコードより先にホストの窓口が受ける。
			if (kind == services.length - 1) {
				String module = body.optString("module");

				if (device != null && Service.ownsDevice(module)) {
					return device.start(token, body);
				}

				if (background != null && "background".equals(module)) {
					return background.start(token, body);
				}

				if (photos != null && "photos".equals(module)) {
					return photos.start(token, body);
				}

				if (contacts != null && "contacts".equals(module)) {
					return contacts.start(token, body);
				}

				if (calendar != null && "calendar".equals(module)) {
					return calendar.start(token, body);
				}

				for (Service page : pages) {
					if (page.modules().equals(module)) {
						return page.start(token, body);
					}
				}
			}

			if (services[kind] == null) {
				return false;
			}

			return services[kind].start(token, body);
		} catch (org.json.JSONException invalid) {
			return false;
		}
	}

	/** 番号は全種類で重ならないので、すべての窓口に取り消しを伝える。 */
	@Override
	public void cancelService(long token) {
		if (photos != null) {
			photos.cancel(token);
		}

		if (contacts != null) {
			contacts.cancel(token);
		}

		if (calendar != null) {
			calendar.cancel(token);
		}

		for (Service page : pages) {
			page.cancel(token);
		}

		for (Service service : services) {
			if (service != null) {
				service.cancel(token);
			}
		}
	}

	/** 開いた画面の閉じた通知を、依頼した窓口に渡す。 */
	boolean serviceScreenClosed(int request, int result, android.content.Intent data) {
		if (photos != null && !finished && photos.receive(request, result, data)) {
			return true;
		}

		if (contacts != null && !finished && contacts.receive(request, result, data)) {
			return true;
		}

		for (Service service : services) {
			if (service != null && !finished && service.receive(request, result, data)) {
				return true;
			}
		}

		return false;
	}

	/** 結果を UI スレッドで Engine に渡す。終了した後の結果は捨てる。 */
	void serviceResult(long token, int code, int kind, int status, String head, byte[] body) {
		if (host == 0 || finished) {
			return;
		}

		Native.serviceResult(host, token, code, kind, status, head, body);
		flush();
	}

	/** 接続のスレッドから呼ばれるので、UI スレッドに渡し直す。 */
	@Override
	public void socketResult(long token, int code, boolean json, byte[] body) {
		// 6 は JSON の値、-1 は値のない成功。
		handler.post(() -> serviceResult(token, code, json ? 6 : -1, 0, null, body));
	}

	/** 通知サービスが使えることを OS の許可と区別する。 */
	@Override
	public boolean supportsNotifications() {
		return notifications != null && notifications.available();
	}

	/** 表示と許可判定をホストの処理が終わった後に回す。 */
	@Override
	public boolean startNotification(long token, int action, String title, String body, String id,
			String link, int badge, long at) {
		return notifications != null && !finished
				&& notifications.start(token, action, title, body, id, link, badge, at);
	}

	/** まだ投稿していない通知を破棄する。 */
	@Override
	public void cancelNotification(long token) {
		if (notifications != null) {
			notifications.cancel(token);
		}
	}

	/** Activity から届いた結果がこのビューの要求に対応するかを確認する。 */
	boolean permissionResult(int code, String[] permissions, int[] results) {
		if (finished) {
			return false;
		}

		if ((contacts != null && contacts.permissionResult(code))
				|| (calendar != null && calendar.permissionResult(code))) {
			return true;
		}

		if (positioning != null && positioning.receive(code, permissions, results)) {
			return true;
		}

		return notifications != null && notifications.receive(code, permissions, results);
	}

	/** 再生を含む構成かを返す。 */
	@Override
	public boolean supportsMedia() {
		return media != null && !finished;
	}

	/** 準備を始める。変化は、この呼び出しが終わった後に届く。 */
	@Override
	public boolean openMedia(long id, String url, byte[] data) {
		return supportsMedia() && media.open(id, url, data);
	}

	/** 開いた再生に指示する。 */
	@Override
	public void controlMedia(long id, int command, double value) {
		if (media != null) {
			media.control(id, command, value);
		}
	}

	/** 動画の表示を置き換える。View の変更は、Engine の処理が終わってから行う。 */
	@Override
	public void setNativeViews(String json) {
		Service code = services[services.length - 1];

		if (code != null || pages.length > 0) {
			handler.post(() -> {
				if (finished) {
					return;
				}

				if (code != null) {
					code.views(json);
				}

				for (Service page : pages) {
					page.views(json);
				}
			});
		}
	}

	@Override
	public void setOverlays(double[] values) {
		if (overlays != null) {
			handler.post(() -> {
				if (!finished) {
					overlays.update(values);
				}
			});
		}
	}

	/** OS の部品の標準の大きさを返す。 */
	@Override
	public String controlSizes() {
		return controls.sizes();
	}

	/** OS の部品の一覧を預かる。描いた直後に反映する。 */
	@Override
	public void setControls(String json) {
		controls.set(json);
	}

	/** 警告かメニューを開く。 */
	@Override
	public void openDialog(String json) {
		dialogs.open(json);
	}

	/** 開いた警告かメニューを閉じる。 */
	@Override
	public void closeDialog(long id) {
		dialogs.cancel(id);
	}

	/** 警告かメニューへの答えを Rust 側に渡し、その間に出た依頼を反映する。 */
	void dialogAnswered(long id, int button, String text) {
		if (!finished) {
			Native.dialogAnswer(host, id, button, text);
			flush();
		}
	}

	/** OS の部品の操作を Rust 側に渡し、その間に出た依頼を反映する。 */
	void controlMoved(long node, int phase, float value) {
		if (!finished) {
			Native.controlEvent(host, node, phase, value);
			flush();
		}
	}

	/** OS の部品の文字の値を Rust 側に渡し、その間に出た依頼を反映する。 */
	void controlTyped(long node, String text) {
		if (!finished) {
			Native.controlText(host, node, text);
			flush();
		}
	}

	/**
	 * OS の部品が文字の入力を受け始めたか、受け終えたことを Rust 側に渡し、その間に出た依頼を反映する。
	 *
	 * 入力先が描画面に戻り、続けて編集する欄もなければ、残ったキーボードを閉じる。
	 */
	void controlFocused(long node, boolean focused) {
		if (finished) {
			return;
		}

		Native.controlFocus(host, node, focused);
		flush();

		if (!focused && isFocused()) {
			keyboard.leave();
		}
	}

	/** OS の部品が文字の入力を受けているかを返す。 */
	boolean isControlTyping() {
		return controls.isTyping();
	}

	/** 再生の変化を Rust 側に渡し、その間に出た依頼を反映する。 */
	void mediaEvent(long id, int kind, double value, int width, int height) {
		if (finished) {
			return;
		}

		Native.mediaEvent(host, id, kind, value, width, height);
		flush();
	}

	/** 動画の大きさが分かった後は、一覧が変わらなくても合わせ直す。 */
	void videoResized(long media) {
		if (!finished && overlays != null) {
			overlays.resized(media);
		}
	}

	/** ウィジェットを含む構成で、端末も対応する場合だけ有効にする。 */
	@Override
	public boolean supportsWidgets() {
		return widgets != null && widgets.available();
	}

	/** 画面の描画とは関係なく、OS へ表示を渡す。 */
	@Override
	public int updateWidget(String name, String content) {
		return widgets == null ? 2 : widgets.update(name, content);
	}

	/** Engine の処理中に画面が変わって呼び返されないよう、処理が終わってから反映する。 */
	@Override
	public void setScreen(boolean statusBarHidden, int statusBarContent, int orientation,
			boolean keepAwake) {
		handler.post(() -> {
			if (!finished) {
				screen.onScreen(statusBarHidden, statusBarContent, orientation, keepAwake);
			}
		});
	}

	/** システムとビューの触覚設定に従う。強制するフラグや直接の振動制御は使わない。 */
	@Override
	public boolean impact(int style) {
		if (!DeviceFeatures.HAPTICS) {
			return false;
		}

		int kind;

		switch (style) {
			case 0: kind = HapticFeedbackConstants.CLOCK_TICK; break;
			case 1: kind = HapticFeedbackConstants.VIRTUAL_KEY; break;
			case 2: kind = HapticFeedbackConstants.LONG_PRESS; break;
			case 3: kind = HapticFeedbackConstants.CLOCK_TICK; break;
			// 結果を表す定数は Android 11 以降にある。古い端末では近いもので代える。
			case 4: kind = android.os.Build.VERSION.SDK_INT >= 30
					? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.VIRTUAL_KEY; break;
			case 5: kind = HapticFeedbackConstants.LONG_PRESS; break;
			case 6: kind = android.os.Build.VERSION.SDK_INT >= 30
					? HapticFeedbackConstants.REJECT : HapticFeedbackConstants.LONG_PRESS; break;
			default: return false;
		}

		return isHapticFeedbackEnabled() && performHapticFeedback(kind);
	}

	/** 画像を読む。 */
	@Override
	public byte[] decodeImage(byte[] data, int[] size) {
		return ImageReader.read(data, size);
	}

	/** クリップボードの窓口を返す。 */
	private ClipboardManager clipboard() {
		return (ClipboardManager) getContext().getSystemService(Context.CLIPBOARD_SERVICE);
	}
}
