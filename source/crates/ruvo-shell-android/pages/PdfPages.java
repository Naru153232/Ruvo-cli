/**
 * PDF (PdfRenderer) を、画面に重ねる部品にする。ruvo/pdf-view の PdfView が使う。
 *
 * ページを縦に並べ、見えているものだけを別のスレッドで画像にする。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.pdf.PdfRenderer;
import android.net.Uri;
import android.os.Handler;
import android.os.ParcelFileDescriptor;
import android.util.Base64;
import android.util.LruCache;
import android.view.View;
import android.view.ViewGroup;
import android.widget.AbsListView;
import android.widget.BaseAdapter;
import android.widget.HorizontalScrollView;
import android.widget.ImageView;
import android.widget.ListView;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONObject;

/** 表示中の PDF と、TS から預かった中身。 */
final class PdfPages extends PageOverlays {
	/** 通信で読む PDF の上限。 */
	private static final long MAX_BYTES = 100L * 1024 * 1024;
	private static final int TIMEOUT_MS = 30_000;
	private static final int MAX_REDIRECTS = 10;
	/** 一ページの画像の画素数の上限。大きく見せるときは、これより粗く描いて引き伸ばす。 */
	private static final int MAX_PIXELS = 8 * 1024 * 1024;
	/** 画像を覚えておく量。 */
	private static final int CACHE_BYTES = 64 * 1024 * 1024;

	/** TS の DeviceError.code と同じ名前を持つ失敗。 */
	private static final class Failure extends Exception {
		final String code;

		Failure(String code) {
			this.code = code;
		}
	}

	/** 開いた PDF。`WORKER` だけで使う。 */
	private static final class Document {
		final PdfRenderer renderer;
		/** ページの幅と高さ。72 分の 1 インチが 1。 */
		final int[][] sizes;

		Document(File file) throws IOException {
			ParcelFileDescriptor source =
					ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);

			try {
				renderer = new PdfRenderer(source);
			} catch (IOException | RuntimeException broken) {
				source.close();
				throw broken;
			}

			sizes = new int[renderer.getPageCount()][];

			try {
				for (int at = 0; at < sizes.length; at++) {
					try (PdfRenderer.Page page = renderer.openPage(at)) {
						sizes[at] = new int[] {
							Math.max(page.getWidth(), 1), Math.max(page.getHeight(), 1),
						};
					}
				}
			} catch (RuntimeException broken) {
				renderer.close();
				throw broken;
			}
		}
	}

	/** PdfRenderer は同時に使えないので、PDF の処理は一つのスレッドで順に行う。 */
	private final ExecutorService worker = Executors.newSingleThreadExecutor();
	/** 遅い通信が、ほかの PDF の表示を待たせないようにする。 */
	private final ExecutorService network = Executors.newCachedThreadPool();
	/** 預かった中身のファイル。 */
	private final Map<Integer, File> documents = new HashMap<>();
	private final File folder;

	PdfPages(RuvoView view, Activity activity, Handler handler) {
		super(view, activity, handler, "pdf");
		folder = new File(activity.getCacheDir(), "ruvo-pdf");
		// 前の起動が途中で終わったときの残りを消す。
		worker.execute(() -> {
			File[] left = folder.listFiles();

			for (File file : left == null ? new File[0] : left) {
				file.delete();
			}

			folder.mkdirs();
		});
	}

	@Override
	Page create() {
		return new Pdf();
	}

	@Override
	void call(long token, String method, JSONObject args) {
		int id = args.optInt("document", -1);

		if (id < 0) {
			reply(token, INVALID, "null");
			return;
		}

		switch (method) {
			case "store":
				String text = args.optString("data");

				worker.execute(() -> {
					File file = store(text);

					handler.post(() -> {
						if (file != null) {
							discard(documents.put(id, file));
						}

						reply(token, file == null ? CORRUPT : OK, "null");
					});
				});
				break;
			case "release":
				// 先に頼まれた保存が終わってから消す。
				worker.execute(() -> handler.post(() -> discard(documents.remove(id))));
				reply(token, OK, "null");
				break;
			default:
				reply(token, INVALID, "null");
		}
	}

	/** 中身をファイルに書き、PDF として読めるかを確かめる。読めなければ null。 */
	private File store(String text) {
		File file = null;

		try {
			file = File.createTempFile("document", ".pdf", folder);

			try (FileOutputStream out = new FileOutputStream(file)) {
				out.write(Base64.decode(text, Base64.DEFAULT));
			}

			new Document(file).renderer.close();
			return file;
		} catch (IOException | RuntimeException broken) {
			discard(file);
			return null;
		}
	}

	private static void discard(File file) {
		if (file != null) {
			file.delete();
		}
	}

	/** 転送先も確かめながら、ファイルに受け取る。 */
	private File fetch(String address, boolean allowHttp) throws Failure {
		File file = null;

		try {
			URL url = new URL(address);

			for (int at = 0; at <= MAX_REDIRECTS; at++) {
				if (!isOpenable(Uri.parse(url.toString()), allowHttp)) {
					throw new Failure("denied");
				}

				HttpURLConnection connection = (HttpURLConnection) url.openConnection();

				try {
					connection.setInstanceFollowRedirects(false);
					connection.setConnectTimeout(TIMEOUT_MS);
					connection.setReadTimeout(TIMEOUT_MS);

					int status = connection.getResponseCode();
					String next = connection.getHeaderField("Location");

					if (status >= 300 && status < 400 && next != null) {
						url = new URL(url, next);
						continue;
					}

					if (status < 200 || status >= 300) {
						throw new Failure("io");
					}

					file = File.createTempFile("remote", ".pdf", folder);
					receive(connection.getInputStream(), file);
					return file;
				} finally {
					connection.disconnect();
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

	private static void receive(InputStream from, File file) throws IOException, Failure {
		byte[] part = new byte[64 * 1024];
		long total = 0;

		try (InputStream in = from; FileOutputStream out = new FileOutputStream(file)) {
			for (int size = in.read(part); size >= 0; size = in.read(part)) {
				total += size;

				if (total > MAX_BYTES) {
					throw new Failure("too_large");
				}

				out.write(part, 0, size);
			}
		}
	}

	@Override
	public void close() {
		super.close();

		for (File file : documents.values()) {
			discard(file);
		}

		documents.clear();
		worker.shutdown();
		network.shutdownNow();
	}

	/** PDF の表示一つ。横にはみ出す倍率では、横にも動かせる。 */
	private final class Pdf extends Page {
		private final HorizontalScrollView across = new HorizontalScrollView(activity) {
			@Override
			protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
				super.onSizeChanged(width, height, oldWidth, oldHeight);
				// 配置の途中では中の大きさを変えられない。
				handler.post(Pdf.this::relayout);
			}
		};
		private final ListView list = new ListView(activity) {
			/** 横に動かす枠の中では幅が決まらないので、並べる幅をそのまま使う。 */
			@Override
			protected void onMeasure(int width, int height) {
				super.onMeasure(
						View.MeasureSpec.makeMeasureSpec(listWidth, View.MeasureSpec.EXACTLY), height);
			}
		};
		private final LruCache<Integer, Bitmap> images = new LruCache<Integer, Bitmap>(CACHE_BYTES) {
			@Override
			protected int sizeOf(Integer at, Bitmap image) {
				return image.getByteCount();
			}
		};
		private Document document;
		private String source;
		/** 開くたびに増える番号。古い読み込みと描画の結果を捨てる。 */
		private int generation;
		/** 最後に TS が指定したページ。変わったときだけ移る。 */
		private int given = 1;
		/** 今見えていて、TS に知らせたページ。 */
		private int shown = 1;
		/** 倍率。0 なら幅に合わせる。 */
		private double scale;
		/** 並べたときの、横に広いページの幅。 */
		private int listWidth;

		Pdf() {
			int gap = Math.round(8 * activity.getResources().getDisplayMetrics().density);

			list.setDivider(null);
			list.setDividerHeight(gap);
			list.setSelector(new android.graphics.drawable.ColorDrawable(Color.TRANSPARENT));
			list.setFocusable(false);
			across.setFillViewport(true);
			across.addView(list, new ViewGroup.LayoutParams(0, ViewGroup.LayoutParams.MATCH_PARENT));
			list.setOnScrollListener(new AbsListView.OnScrollListener() {
				/** 利用者が動かしたときだけ、ページの変化を知らせる。 */
				private boolean moving;

				@Override
				public void onScrollStateChanged(AbsListView rows, int state) {
					moving = moving || state != SCROLL_STATE_IDLE;
					report();

					if (state == SCROLL_STATE_IDLE) {
						moving = false;
					}
				}

				@Override
				public void onScroll(AbsListView rows, int first, int count, int total) {
					report();
				}

				private void report() {
					int page = central();

					if (moving && page > 0 && page != shown) {
						shown = page;
						emit("pageChange", page);
					}
				}
			});
		}

		@Override
		View widget() {
			return across;
		}

		/** 真ん中に見えているページ。なければ 0。 */
		private int central() {
			int middle = list.getHeight() / 2;

			for (int at = list.getChildCount() - 1; at >= 0; at--) {
				if (list.getChildAt(at).getTop() <= middle) {
					return list.getFirstVisiblePosition() + at + 1;
				}
			}

			return 0;
		}

		@Override
		void update(JSONObject props, boolean allowHttp) {
			String url = props.isNull("url") ? null : props.optString("url");
			int stored = props.optInt("document");
			String next = url == null ? "#" + stored : url;
			int page = props.optInt("page", 1);
			double latest = props.isNull("scale") ? 0 : props.optDouble("scale", 0);

			if (latest != scale) {
				scale = latest;
				relayout();
			}

			if (!next.equals(source)) {
				source = next;
				given = page;
				open(url, documents.get(stored), allowHttp);
			} else if (given != page) {
				given = page;

				// アプリが onPageChange の値を戻しただけなら、動かさない。
				if (given != shown) {
					go();
				}
			}
		}

		/** 前の PDF を閉じ、新しいものを読む。 */
		private void open(String url, File stored, boolean allowHttp) {
			int current = ++generation;

			clear();

			if (url == null) {
				if (stored != null) {
					worker.execute(() -> read(stored, current));
				}

				return;
			}

			network.execute(() -> {
				try {
					File file = fetch(url, allowHttp);

					worker.execute(() -> {
						read(file, current);
						// 開いた後は、名前を消しても読み続けられる。
						discard(file);
					});
				} catch (Failure failure) {
					fail(current, failure.code);
				} catch (java.util.concurrent.RejectedExecutionException closed) {
					// 画面が閉じた。残ったファイルは次の起動で消す。
				}
			});
		}

		private void fail(int current, String code) {
			handler.post(() -> {
				if (current == generation) {
					emit("error", code);
				}
			});
		}

		/** PDF の処理のスレッドで開き、UI スレッドで見せる。 */
		private void read(File file, int current) {
			Document opened;

			try {
				opened = new Document(file);
			} catch (IOException | RuntimeException broken) {
				fail(current, "corrupt");
				return;
			}

			handler.post(() -> {
				if (current != generation) {
					release(opened);
					return;
				}

				document = opened;
				relayout();
				list.setAdapter(new Rows());
				go();
				emit("load", pages(opened));
			});
		}

		private JSONObject pages(Document opened) {
			return new JSONObject(java.util.Collections.singletonMap("pages", opened.sizes.length));
		}

		/** 描いている途中の処理が終わってから閉じる。 */
		private void release(Document old) {
			try {
				worker.execute(old.renderer::close);
			} catch (java.util.concurrent.RejectedExecutionException closed) {
				// 画面が閉じた。OS がファイルと一緒に片付ける。
			}
		}

		private void clear() {
			list.setAdapter(null);
			images.evictAll();

			if (document != null) {
				release(document);
				document = null;
			}
		}

		/** 範囲の外の指定は、端のページにする。 */
		private void go() {
			if (document != null && document.sizes.length > 0) {
				shown = Math.min(Math.max(given, 1), document.sizes.length);
				list.setSelection(shown - 1);
			}
		}

		/** ページの、画面での幅。 */
		private int width(int at) {
			float density = activity.getResources().getDisplayMetrics().density;

			return scale == 0 ? Math.max(across.getWidth(), 1)
					: Math.max((int) Math.round(document.sizes[at][0] * scale * density), 1);
		}

		/** 倍率か枠が変わったら、同じページを見せたまま並べ直す。 */
		private void relayout() {
			if (document == null) {
				return;
			}

			int widest = across.getWidth();

			for (int at = 0; at < document.sizes.length; at++) {
				widest = Math.max(widest, width(at));
			}

			listWidth = widest;
			list.setLayoutParams(new HorizontalScrollView.LayoutParams(
					widest, ViewGroup.LayoutParams.MATCH_PARENT));
			images.evictAll();
			generationOfImages++;

			if (list.getAdapter() != null) {
				// 行の変化だけを伝えると、続けて指定したページに移らないことがあるので、作り直す。
				list.setAdapter(new Rows());
				list.setSelection(shown - 1);
			}
		}

		/** 並べ直す前に頼んだ画像を捨てるための番号。 */
		private int generationOfImages;

		@Override
		void close() {
			generation++;
			clear();
		}

		/** ページの行。 */
		private final class Rows extends BaseAdapter {
			@Override
			public int getCount() {
				return document == null ? 0 : document.sizes.length;
			}

			@Override
			public Object getItem(int at) {
				return at;
			}

			@Override
			public long getItemId(int at) {
				return at;
			}

			@Override
			public View getView(int at, View old, ViewGroup parent) {
				ImageView row = old == null ? new ImageView(activity) : (ImageView) old;
				int width = width(at);
				int height = Math.max((int) Math.round(
						(double) width * document.sizes[at][1] / document.sizes[at][0]), 1);
				int side = Math.max((listWidth - width) / 2, 0);
				Bitmap image = images.get(at);

				row.setLayoutParams(new AbsListView.LayoutParams(listWidth, height));
				row.setPadding(side, 0, side, 0);
				row.setScaleType(ImageView.ScaleType.FIT_XY);
				row.setContentDescription((at + 1) + " / " + getCount());
				row.setTag(at);
				row.setImageBitmap(image);

				if (image == null) {
					draw(row, at, width, height);
				}

				return row;
			}
		}

		/** 別のスレッドでページを画像にし、まだ同じ行なら見せる。 */
		private void draw(ImageView row, int at, int width, int height) {
			Document from = document;
			int current = generationOfImages;
			double fit = Math.min(1, Math.sqrt((double) MAX_PIXELS / ((double) width * height)));
			int wide = Math.max((int) (width * fit), 1);
			int high = Math.max((int) (height * fit), 1);

			worker.execute(() -> {
				Bitmap image;

				try (PdfRenderer.Page page = from.renderer.openPage(at)) {
					image = Bitmap.createBitmap(wide, high, Bitmap.Config.ARGB_8888);
					image.eraseColor(Color.WHITE);
					page.render(image, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
				} catch (RuntimeException | OutOfMemoryError broken) {
					// 描けないページは空のまま残し、ほかのページは見せる。
					return;
				}

				handler.post(() -> {
					if (document == from && current == generationOfImages) {
						images.put(at, image);

						if (Integer.valueOf(at).equals(row.getTag())) {
							row.setImageBitmap(image);
						}
					}
				});
			});
		}
	}
}
