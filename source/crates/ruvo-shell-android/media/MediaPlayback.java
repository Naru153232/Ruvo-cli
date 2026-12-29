/**
 * 音声の再生を MediaPlayer に渡し、変化を Rust 側に知らせる。
 *
 * 主な機能
 * - https の URL と、アプリに含まれるファイルの再生
 * - 再生、停止、位置、音量、繰り返しの指示
 * - 音声フォーカスの取得と、ほかのアプリが鳴らしたときの停止
 *
 * 指示は Engine の処理中に届くので、通知は必ず UI スレッドの次の処理に回す。番号の意味は
 * ruvo-platform の media.rs と一致させる。URL とファイルの内容は記録に出さない。
 */
package dev.ruvo.shell;

import android.content.Context;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.media.MediaDataSource;
import android.media.MediaPlayer;
import android.os.Handler;
import java.util.HashMap;
import java.util.Map;

/** 番号ごとの MediaPlayer を持つ。すべて UI スレッドで動く。 */
final class MediaPlayback implements RuvoView.Media {
	private static final int READY = 0;
	private static final int PLAYING = 1;
	private static final int PAUSED = 2;
	private static final int TIME = 3;
	private static final int ENDED = 4;
	private static final int BLOCKED = 5;
	private static final int FAILED = 6;

	/** 失敗の種類。 */
	private static final int UNREADABLE = 0;
	private static final int CORRUPT = 1;

	/** 再生中に位置を知らせる間隔（ミリ秒）。 */
	private static final long INTERVAL = 250;

	/** 一つの再生。 */
	private static final class Item {
		final MediaPlayer player = new MediaPlayer();
		final boolean isFile;
		boolean prepared;
		/** 再生を頼まれているか。 */
		boolean wanted;
		/** 準備ができたら移る位置（ミリ秒）。なければ負。 */
		int target = -1;
		float volume = 1;
		boolean muted;
		/** 再生の速さ。指示がなければ 0 で、OS の設定に触らない。 */
		float rate;

		Item(boolean isFile) {
			this.isFile = isFile;
		}
	}

	/** メモリ上のファイルを MediaPlayer に読ませる。 */
	private static final class Bytes extends MediaDataSource {
		private final byte[] data;

		Bytes(byte[] data) {
			this.data = data;
		}

		/** 指定した位置から写す。終わりより先なら -1。 */
		@Override
		public int readAt(long position, byte[] buffer, int offset, int size) {
			if (position >= data.length) {
				return -1;
			}

			int count = (int) Math.min(size, data.length - position);

			System.arraycopy(data, (int) position, buffer, offset, count);
			return count;
		}

		@Override
		public long getSize() {
			return data.length;
		}

		@Override
		public void close() {}
	}

	private final RuvoView view;
	private final Handler handler;
	private final AudioManager audio;
	private final AudioAttributes attributes = new AudioAttributes.Builder()
			.setUsage(AudioAttributes.USAGE_MEDIA)
			.setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
			.build();
	private final AudioFocusRequest focus;
	private final Map<Long, Item> items = new HashMap<>();
	private final Runnable tick = this::tick;
	private boolean ticking;
	private boolean hasFocus;
	private boolean closed;

	/** 起動時には何も読み込まず、音声フォーカスも求めない。 */
	MediaPlayback(RuvoView view, Context context, Handler handler) {
		this.view = view;
		this.handler = handler;
		audio = context.getSystemService(AudioManager.class);
		focus = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
				.setAudioAttributes(attributes)
				.setOnAudioFocusChangeListener(this::focusChanged, handler)
				.build();
	}

	/** 変化を、Engine の処理が終わった後に知らせる。 */
	private void send(long id, int kind, double value) {
		send(id, kind, value, 0, 0);
	}

	/** 大きさも付けて知らせる。大きさは動画の準備ができたときだけ使う。 */
	private void send(long id, int kind, double value, int width, int height) {
		handler.post(() -> {
			if (!closed && items.containsKey(id)) {
				view.mediaEvent(id, kind, value, width, height);
			}
		});
	}

	/** 表示の合わせ方を、今の動画の大きさで作り直させる。 */
	private void resized(long id) {
		handler.post(() -> {
			if (!closed && items.containsKey(id)) {
				view.videoResized(id);
			}
		});
	}

	/** 開いて準備を始める。data が null なら url から読む。 */
	@Override
	public boolean open(long id, String url, byte[] data) {
		if (closed || items.containsKey(id)) {
			return false;
		}

		Item item = new Item(data != null);
		MediaPlayer player = item.player;

		try {
			player.setAudioAttributes(attributes);

			if (data != null) {
				player.setDataSource(new Bytes(data));
			} else {
				player.setDataSource(url);
			}
		} catch (Exception error) {
			player.release();
			return false;
		}

		player.setOnPreparedListener((ignored) -> prepared(id, item));
		player.setOnCompletionListener((ignored) -> completed(id, item));
		player.setOnErrorListener((ignored, what, extra) -> {
			boolean isFormat = extra == MediaPlayer.MEDIA_ERROR_MALFORMED
					|| extra == MediaPlayer.MEDIA_ERROR_UNSUPPORTED;

			send(id, FAILED, item.isFile && isFormat ? CORRUPT : UNREADABLE);
			return true;
		});
		player.setOnVideoSizeChangedListener((ignored, width, height) -> resized(id));
		items.put(id, item);
		player.prepareAsync();
		return true;
	}

	/** 準備ができた。頼まれていた位置と再生をここで行う。 */
	private void prepared(long id, Item item) {
		if (items.get(id) != item) {
			return;
		}

		item.prepared = true;
		resized(id);
		int duration = item.player.getDuration();

		send(id, READY, duration < 0 ? -1 : duration / 1000.0, item.player.getVideoWidth(),
				item.player.getVideoHeight());

		if (item.target >= 0) {
			seek(item.player, item.target);
			item.target = -1;
		}

		if (item.wanted) {
			start(id, item);
		}
	}

	/** 最後まで再生した。繰り返しのときは MediaPlayer が呼ばない。 */
	private void completed(long id, Item item) {
		if (items.get(id) != item) {
			return;
		}

		item.wanted = false;
		send(id, ENDED, 0);
		releaseFocus();
	}

	/** 開いた再生に指示する。 */
	@Override
	public void control(long id, int command, double value) {
		Item item = items.get(id);

		if (item == null) {
			return;
		}

		MediaPlayer player = item.player;

		switch (command) {
			case 0:
				item.wanted = true;

				if (item.prepared) {
					start(id, item);
				}

				break;
			case 1:
				pause(id, item);
				releaseFocus();
				break;
			case 2:
				int target = (int) Math.min(Integer.MAX_VALUE, Math.round(value * 1000));

				if (item.prepared) {
					seek(player, target);
				} else {
					item.target = target;
				}

				break;
			case 3:
				item.volume = (float) value;
				applyVolume(item);
				break;
			case 4:
				player.setLooping(value != 0);
				break;
			case 5:
				item.muted = value != 0;
				applyVolume(item);
				break;
			case 6:
				items.remove(id);
				player.release();
				releaseFocus();
				break;
			case 7:
				item.rate = (float) value;

				// 止まっている間に速さを入れると再生が始まるので、次の開始まで待つ。
				if (item.prepared && player.isPlaying()) {
					applyRate(item);
				}

				break;
			default:
				break;
		}
	}

	/** 端末が対応しない速さは、通常の速さのままにする。 */
	private static void applyRate(Item item) {
		if (item.rate == 0) {
			return;
		}

		try {
			item.player.setPlaybackParams(item.player.getPlaybackParams().setSpeed(item.rate));
		} catch (IllegalArgumentException | IllegalStateException error) {
			// 速さを変えられないだけなので、再生は続ける。
		}
	}

	/** 引数が一つの seekTo は前のキーフレームに戻るので、指定の位置に最も近いコマへ移る。 */
	private static void seek(MediaPlayer player, int milliseconds) {
		player.seekTo(milliseconds, MediaPlayer.SEEK_CLOSEST);
	}

	/** MediaPlayer には消音がないので、音量を 0 にして表す。 */
	private static void applyVolume(Item item) {
		float volume = item.muted ? 0 : item.volume;

		item.player.setVolume(volume, volume);
	}

	/** 音声フォーカスを得てから鳴らす。得られなければ、始めさせなかったことを知らせる。 */
	private void start(long id, Item item) {
		if (!hasFocus) {
			hasFocus = audio != null
					&& audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
		}

		if (!hasFocus) {
			item.wanted = false;
			send(id, BLOCKED, 0);
			return;
		}

		item.player.start();
		applyRate(item);
		send(id, PLAYING, 0);

		if (!ticking) {
			ticking = true;
			handler.postDelayed(tick, INTERVAL);
		}
	}

	/** 止めて、止まったことを知らせる。 */
	private void pause(long id, Item item) {
		boolean wasPlaying = item.wanted;

		item.wanted = false;

		if (item.prepared && item.player.isPlaying()) {
			item.player.pause();
		}

		if (wasPlaying) {
			send(id, PAUSED, 0);
		}
	}

	/** 再生中のものの位置を知らせる。再生中のものがなくなったら止まる。 */
	private void tick() {
		ticking = false;

		if (closed) {
			return;
		}

		for (Map.Entry<Long, Item> entry : items.entrySet()) {
			Item item = entry.getValue();

			if (item.prepared && item.player.isPlaying()) {
				send(entry.getKey(), TIME, item.player.getCurrentPosition() / 1000.0);
				ticking = true;
			}
		}

		if (ticking) {
			handler.postDelayed(tick, INTERVAL);
		}
	}

	/** ほかのアプリが鳴らし始めたら止める。電話などの短い中断の後も、自動では再開しない。 */
	private void focusChanged(int change) {
		if (change != AudioManager.AUDIOFOCUS_LOSS
				&& change != AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
			return;
		}

		hasFocus = false;

		for (Map.Entry<Long, Item> entry : items.entrySet()) {
			pause(entry.getKey(), entry.getValue());
		}
	}

	/** 鳴らしているものがなくなったら、音声フォーカスを返す。 */
	private void releaseFocus() {
		if (!hasFocus) {
			return;
		}

		for (Item item : items.values()) {
			if (item.wanted) {
				return;
			}
		}

		hasFocus = false;
		audio.abandonAudioFocusRequest(focus);
	}

	/** 動画を映す先を変える。null なら映さず、音だけを続ける。 */
	@Override
	public void setSurface(long id, android.view.Surface surface) {
		Item item = items.get(id);

		if (item != null) {
			item.player.setSurface(surface);
		}
	}

	/** 動画の縦横の画素数。分からなければ 0。 */
	@Override
	public int[] videoSize(long id) {
		Item item = items.get(id);

		if (item == null || !item.prepared) {
			return new int[] {0, 0};
		}

		return new int[] {item.player.getVideoWidth(), item.player.getVideoHeight()};
	}

	/** 画面を閉じるときに、すべて止めて手放す。 */
	@Override
	public void close() {
		closed = true;

		for (Item item : items.values()) {
			item.player.release();
		}

		items.clear();
		handler.removeCallbacks(tick);

		if (hasFocus) {
			hasFocus = false;
			audio.abandonAudioFocusRequest(focus);
		}
	}
}
