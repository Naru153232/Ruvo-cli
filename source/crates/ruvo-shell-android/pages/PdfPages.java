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
import java.net.MalformedURLException;
import java.net.URL;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.RejectedExecutionException;
import org.json.JSONObject;

/** 表示中の PDF と、TS から預かった中身。 */
final class PdfPages extends PageOverlays {
	/** 一ページの画像の画素数の上限。大きく見せるときは、これより粗く描いて引き伸ばす。 */
	private static final int MAX_PIXELS = 8 * 1024 * 1024;
	/** 画像を覚えておく量。 */
	private static final int CACHE_BYTES = 64 * 1024 * 1024;

	/** 開いた PDF。開く、描く、閉じる処理は同じ作業スレッドで行う。 */
	private static final class Document {
		final PdfRenderer renderer;
		/** ページの幅と高さ。72 分の 1 インチが 1。 */
		final int[][] sizes;

		/** 保存するときだけ load がない。表示の準備では、各ページを開く前に中止を調べる。 */
		Document(File file, PdfJobs.Load load) throws IOException {
			ParcelFileDescriptor source =
					ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);

			try {
				renderer = new PdfRenderer(source);
			} catch (IOException | RuntimeException broken) {
				source.close();
				throw broken;
			}

			try {
				sizes = new int[renderer.getPageCount()][];

				for (int at = 0; at < sizes.length; at++) {
					if (load != null) {
						load.check();
					}

					try (PdfRenderer.Page page = renderer.openPage(at)) {
						sizes[at] = new int[] {
							Math.max(page.getWidth(), 1), Math.max(page.getHeight(), 1),
						};
					}
				}
			} catch (IOException | RuntimeException broken) {
				renderer.close();
				throw broken;
			}
		}
	}

	private final PdfJobs jobs = new PdfJobs();
	/** 預かった中身のファイル。 */
	private final Map<Integer, File> documents = new HashMap<>();
	private final File folder;
	private final CountDownLatch prepared = new CountDownLatch(1);

	/** 作業場所を準備し、前の起動で残った文書を消す。 */
	PdfPages(RuvoView view, Activity activity, Handler handler) {
		super(view, activity, handler, "pdf");
		folder = new File(activity.getCacheDir(), "ruvo-pdf");
		// 前の起動が途中で終わったときの残りを消す。
		jobs.worker.execute(() -> {
			try {
				File[] left = folder.listFiles();

				for (File file : left == null ? new File[0] : left) {
					PdfJobs.discard(file);
				}

				folder.mkdirs();
			} finally {
				prepared.countDown();
			}
		});
	}

	@Override
	Page create() {
		return new Pdf();
	}

	/** TS から受け取った文書の保存と解放を、渡された順番で実行する。 */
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

				jobs.worker.execute(() -> {
					if (jobs.worker.isShutdown()) {
						return;
					}

					File file = store(text);

					if (!handler.post(() -> stored(token, id, file))) {
						PdfJobs.discard(file);
					}
				});
				break;
			case "release":
				// 先に頼まれた保存が終わってから消す。
				jobs.worker.execute(() -> handler.post(() -> PdfJobs.discard(documents.remove(id))));
				reply(token, OK, "null");
				break;
			default:
				reply(token, INVALID, "null");
		}
	}

	/** 保存中に画面が閉じていたら、新しいファイルもこの場で消す。 */
	private void stored(long token, int id, File file) {
		if (jobs.worker.isShutdown()) {
			PdfJobs.discard(file);
			return;
		}

		if (file != null) {
			PdfJobs.discard(documents.put(id, file));
		}

		reply(token, file == null ? CORRUPT : OK, "null");
	}

	/** 中身をファイルに書き、PDF として読めるかを確かめる。読めなければ null。 */
	private File store(String text) {
		File file = null;

		try {
			file = File.createTempFile("document", ".pdf", folder);

			try (FileOutputStream out = new FileOutputStream(file)) {
				out.write(Base64.decode(text, Base64.DEFAULT));
			}

			new Document(file, null).renderer.close();
			return file;
		} catch (IOException | RuntimeException broken) {
			PdfJobs.discard(file);
			return null;
		}
	}

	/** 各表示の仕事を取り消してから、保管中の文書と待ち行列を手放す。 */
	@Override
	public void close() {
		super.close();

		for (File file : documents.values()) {
			PdfJobs.discard(file);
		}

		documents.clear();
		jobs.close();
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
		/** 表示中の文書と各行に結び付いた仕事。 */
		private PdfJobs.Load load;
		private final PdfJobs.Rows<ImageView> pending = jobs.new Rows<>();
		/** 最後に TS が指定したページ。変わったときだけ移る。 */
		private int given = 1;
		/** 今見えていて、TS に知らせたページ。 */
		private int shown = 1;
		/** 倍率。0 なら幅に合わせる。 */
		private double scale;
		/** 並べたときの、横に広いページの幅。 */
		private int listWidth;

		/** ページ表示を組み立て、画面から離れた行の後始末を登録する。 */
		Pdf() {
			int gap = Math.round(8 * activity.getResources().getDisplayMetrics().density);

			list.setDivider(null);
			list.setDividerHeight(gap);
			list.setSelector(new android.graphics.drawable.ColorDrawable(Color.TRANSPARENT));
			list.setFocusable(false);
			list.setRecyclerListener(view -> {
				ImageView row = (ImageView) view;

				pending.cancel(row);
				row.setImageBitmap(null);
			});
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

		/** 文書、ページ、倍率のうち変わったものだけを反映する。 */
		@Override
		void update(JSONObject props, boolean allowHttp) {
			String url = props.isNull("url") ? null : props.optString("url");
			int stored = props.optInt("document");
			String next = url == null ? "#" + stored : url;
			int page = props.optInt("page", 1);
			double latest = props.isNull("scale") ? 0 : props.optDouble("scale", 0);

			if (!next.equals(source)) {
				source = next;
				scale = latest;
				given = page;
				open(url, documents.get(stored), allowHttp);
				return;
			}

			if (latest != scale) {
				scale = latest;
				relayout();
			}

			if (given != page) {
				given = page;

				// アプリが onPageChange の値を戻しただけなら、動かさない。
				if (given != shown) {
					go();
				}
			}
		}

		/** 前の PDF を閉じ、新しいものを読む。 */
		private void open(String url, File stored, boolean allowHttp) {
			clear();

			PdfJobs.Load current = jobs.new Load();

			load = current;

			if (url != null) {
				current.start(() -> download(url, allowHttp, current));
			} else if (stored != null) {
				jobs.worker.execute(() -> read(stored, current));
			}
		}

		/** 受信後、まだ使う文書だけを PDF のスレッドに渡す。中止の時点にかかわらずファイルを消す。 */
		private void download(String url, boolean allowHttp, PdfJobs.Load current) {
			File file;

			try {
				// 前の起動の掃除で、今受け取ったファイルを消さないようにする。
				prepared.await();
				file = current.fetch(new URL(url), folder,
						next -> isOpenable(Uri.parse(next.toString()), allowHttp));
			} catch (InterruptedException stopped) {
				Thread.currentThread().interrupt();
				return;
			} catch (MalformedURLException broken) {
				fail(current, "io");
				return;
			} catch (PdfJobs.Failure failure) {
				fail(current, failure.code);
				return;
			}

			if (current.cancelled()) {
				PdfJobs.discard(file);
				return;
			}

			try {
				jobs.worker.execute(() -> {
					try {
						read(file, current);
					} finally {
						// 開いた後は名前を消しても読み続けられる。
						PdfJobs.discard(file);
					}
				});
			} catch (RejectedExecutionException closed) {
				PdfJobs.discard(file);
			}
		}

		/** 今の読み込みの失敗だけを送る。 */
		private void fail(PdfJobs.Load current, String code) {
			if (current.cancelled()) {
				return;
			}

			handler.post(() -> {
				if (!current.cancelled()) {
					emit("error", code);
				}
			});
		}

		/** PDF の処理のスレッドで開き、UI スレッドで見せる。 */
		private void read(File file, PdfJobs.Load current) {
			if (current.cancelled()) {
				return;
			}

			Document opened;

			try {
				opened = new Document(file, current);
			} catch (IOException | RuntimeException broken) {
				fail(current, "corrupt");
				return;
			}

			if (current.cancelled() || !handler.post(() -> show(opened, current))) {
				opened.renderer.close();
			}
		}

		/** UI に届く間に別の文書へ移っていたら、表示せずに閉じる。 */
		private void show(Document opened, PdfJobs.Load current) {
			if (current.cancelled()) {
				release(opened);
				return;
			}

			document = opened;
			relayout();
			list.setAdapter(new Rows());
			go();
			emit("load", pages(opened));
		}

		/** 読み込みの完了時に通知するページ数を作る。 */
		private JSONObject pages(Document opened) {
			return new JSONObject(java.util.Collections.singletonMap("pages", opened.sizes.length));
		}

		/** 描いている途中の処理が終わってから閉じる。 */
		private void release(Document old) {
			try {
				jobs.worker.execute(old.renderer::close);
			} catch (RejectedExecutionException closed) {
				// 終了後に届くのは描画に渡す前の文書だけなので、この場で閉じられる。
				old.renderer.close();
			}
		}

		/** 文書の差し替えと表示の破棄で、取得中、描画中、表示中の順に手放す。 */
		private void clear() {
			if (load != null) {
				load.cancel();
				load = null;
			}

			pending.clear();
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
			pending.clear();
			images.evictAll();

			if (list.getAdapter() != null) {
				// 行の変化だけを伝えると、続けて指定したページに移らないことがあるので、作り直す。
				list.setAdapter(new Rows());
				list.setSelection(shown - 1);
			}
		}

		/** 取得と描画を止め、文書を閉じる。 */
		@Override
		void close() {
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

			/** 行を再利用したら、前のページに対する描画を残さない。 */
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
				row.setImageBitmap(image);

				if (image == null) {
					draw(row, at, width, height);
				} else {
					pending.cancel(row);
				}

				return row;
			}
		}

		/** 別のスレッドでページを画像にし、まだ同じ行なら見せる。 */
		private void draw(ImageView row, int at, int width, int height) {
			Document from = document;
			double fit = Math.min(1, Math.sqrt((double) MAX_PIXELS / ((double) width * height)));
			int wide = Math.max((int) (width * fit), 1);
			int high = Math.max((int) (height * fit), 1);

			pending.draw(row, job -> {
				Bitmap image = render(job, from, at, wide, high);

				if (job.cancelled() || !handler.post(() -> {
					if (!pending.finish(row, job)) {
						recycle(image);
					} else if (image != null) {
						images.put(at, image);
						row.setImageBitmap(image);
					}
				})) {
					recycle(image);
				}
			});
		}
	}

	/** ページを開く間にも行が入れ替わる。大きな画像を確保する直前にも中止を調べる。 */
	private static Bitmap render(PdfJobs.Draw job, Document from, int at, int wide, int high) {
		Bitmap image = null;

		try (PdfRenderer.Page page = from.renderer.openPage(at)) {
			if (job.cancelled()) {
				return null;
			}

			image = Bitmap.createBitmap(wide, high, Bitmap.Config.ARGB_8888);
			image.eraseColor(Color.WHITE);

			if (!job.cancelled()) {
				page.render(image, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY);
			}

			return image;
		} catch (RuntimeException | OutOfMemoryError broken) {
			// 描けないページは空のまま残し、ほかのページは見せる。
			recycle(image);
			return null;
		}
	}

	/** 画面にもキャッシュにも渡していない画像に限り、画素を直ちに手放す。 */
	private static void recycle(Bitmap image) {
		if (image != null) {
			image.recycle();
		}
	}
}
