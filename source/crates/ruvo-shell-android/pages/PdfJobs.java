/**
 * PDF の取得とページ描画の寿命を管理する。画面から外れた行の仕事は待ち行列に残さない。
 *
 * 依頼、取り消し、結果の反映は UI スレッドだけで行う。処理中の取り消しは作業側でも調べる。
 */
package dev.ruvo.shell;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.InterruptedIOException;
import java.net.HttpURLConnection;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.FutureTask;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.Consumer;
import java.util.function.Predicate;

/** PDF の開閉と描画は直列にし、通信の遅れがほかの表示を止めないようにする。 */
final class PdfJobs implements AutoCloseable {
	/** 通信で読む PDF の上限。 */
	private static final long MAX_BYTES = 100L * 1024 * 1024;
	private static final int TIMEOUT_MS = 30_000;
	private static final int MAX_REDIRECTS = 10;

	/** TS の DeviceError.code と同じ名前を持つ失敗。 */
	static final class Failure extends Exception {
		private static final long serialVersionUID = 1L;
		final String code;

		/** 通信の失敗を TS の種類に変える。 */
		Failure(String code) {
			this.code = code;
		}
	}

	final ThreadPoolExecutor worker = pool(1);
	private final ThreadPoolExecutor network = pool(2);
	/** 通信中の切断は待たされることがある。UI でも取得処理と同じ列でも待たない。 */
	private final ThreadPoolExecutor disconnect = pool(1);

	/** 必要なときだけ最大 threads 本のスレッドを使う。 */
	private static ThreadPoolExecutor pool(int threads) {
		ThreadPoolExecutor pool = new ThreadPoolExecutor(
				threads, threads, 30, TimeUnit.SECONDS, new LinkedBlockingQueue<>());

		pool.allowCoreThreadTimeOut(true);
		return pool;
	}

	/** 利用しなくなった一時ファイルを消す。 */
	static void discard(File file) {
		if (file != null) {
			file.delete();
		}
	}

	/** PDF を開く依頼一つ。転送されても同じ依頼として取り消す。 */
	final class Load {
		private final AtomicReference<HttpURLConnection> connection = new AtomicReference<>();
		private volatile boolean cancelled;
		private FutureTask<Void> pending;

		/** 画面の切り替えか破棄で不要になったか。 */
		boolean cancelled() {
			return cancelled;
		}

		/** 通信開始、次の読み取り、次ページの寸法の取得に入る前に調べる。 */
		void check() throws InterruptedIOException {
			if (cancelled) {
				throw new InterruptedIOException();
			}
		}

		/** 通信の順番が来たときに、まだ必要なものだけ始める。 */
		void start(Runnable work) {
			pending = new FutureTask<>(() -> {
				if (!cancelled) {
					work.run();
				}
			}, null);
			network.execute(pending);
		}

		/** 転送先を毎回確認し、最後まで読めたファイルだけを呼び出し元に渡す。 */
		File fetch(URL url, File folder, Predicate<URL> allowed) throws Failure {
			File file = null;

			try {
				for (int at = 0; at <= MAX_REDIRECTS; at++) {
					check();

					if (!allowed.test(url)) {
						throw new Failure("denied");
					}

					HttpURLConnection active = (HttpURLConnection) url.openConnection();

					try {
						attach(active);

						String next = redirect(active);

						if (next != null) {
							url = new URL(url, next);
							continue;
						}

						check();
						file = File.createTempFile("remote", ".pdf", folder);
						receive(active.getInputStream(), file);
						return file;
					} finally {
						detach();
					}
				}

				throw new Failure("io");
			} catch (Failure failure) {
				discard(file);
				throw failure;
			} catch (SocketTimeoutException late) {
				discard(file);
				throw new Failure("timeout");
			} catch (IOException | RuntimeException broken) {
				discard(file);
				throw new Failure("io");
			}
		}

		/** 応答が成功なら null、転送なら次の URL を返す。 */
		private String redirect(HttpURLConnection active) throws IOException, Failure {
			active.setInstanceFollowRedirects(false);
			active.setConnectTimeout(TIMEOUT_MS);
			active.setReadTimeout(TIMEOUT_MS);
			check();

			int status = active.getResponseCode();

			check();

			String next = active.getHeaderField("Location");

			if (status >= 300 && status < 400 && next != null) {
				return next;
			}

			if (status < 200 || status >= 300) {
				throw new Failure("io");
			}

			return null;
		}

		/** 読み取り中に取り消されたときも、入力と出力の両方を閉じる。 */
		private void receive(InputStream from, File file) throws IOException, Failure {
			byte[] part = new byte[64 * 1024];
			long total = 0;

			try (InputStream in = from; FileOutputStream out = new FileOutputStream(file)) {
				while (true) {
					check();

					int size = in.read(part);

					check();

					if (size < 0) {
						return;
					}

					total += size;

					if (total > MAX_BYTES) {
						throw new Failure("too_large");
					}

					out.write(part, 0, size);
				}
			}
		}

		/** 接続先を登録する。直前に取り消されたときも呼び出し側の finally で外す。 */
		void attach(HttpURLConnection active) throws InterruptedIOException {
			connection.set(active);
			check();
		}

		/** 通信を終えた側と取り消す側の片方だけが接続を閉じる。 */
		void detach() {
			HttpURLConnection active = connection.getAndSet(null);

			if (active != null) {
				active.disconnect();
			}
		}

		/** 待ち行列から取り除き、処理中なら読み取りを止める。 */
		void cancel() {
			cancelled = true;

			if (pending != null) {
				pending.cancel(true);
				network.remove(pending);
				pending = null;
			}

			HttpURLConnection active = connection.getAndSet(null);

			if (active != null) {
				disconnect.execute(active::disconnect);
			}
		}
	}

	/** 1 行を描く仕事。作業側から Android のビューを読まずに中止を判断する。 */
	static final class Draw implements Runnable {
		private final Consumer<Draw> work;
		private volatile boolean cancelled;

		/** 行が再利用されるまで有効な処理を預かる。 */
		private Draw(Consumer<Draw> work) {
			this.work = work;
		}

		/** 読んでいる間にスクロールや拡大が起きたか。 */
		boolean cancelled() {
			return cancelled;
		}

		/** 取り消しと行き違って作業が始まっても、不要なページは開かない。 */
		@Override
		public void run() {
			if (!cancelled) {
				work.accept(this);
			}
		}
	}

	/** 表示している行ごとに、最後に依頼された描画一つだけを持つ。 */
	final class Rows<Key> {
		private final Map<Key, Draw> pending = new HashMap<>();

		/** 同じ行の古い描画を置き換える。 */
		void draw(Key key, Consumer<Draw> work) {
			cancel(key);

			Draw draw = new Draw(work);

			pending.put(key, draw);
			worker.execute(draw);
		}

		/** UI に戻ってきた結果が最後の依頼と一致するときだけ受け取る。 */
		boolean finish(Key key, Draw draw) {
			return pending.remove(key, draw);
		}

		/** 画面から外れた行の予約を取り消す。 */
		void cancel(Key key) {
			Draw draw = pending.remove(key);

			if (draw != null) {
				stop(draw);
			}
		}

		/** ページを並べ直す前に、古い描画をまとめて止める。 */
		void clear() {
			pending.values().forEach(this::stop);
			pending.clear();
		}

		/** 作業中なら中止を知らせ、待っているなら参照ごと手放す。 */
		private void stop(Draw draw) {
			draw.cancelled = true;
			worker.remove(draw);
		}
	}

	/** 画面ごとの取り消しを済ませた後、接続と文書の後始末を最後まで実行する。 */
	@Override
	public void close() {
		network.shutdownNow();
		disconnect.shutdown();
		worker.shutdown();
	}
}
