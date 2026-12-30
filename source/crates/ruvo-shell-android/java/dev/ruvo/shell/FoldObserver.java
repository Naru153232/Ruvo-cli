/**
 * 折りたたみ端末の折り目を、端末メーカーが入れた OS の拡張から読み取る。
 *
 * 主な機能
 * - 折り目の位置と開き具合の購読
 * - WindowMetrics の配列への書き込み
 *
 * 拡張のない端末でも動くように、名前で呼び出す。使うのは androidx.window と同じ公開の窓口である。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.content.pm.PackageManager;
import android.graphics.Rect;
import android.os.Build;
import android.os.Handler;
import java.util.List;
import java.util.function.Consumer;

/** 1つの Activity の折り目。拡張がなければ、いつも「折り目なし」になる。 */
final class FoldObserver {
	private static final String EXTENSIONS = "androidx.window.extensions.";
	private static final String FOLDING_FEATURE = EXTENSIONS + "layout.FoldingFeature";

	/** 拡張の FoldingFeature の値。 */
	private static final int TYPE_HINGE = 2;
	private static final int STATE_HALF_OPENED = 2;

	private final Activity activity;
	private final Handler handler;
	private final Runnable changed;

	/** 解除には、登録と同じものを渡す。拡張は別のスレッドから呼ぶことがある。 */
	private final Consumer<Object> listener = this::receive;

	/** 購読を始めたか。 */
	private boolean started;

	private Object component;
	private Rect bounds;
	private boolean halfOpened;
	private boolean separating;

	/**
	 * 変化は、UI スレッドで `changed` に知らせる。
	 *
	 * 拡張の読み込みは時間がかかるので、開き具合のセンサーがある端末だけがすぐに購読する。ほかの端末では、
	 * 最初の画面の後に startLater で始める。
	 */
	FoldObserver(Activity activity, Handler handler, Runnable changed) {
		this.activity = activity;
		this.handler = handler;
		this.changed = changed;

		if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
				&& activity.getPackageManager()
						.hasSystemFeature(PackageManager.FEATURE_SENSOR_HINGE_ANGLE)) {
			start();
		}
	}

	/** まだなら、今の処理が終わった後に購読を始める。 */
	void startLater() {
		if (!started) {
			handler.post(this::start);
		}
	}

	/** 購読を始める。 */
	private void start() {
		if (started) {
			return;
		}

		started = true;

		try {
			Object extensions =
					Class.forName(EXTENSIONS + "WindowExtensionsProvider")
							.getMethod("getWindowExtensions")
							.invoke(null);

			component =
					Class.forName(EXTENSIONS + "WindowExtensions")
							.getMethod("getWindowLayoutComponent")
							.invoke(extensions);

			if (component != null) {
				layoutComponent()
						.getMethod("addWindowLayoutInfoListener", Activity.class, Consumer.class)
						.invoke(component, activity, listener);
			}
		} catch (ReflectiveOperationException | RuntimeException | LinkageError missing) {
			component = null;
		}
	}

	/** 折り目を購読する窓口の型を返す。実装の型は公開されていない。 */
	private static Class<?> layoutComponent() throws ClassNotFoundException {
		return Class.forName(EXTENSIONS + "layout.WindowLayoutComponent");
	}

	/** 購読をやめる。 */
	void close() {
		if (component == null) {
			return;
		}

		try {
			layoutComponent()
					.getMethod("removeWindowLayoutInfoListener", Consumer.class)
					.invoke(component, listener);
		} catch (ReflectiveOperationException | RuntimeException | LinkageError missing) {
			// 解除できなくても、終わったビューは届いた値を使わない。
		}

		component = null;
	}

	/** 届いた配置から折り目を1つ選び、UI スレッドで入れ替える。 */
	private void receive(Object layout) {
		Rect nextBounds = null;
		boolean nextHalfOpened = false;
		boolean nextSeparating = false;

		try {
			List<?> features =
					(List<?>) layout.getClass().getMethod("getDisplayFeatures").invoke(layout);

			for (Object feature : features) {
				Class<?> type = feature.getClass();

				if (!type.getName().equals(FOLDING_FEATURE)) {
					continue;
				}

				int state = (int) type.getMethod("getState").invoke(feature);
				int kind = (int) type.getMethod("getType").invoke(feature);

				nextBounds = new Rect((Rect) type.getMethod("getBounds").invoke(feature));
				nextHalfOpened = state == STATE_HALF_OPENED;
				nextSeparating = kind == TYPE_HINGE || nextHalfOpened;
				break;
			}
		} catch (ReflectiveOperationException | RuntimeException unknown) {
			nextBounds = null;
		}

		Rect found = nextBounds;
		boolean isHalfOpened = nextHalfOpened;
		boolean isSeparating = nextSeparating;

		handler.post(() -> {
			bounds = found;
			halfOpened = isHalfOpened;
			separating = isSeparating;
			changed.run();
		});
	}

	/** 今の折り目を書き込む。並びは Native.create の metrics と同じ。 */
	void write(float[] values) {
		// 画面分割では、折り目がこのウィンドウの外にあっても知らせる端末がある。
		if (bounds == null || activity.isInMultiWindowMode()) {
			return;
		}

		values[10] = bounds.left;
		values[11] = bounds.top;
		values[12] = bounds.width();
		values[13] = bounds.height();
		values[14] = halfOpened ? 2 : 1;
		values[15] = separating ? 1 : 0;
	}
}
