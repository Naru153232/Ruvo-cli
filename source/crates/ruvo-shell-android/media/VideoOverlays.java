/**
 * 動画の再生を、描画面の上の要素の位置に重ねる。
 *
 * 主な機能
 * - 要素ごとの TextureView の作成、移動、取り外し
 * - 祖先のはみ出しの切り抜きと、枠への合わせ方
 *
 * TextureView は普通の View と同じく重ね順と切り抜きに従い、触れても入力を奪わない。
 * すべて UI スレッドで、Engine の処理が終わってから動く。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.view.Surface;
import android.view.TextureView;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;

/** 要素の番号ごとに、切り抜きの枠と動画の表示を一組持つ。 */
final class VideoOverlays implements RuvoView.Overlays {
	/** 一件あたりの値の数。 */
	private static final int STRIDE = 13;
	private static final int CONTAIN = 0;
	private static final int COVER = 1;

	/** 一つの表示。 */
	private final class Entry implements TextureView.SurfaceTextureListener {
		final FrameLayout clip;
		final TextureView texture;
		long media;
		Surface surface;
		/** 合わせ方と枠の画素数。動画の大きさが後から分かったときに使う。 */
		int fit;
		int width;
		int height;

		Entry() {
			clip = new FrameLayout(activity);
			texture = new TextureView(activity);
			clip.setClipChildren(true);
			clip.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
			texture.setSurfaceTextureListener(this);
			clip.addView(texture);
		}

		/** 映す動画を変える。前の動画からは外す。 */
		void attach(long next) {
			if (next == media) {
				return;
			}

			if (media != 0) {
				player.setSurface(media, null);
			}

			media = next;

			if (surface != null) {
				player.setSurface(media, surface);
			}
		}

		@Override
		public void onSurfaceTextureAvailable(SurfaceTexture texture, int width, int height) {
			surface = new Surface(texture);

			if (media != 0) {
				player.setSurface(media, surface);
			}
		}

		@Override
		public void onSurfaceTextureSizeChanged(SurfaceTexture texture, int width, int height) {}

		/** 表示が消えるときは、再生から外してから手放す。 */
		@Override
		public boolean onSurfaceTextureDestroyed(SurfaceTexture texture) {
			if (media != 0) {
				player.setSurface(media, null);
			}

			if (surface != null) {
				surface.release();
				surface = null;
			}

			return true;
		}

		@Override
		public void onSurfaceTextureUpdated(SurfaceTexture texture) {}

		/** 今の動画の大きさに合わせて、行列を作り直す。 */
		void refit() {
			texture.setTransform(scale(fit, player.videoSize(media), width, height));
			texture.invalidate();
		}

		/** 再生から外し、画面から取り除く。 */
		void remove() {
			attach(0);
			layer.removeView(clip);
		}
	}

	private final RuvoView view;
	private final Activity activity;
	private final RuvoView.Media player;
	private final Map<Long, Entry> entries = new HashMap<>();
	/** すべての表示を入れる層。描画面のすぐ上に置く。 */
	private FrameLayout layer;

	VideoOverlays(RuvoView view, Activity activity, RuvoView.Media player) {
		this.view = view;
		this.activity = activity;
		this.player = player;
	}

	/** 描画面と同じ親の、描画面の直後に層を置く。親がまだなければ false。 */
	private boolean prepare() {
		if (layer != null) {
			return true;
		}

		if (!(view.getParent() instanceof ViewGroup)) {
			return false;
		}

		ViewGroup parent = (ViewGroup) view.getParent();

		layer = new FrameLayout(activity);
		layer.setClipChildren(true);
		layer.setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
		parent.addView(layer, parent.indexOfChild(view) + 1, new FrameLayout.LayoutParams(
				ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
		return true;
	}

	/** 一覧を置き換える。一覧にない表示は外す。 */
	@Override
	public void update(double[] values) {
		if (!prepare()) {
			return;
		}

		float density = view.getResources().getDisplayMetrics().density;
		Set<Long> seen = new HashSet<>();

		detachChanged(values);

		for (int at = 0; at + STRIDE <= values.length; at += STRIDE) {
			long node = (long) values[at];
			Entry entry = entries.get(node);

			if (entry == null) {
				entry = new Entry();
				entries.put(node, entry);
				layer.addView(entry.clip);
			}

			seen.add(node);
			place(entry, values, at, density);
		}

		entries.entrySet().removeIf((item) -> {
			if (seen.contains(item.getKey())) {
				return false;
			}

			item.getValue().remove();
			return true;
		});
	}

	/**
	 * 動画が変わる表示と消える表示を、付け替える前にすべて外す。要素の間で動画が入れ替わるとき、
	 * 後から外すと、移った先の表示まで消える。
	 */
	private void detachChanged(double[] values) {
		Map<Long, Long> next = new HashMap<>();

		for (int at = 0; at + STRIDE <= values.length; at += STRIDE) {
			next.put((long) values[at], (long) values[at + 1]);
		}

		for (Map.Entry<Long, Entry> item : entries.entrySet()) {
			Long media = next.get(item.getKey());

			if (media == null || media != item.getValue().media) {
				item.getValue().attach(0);
			}
		}
	}

	/** 動画の大きさが分かった、または変わったときに、合わせ直す。 */
	@Override
	public void resized(long media) {
		for (Entry entry : entries.values()) {
			if (entry.media == media) {
				entry.refit();
			}
		}
	}

	/** 切り抜きの枠と動画の表示の位置、大きさ、合わせ方を決める。 */
	private void place(Entry entry, double[] values, int at, float density) {
		long media = (long) values[at + 1];
		int fit = (int) values[at + 2];
		boolean visible = values[at + 4] != 0;
		int frameX = px(values[at + 5], density);
		int frameY = px(values[at + 6], density);
		int frameWidth = px(values[at + 7], density);
		int frameHeight = px(values[at + 8], density);
		int clipX = px(values[at + 9], density);
		int clipY = px(values[at + 10], density);
		int clipWidth = px(values[at + 11], density);
		int clipHeight = px(values[at + 12], density);
		FrameLayout.LayoutParams outer = new FrameLayout.LayoutParams(clipWidth, clipHeight);
		FrameLayout.LayoutParams inner = new FrameLayout.LayoutParams(frameWidth, frameHeight);

		entry.attach(media);
		entry.clip.setVisibility(visible ? View.VISIBLE : View.INVISIBLE);
		outer.leftMargin = clipX;
		outer.topMargin = clipY;
		inner.leftMargin = frameX - clipX;
		inner.topMargin = frameY - clipY;
		entry.clip.setLayoutParams(outer);
		entry.texture.setLayoutParams(inner);
		entry.fit = fit;
		entry.width = frameWidth;
		entry.height = frameHeight;
		entry.refit();
	}

	/** 論理ピクセルを画素にする。 */
	private static int px(double value, float density) {
		return (int) Math.round(value * density);
	}

	/** 枠いっぱいに伸びた動画を、合わせ方に従って縮めるか広げる。大きさが分からなければ伸ばす。 */
	private static Matrix scale(int fit, int[] size, int width, int height) {
		Matrix matrix = new Matrix();

		if (size[0] <= 0 || size[1] <= 0 || width <= 0 || height <= 0 || fit > COVER) {
			return matrix;
		}

		float sx = (float) width / size[0];
		float sy = (float) height / size[1];
		float scale = fit == CONTAIN ? Math.min(sx, sy) : Math.max(sx, sy);

		matrix.setScale(scale / sx, scale / sy, width / 2f, height / 2f);
		return matrix;
	}

	/** すべて外す。 */
	@Override
	public void close() {
		for (Entry entry : entries.values()) {
			entry.remove();
		}

		entries.clear();

		if (layer != null && layer.getParent() instanceof ViewGroup) {
			((ViewGroup) layer.getParent()).removeView(layer);
		}

		layer = null;
	}
}
