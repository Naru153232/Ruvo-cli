// 描画面の寿命、次のフレームと時刻の予約、Engine が返した表示依頼をまとめて扱う。
package dev.ruvo.shell;

import android.os.Handler;
import android.view.Choreographer;
import android.view.SurfaceHolder;
import android.view.View;

/** 画面一つにつき一つの描画予約を保持する。UI スレッドだけで使う。 */
final class ViewFrames {
	private final RuvoView view;
	private final Handler handler;
	private final RuvoView.StatusListener listener;
	private final ViewInput input;
	private final SystemControls controls;
	private final Runnable wake = this::onWake;
	private final int[] output = new int[Native.OUTPUT_SIZE];
	private boolean frameScheduled;
	private boolean flushing;
	private boolean hasSurface;

	/** 描画面を作り直すために、隠している。 */
	private boolean recreating;

	/** ホストの番号は起動と終了で変わるため、使うたびに描画面から受け取る。 */
	ViewFrames(RuvoView view, Handler handler, RuvoView.StatusListener listener,
			ViewInput input, SystemControls controls) {
		this.view = view;
		this.handler = handler;
		this.listener = listener;
		this.input = input;
		this.controls = controls;
	}

	/**
	 * Rust 側の依頼を反映する。
	 *
	 * IME への通知は同期で問い合わせを返すことがある。その中で再び呼ばれたら、外側が続きを行う。
	 */
	void flush() {
		if (view.hostId() == 0 || flushing || input.keyboard.isBatching()) {
			return;
		}

		flushing = true;

		try {
			do {
				Native.takeOutput(view.hostId(), output);
				apply(output[Native.OUT_FLAGS]);
				// 描画の依頼は描くまで残るので、繰り返す理由にしない。
			} while (view.hostId() != 0 && (output[Native.OUT_FLAGS] & ~Native.FRAME) != 0);
		} finally {
			flushing = false;
		}
	}

	/** 1回分の依頼を反映する。 */
	private void apply(int flags) {
		if ((flags & Native.FRAME) != 0 && !frameScheduled) {
			frameScheduled = true;
			Choreographer.getInstance().postFrameCallback(view);
		}

		if ((flags & Native.WAKE) != 0) {
			handler.removeCallbacks(wake);
			int delay = output[Native.OUT_WAKE_DELAY];

			if (delay >= 0) {
				handler.postDelayed(wake, delay);
			}
		}

		if ((flags & Native.STATUS) != 0) {
			listener.onStatus(Native.status(view.hostId()));
		}

		if ((flags & Native.RECREATE_SURFACE) != 0) {
			recreateSurface();
		}

		input.apply(flags, output);
	}

	/** 描画面を作り直す。隠すと OS が捨てるので、捨てられてから出し直す。 */
	private void recreateSurface() {
		if (hasSurface) {
			recreating = true;
			view.setVisibility(View.INVISIBLE);
		}
	}

	/** 作り直すために隠した画面を出し直す。隠すと外れるフォーカスも戻す。 */
	private void showAgain() {
		view.setVisibility(View.VISIBLE);
		view.requestFocus();
	}

	/** 頼まれていた時刻になった。 */
	private void onWake() {
		Native.wake(view.hostId());
		flush();
	}

	/** JS の時計だけを進めた場合も、続きの予約や入力の依頼は受け取る。 */
	void draw() {
		frameScheduled = false;
		if (Native.drawFrame(view.hostId())) {
			afterDraw();
		}

		flush();
	}

	/** 通常のフレームと回転直後の描画で、同じ順に部品と読み上げを更新する。 */
	private void afterDraw() {
		controls.apply();
		input.accessibility.afterDraw();
	}

	/** 同じ内容の予約を取り消して、OS が画面を表示する前に描く。 */
	void redrawNow() {
		cancelFrame();
		Native.draw(view.hostId());
		afterDraw();
		flush();
	}

	/** 先に描画面ができていた場合に、新しいホストへ渡す。 */
	void attach() {
		if (hasSurface) {
			Native.surface(view.hostId(), view.getHolder().getSurface());
		}
	}

	/** 描画面ができた。 */
	void surfaceCreated(SurfaceHolder holder) {
		hasSurface = true;

		if (view.hostId() != 0) {
			Native.surface(view.hostId(), holder.getSurface());
		}

		flush();
	}

	/** 描画面がなくなる。戻った後は触れてはならないので、すぐに手放す。 */
	void surfaceDestroyed() {
		hasSurface = false;
		Native.surface(view.hostId(), null);
		flush();

		if (recreating) {
			recreating = false;
			handler.post(this::showAgain);
		}
	}

	/** フレームの予約だけを取り消す。起動中、終了時に予約がなくてもよい。 */
	void cancelFrame() {
		if (frameScheduled) {
			frameScheduled = false;
			Choreographer.getInstance().removeFrameCallback(view);
		}
	}
}
