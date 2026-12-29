/**
 * 表示した文字を選んだときの、両端のつまみとコピーのメニューを出す。
 *
 * 主な機能
 * - OS のテーマのつまみを、描画面の上に置く
 * - つまみの移動を Rust 側に伝える
 * - コピーと全選択のメニュー
 *
 * マウスで選んだときは何も出さない。コピーは Ctrl+C で行う。
 */
package dev.ruvo.shell;

import android.content.res.TypedArray;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.view.ActionMode;
import android.view.Menu;
import android.view.MenuItem;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import android.widget.ImageView;

/** 選択範囲の操作。描画面と同じ位置と大きさの親に、つまみを加える。 */
final class SelectionHandles extends ActionMode.Callback2 {
	private static final int START = 0;
	private static final int END = 1;

	/** 指で押しやすい大きさ。単位は dp。 */
	private static final int TOUCH_SIZE = 48;

	private final RuvoView view;
	private final ImageView[] handles = new ImageView[2];

	/** 先頭と末尾のキャレットの、左、上、幅、高さ。 */
	private final float[] area = new float[8];

	private ActionMode menu;
	private boolean visible;

	/** 選び終わるまでメニューを出さないように、描画面かつまみを押しているかを覚える。 */
	private boolean pressing;

	/** 押した位置から、動かすキャレットの中心までの距離。 */
	private float grabX;
	private float grabY;

	/** まだ何も表示しない。 */
	SelectionHandles(RuvoView view) {
		this.view = view;
	}

	/** 選択範囲の変化を反映する。`shown` が偽なら、選んでいても何も出さない。 */
	void update(boolean shown) {
		if (!Native.textSelection(view.hostId(), area) || !shown) {
			hide();
			return;
		}

		visible = true;
		place(START);
		place(END);

		if (menu != null) {
			menu.invalidateContentRect();
		} else {
			showMenu();
		}
	}

	/** 描画面かつまみを押したか、離した。 */
	void setPressing(boolean pressing) {
		this.pressing = pressing;

		if (pressing) {
			closeMenu();
		} else {
			// 選択を消すタップでは、次の描画までに選択がなくなるので、メニューは出ない。
			view.postOnAnimation(this::showMenu);
		}
	}

	/** つまみとメニューを消す。 */
	void hide() {
		visible = false;
		closeMenu();

		for (int index = 0; index < handles.length; index++) {
			if (handles[index] != null) {
				((ViewGroup) handles[index].getParent()).removeView(handles[index]);
				handles[index] = null;
			}
		}
	}

	/** つまみを、キャレットの下に合わせる。 */
	private void place(int index) {
		if (handles[index] == null) {
			handles[index] = create(index);
		}

		ImageView handle = handles[index];
		int width = handle.getDrawable().getIntrinsicWidth();
		// OS のつまみの先端は、先頭用では右から、末尾用では左から4分の1の位置にある。
		float tip = index == START ? width * 0.75f : width * 0.25f;
		int from = index * 4;

		handle.setX(area[from] - tip - handle.getPaddingLeft());
		handle.setY(area[from + 1] + area[from + 3]);
	}

	/** テーマのつまみを作り、親に加える。 */
	private ImageView create(int index) {
		int name =
				index == START
						? android.R.attr.textSelectHandleLeft
						: android.R.attr.textSelectHandleRight;
		TypedArray theme = view.getContext().obtainStyledAttributes(new int[] {name});
		Drawable image = theme.getDrawable(0);

		theme.recycle();
		ImageView handle = new ImageView(view.getContext());
		float density = view.getResources().getDisplayMetrics().density;
		int size = Math.round(TOUCH_SIZE * density);
		int side = Math.max(0, (size - image.getIntrinsicWidth()) / 2);
		int below = Math.max(0, size - image.getIntrinsicHeight());

		handle.setImageDrawable(image);
		handle.setPadding(side, 0, side, below);
		handle.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
		handle.setOnTouchListener((target, event) -> drag(index, event));
		((ViewGroup) view.getParent()).addView(handle, new FrameLayout.LayoutParams(
				ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT));
		return handle;
	}

	/** つまみの移動を伝える。反対の端を越えても、押したつまみに届く動きで続ける。 */
	private boolean drag(int index, MotionEvent event) {
		switch (event.getActionMasked()) {
			case MotionEvent.ACTION_DOWN:
				int from = index * 4;

				grabX = area[from] + area[from + 2] / 2 - event.getRawX();
				grabY = area[from + 1] + area[from + 3] / 2 - event.getRawY();
				setPressing(true);
				Native.holdSelection(view.hostId(), index == START);
				break;
			case MotionEvent.ACTION_MOVE:
				Native.extendSelection(view.hostId(), event.getRawX() + grabX,
						event.getRawY() + grabY);
				break;
			case MotionEvent.ACTION_UP:
			case MotionEvent.ACTION_CANCEL:
				setPressing(false);
				break;
			default:
				break;
		}

		view.flush();
		return true;
	}

	/** 選び終わっていれば、メニューを出す。 */
	private void showMenu() {
		if (visible && !pressing && menu == null) {
			menu = view.startActionMode(this, ActionMode.TYPE_FLOATING);
		}
	}

	/** 選択を残したまま、メニューだけを閉じる。 */
	private void closeMenu() {
		ActionMode current = menu;

		// 先に手放し、利用者が閉じたときと区別する。
		menu = null;

		if (current != null) {
			current.finish();
		}
	}

	/** コピーと全選択を並べる。 */
	@Override
	public boolean onCreateActionMode(ActionMode mode, Menu items) {
		items.add(Menu.NONE, android.R.id.copy, 0, android.R.string.copy);
		items.add(Menu.NONE, android.R.id.selectAll, 1, android.R.string.selectAll);
		return true;
	}

	/** 項目は変わらない。 */
	@Override
	public boolean onPrepareActionMode(ActionMode mode, Menu items) {
		return false;
	}

	/** コピーしたら選択を終える。全選択では、続けてコピーできるように残す。 */
	@Override
	public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
		if (item.getItemId() == android.R.id.copy) {
			Native.edit(view.hostId(), Native.COPY);
			mode.finish();
		} else if (item.getItemId() == android.R.id.selectAll) {
			Native.edit(view.hostId(), Native.SELECT_ALL);
		} else {
			return false;
		}

		view.flush();
		return true;
	}

	/** 利用者が閉じたときは、選択もやめる。 */
	@Override
	public void onDestroyActionMode(ActionMode mode) {
		if (menu == null) {
			return;
		}

		menu = null;
		Native.clearSelection(view.hostId());
		view.flush();
	}

	/** メニューが文字を隠さないように、選んだ範囲を伝える。 */
	@Override
	public void onGetContentRect(ActionMode mode, View target, Rect bounds) {
		bounds.set(
				(int) Math.min(area[0], area[4]),
				(int) Math.min(area[1], area[5]),
				(int) Math.ceil(Math.max(area[0] + area[2], area[4] + area[6])),
				(int) Math.ceil(Math.max(area[1] + area[3], area[5] + area[7])));

		// 複数の行にまたがるときは、途中の行が画面の幅まで続くことがある。
		if (area[5] > area[1]) {
			bounds.left = 0;
			bounds.right = view.getWidth();
		}

		// 終わりのつまみは行の下に出るので、メニューがつまみを隠さないように含める。
		ImageView end = handles[END];

		if (end != null && end.getDrawable() != null) {
			bounds.bottom += end.getDrawable().getIntrinsicHeight();
		}
	}
}
