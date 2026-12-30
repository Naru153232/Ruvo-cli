/** ファイルの選択と共有で使う、一件だけを待つ外部画面の依頼。UI スレッドで操作する。 */
package dev.ruvo.shell;

import java.util.function.IntConsumer;
import java.util.function.Predicate;

final class PendingActivity {
	private final Predicate<Runnable> post;
	private final IntConsumer dismiss;
	private final Runnable release;
	private long pending;
	private int opened;
	private boolean closed;

	/** Android に依存する処理は各窓口から受け取る。 */
	PendingActivity(Predicate<Runnable> post, IntConsumer dismiss, Runnable release) {
		this.post = post;
		this.dismiss = dismiss;
		this.release = release;
	}

	/** JNI から戻っても同じ依頼が残っているときだけ実行する。 */
	boolean start(long token, Runnable open) {
		if (closed || token == 0 || pending != 0) {
			return false;
		}

		pending = token;

		if (!post.test(() -> {
			if (pending == token) {
				open.run();
			}
		})) {
			finish(token);
			return false;
		}

		return true;
	}

	/** 外部画面が結果を返すときの番号を記録する。 */
	void opened(int code) {
		opened = code;
	}

	/** 最初の画面終了だけを引き取り、内容の転送や共有先の通知が終わるまで依頼は残す。 */
	long receive(int code) {
		if (opened == 0 || opened != code) {
			return 0;
		}

		opened = 0;
		return pending;
	}

	/** 依頼を取り出してから後始末し、結果の二重送信と古い処理からの通知を防ぐ。 */
	boolean finish(long token) {
		if (token == 0 || pending != token) {
			return false;
		}

		pending = 0;
		opened = 0;
		release.run();
		return true;
	}

	/** 外部画面の終了がその場で通知されても、結果は取り消した後なので引き取らない。 */
	void cancel(long token) {
		int code = opened;

		if (finish(token) && code != 0) {
			dismiss.accept(code);
		}
	}

	/** 画面の破棄後は、後から届く処理も次の依頼も受け付けない。 */
	void close() {
		closed = true;
		cancel(pending);
	}
}
