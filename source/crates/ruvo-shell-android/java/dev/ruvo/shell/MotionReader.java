/**
 * MotionEvent から、Rust 側に渡す値を取り出す。
 *
 * 主な機能
 * - 指、ペン、マウスの位置と状態、ペンの筆圧と傾きの読み取り
 * - ホイールの回転の読み取り
 *
 * 意味の解釈は src/motion.rs が行う。
 */
package dev.ruvo.shell;

import android.os.Build;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;

/** MotionEvent を配列に直す。 */
final class MotionReader {
	/** 1点あたりの値の数。位置、筆圧、傾き、向きの順に並べる。 */
	private static final int VALUES = 5;

	/** 作らせない。 */
	private MotionReader() {}

	/** 操作を伝える。 */
	static void send(long id, View view, MotionEvent event) {
		int count = event.getPointerCount();
		int[] header = {
			event.getActionMasked(),
			event.getActionIndex(),
			event.getButtonState(),
			event.getActionButton(),
			isCanceled(event) ? 1 : 0,
			event.getMetaState(),
		};
		int[] pointers = new int[count * 2];
		float[] values = new float[3 + count * VALUES];

		values[0] = density(view);
		values[1] = view.getWidth();
		values[2] = view.getHeight();

		for (int i = 0; i < count; i++) {
			pointers[i * 2] = event.getPointerId(i);
			pointers[i * 2 + 1] = event.getToolType(i);
			int at = 3 + i * VALUES;

			values[at] = event.getX(i);
			values[at + 1] = event.getY(i);
			values[at + 2] = event.getPressure(i);
			values[at + 3] = event.getAxisValue(MotionEvent.AXIS_TILT, i);
			values[at + 4] = event.getOrientation(i);
		}

		Native.motion(id, header, pointers, values);
	}

	/** OS の部品に触れて動いた指を、後ろの操作に使うかを返す。 */
	static boolean takeControl(long id, View view, MotionEvent start, MotionEvent now) {
		return Native.takeControl(id, new float[] {
			density(view), start.getX(), start.getY(), now.getX(), now.getY(),
		});
	}

	/** ホイールの回転を伝え、使ったかを返す。 */
	static boolean scroll(long id, View view, MotionEvent event) {
		ViewConfiguration configuration = ViewConfiguration.get(view.getContext());
		float[] values = {
			event.getX(),
			event.getY(),
			event.getAxisValue(MotionEvent.AXIS_HSCROLL),
			event.getAxisValue(MotionEvent.AXIS_VSCROLL),
			configuration.getScaledHorizontalScrollFactor(),
			configuration.getScaledVerticalScrollFactor(),
			density(view),
		};

		return Native.scroll(id, values);
	}

	/** 手のひらなどと判定されて取り消されたかを返す。 */
	private static boolean isCanceled(MotionEvent event) {
		return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
				&& (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
	}

	/** 論理ピクセル1つあたりの物理ピクセル数を返す。 */
	private static float density(View view) {
		return view.getResources().getDisplayMetrics().density;
	}
}
