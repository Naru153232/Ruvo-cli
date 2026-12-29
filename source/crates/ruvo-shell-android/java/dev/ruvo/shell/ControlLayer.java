/**
 * 重ねた OS の部品の上で動かした指を、後ろの一覧に渡す層。
 *
 * 主な機能
 * - 指が動き始めたときに、部品が使うか、後ろの一覧などを動かすかの判断
 * - 取り上げた指の続きを、描画面へ渡すこと
 *
 * 判断は Engine の input/control.rs が行う。
 */
package dev.ruvo.shell;

import android.view.MotionEvent;
import android.widget.FrameLayout;

/** すべての部品を入れる、描画面と同じ大きさの層。 */
final class ControlLayer extends FrameLayout {
	/** この論理ピクセルより動いたら、誰が使うかを決める。Engine の TOUCH_SLOP と合わせる。 */
	private static final float SLOP = 8;

	private final RuvoView view;
	/** まだ使い道を決めていない指の、触れ始め。決めた後と、指以外では null。 */
	private MotionEvent start;

	/** 指の続きを渡す描画面を覚えて、空の層を作る。 */
	ControlLayer(RuvoView view) {
		super(view.getContext());
		this.view = view;
	}

	/**
	 * スクロールするかもしれない場所にあると、中の部品に伝える。
	 *
	 * SeekBar は、これが false だと、触れただけで指を自分のものにする。
	 */
	@Override
	public boolean shouldDelayChildPressedState() {
		return true;
	}

	/** 部品に渡す前の操作を見て、後ろに渡すなら取り上げる。 */
	@Override
	public boolean onInterceptTouchEvent(MotionEvent event) {
		switch (event.getActionMasked()) {
			case MotionEvent.ACTION_DOWN:
				forget();

				if (event.getToolType(0) != MotionEvent.TOOL_TYPE_MOUSE) {
					start = MotionEvent.obtain(event);
				}

				return false;
			case MotionEvent.ACTION_MOVE:
				return start != null && takes(event);
			default:
				// 2本目の指が触れたら部品に任せる。
				forget();
				return false;
		}
	}

	/** 取り上げた指の続きを渡す。部品のない所に触れた指は受けず、描画面に任せる。 */
	@Override
	public boolean onTouchEvent(MotionEvent event) {
		if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
			return false;
		}

		view.forwardTouch(event);
		return true;
	}

	/** 画面から外れたら、預かった操作を手放す。 */
	@Override
	protected void onDetachedFromWindow() {
		forget();
		super.onDetachedFromWindow();
	}

	/** 十分に動いていれば、使い道を一度だけ決める。後ろに渡すなら渡し始めて true を返す。 */
	private boolean takes(MotionEvent event) {
		float slop = SLOP * getResources().getDisplayMetrics().density;
		float x = event.getX() - start.getX();
		float y = event.getY() - start.getY();

		if (Math.hypot(x, y) <= slop) {
			return false;
		}

		boolean taken = view.takeTouch(start, event);

		forget();
		return taken;
	}

	/** 触れ始めの記録を消す。 */
	private void forget() {
		if (start != null) {
			start.recycle();
			start = null;
		}
	}
}
