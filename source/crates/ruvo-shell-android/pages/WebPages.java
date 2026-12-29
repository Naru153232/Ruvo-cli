/**
 * Web のページ (WebView) を、画面に重ねる部品にする。ruvo/web-view の WebView が使う。
 *
 * ページは信用しない。開く行き先はここでも調べ、ページから届く値は文字列のまま TS に渡す。
 */
package dev.ruvo.shell;

import android.app.Activity;
import android.graphics.Bitmap;
import android.net.Uri;
import android.net.http.SslError;
import android.os.Handler;
import android.view.View;
import android.view.ViewGroup;
import android.webkit.JavascriptInterface;
import android.webkit.JsPromptResult;
import android.webkit.JsResult;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.SslErrorHandler;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.ByteArrayInputStream;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.function.Consumer;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** 表示中のページと、その操作。 */
final class WebPages extends PageOverlays {
	/** TS の返事を待つ長さ。 */
	private static final int ASK_MS = 10_000;
	/** ページに見せる受け口の名前。ページは `window.ruvo` を使う。 */
	private static final String HOST = "__ruvoHost";
	/** HTML の先頭の文書型。この後に受け口の用意を入れても、表示の規則が変わらない。 */
	private static final Pattern DOCTYPE =
			Pattern.compile("\\A\\s*<!doctype[^>]*>", Pattern.CASE_INSENSITIVE);
	/** ページの中の枠で開ける種類。ほかのアプリを開く URL とファイルを断る。 */
	private static final List<String> FRAME_SCHEMES =
			Arrays.asList("https", "http", "about", "data", "blob");

	/** TS が付けた番号ごとの表示。 */
	private final Map<Integer, Web> views = new HashMap<>();

	WebPages(RuvoView view, Activity activity, Handler handler) {
		super(view, activity, handler, "webView");
	}

	@Override
	Page create() {
		return new Web();
	}

	@Override
	void call(long token, String method, JSONObject args) {
		Web page = views.get(args.optInt("view"));

		if (page == null) {
			reply(token, UNAVAILABLE, "null");
			return;
		}

		switch (method) {
			case "goBack":
				page.web.goBack();
				break;
			case "goForward":
				page.web.goForward();
				break;
			case "reload":
				page.reload();
				break;
			case "stop":
				page.web.stopLoading();
				break;
			case "decide":
				page.decide(args.optInt("token"), args.optBoolean("allow"));
				break;
			case "evaluate":
				// ページの中でエラーになると、Android は理由を分けずに null を返す。
				page.web.evaluateJavascript(args.optString("code"),
						(value) -> reply(token, OK, value == null ? "null" : value));
				return;
			default:
				reply(token, INVALID, "null");
				return;
		}

		reply(token, OK, "null");
	}

	/** 場所を持たないページは、空の文字列にそろえる。 */
	private static String address(String url) {
		return url == null || url.startsWith("about:") || url.startsWith("data:") ? "" : url;
	}

	/** ページの `location.origin` と同じ形の場所。場所を持たないページは `null`。 */
	private static String origin(String url) {
		Uri place = Uri.parse(address(url));
		String scheme = place.getScheme() == null ? "" : place.getScheme().toLowerCase(Locale.ROOT);

		if (place.getHost() == null || !(scheme.equals("https") || scheme.equals("http"))) {
			return "null";
		}

		int port = place.getPort();
		boolean standard = port < 0 || port == (scheme.equals("https") ? 443 : 80);

		return scheme + "://" + place.getHost().toLowerCase(Locale.ROOT) + (standard ? "" : ":" + port);
	}

	/** ページ一つと、その変化を TS に知らせる受け口。 */
	private final class Web extends Page {
		private WebView web = make();
		private int id;
		private String src;
		private String html;
		/** 最後に開いた中身。同じなら開き直さない。 */
		private String content;
		/** ここから下の三つは、通信のスレッドも読む。 */
		private volatile boolean allowHttp;
		private volatile List<String> hosts;
		private volatile boolean asks;
		/** 最後に知らせた場所。 */
		private String place = "";
		/** 今の移動が失敗したか。失敗した後にも届く、読み終えた通知を送らない。 */
		private boolean failed;
		/** 今のページだけが知る合言葉と、そのページの場所。ページの中の枠からの値を断るのに使う。 */
		private String secret = "";
		private String origin = "";
		/** アプリの HTML に書き込んだ合言葉。履歴で戻ったときに使い直す。 */
		private String htmlSecret = "";
		/** TS の返事を待っている移動。 */
		private final Map<Integer, Consumer<Boolean>> waiting = new HashMap<>();
		private int lastToken;

		private WebView make() {
			WebView made = new WebView(activity);
			WebSettings settings = made.getSettings();

			settings.setJavaScriptEnabled(true);
			settings.setDomStorageEnabled(true);
			settings.setAllowFileAccess(false);
			settings.setAllowContentAccess(false);
			settings.setGeolocationEnabled(false);
			settings.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
			made.addJavascriptInterface(new Receiver(), HOST);
			made.setWebViewClient(new Client());
			made.setWebChromeClient(new Chrome());
			return made;
		}

		@Override
		View widget() {
			return web;
		}

		@Override
		void update(JSONObject props, boolean allowHttp) {
			JSONArray names = props.optJSONArray("allowedHosts");
			boolean isNew = content == null;

			this.allowHttp = allowHttp;
			asks = props.optBoolean("asks");
			src = props.isNull("src") ? null : props.optString("src");
			html = props.optString("html");

			if (names == null) {
				hosts = null;
			} else {
				List<String> list = new ArrayList<>();

				for (int at = 0; at < names.length(); at++) {
					list.add(names.optString(at).toLowerCase(Locale.ROOT));
				}

				hosts = list;
			}

			if (isNew) {
				id = props.optInt("view");
				views.put(id, this);
				emit("ready", true);
			}

			String next = src == null ? "html:" + html : "src:" + src;

			if (!next.equals(content)) {
				content = next;
				open();
			}
		}

		/** 指定された中身を開く。アプリが決めた行き先なので、移れるホストの制限は掛けない。 */
		private void open() {
			failed = false;

			if (src == null) {
				htmlSecret = UUID.randomUUID().toString();
				secret = htmlSecret;
				origin = "null";
				// 場所を持たないページにして、アプリのファイルやほかのサイトの値に届かないようにする。
				web.loadDataWithBaseURL(null, prepared(html), "text/html", "utf-8", null);
			} else if (isOpenable(Uri.parse(src), allowHttp)) {
				web.loadUrl(src);
			} else {
				emit("error", "denied");
			}
		}

		void reload() {
			// 場所を持たないページと、一度も開けていないページは、初めの指定から開き直す。
			if (address(web.getUrl()).isEmpty()) {
				open();
			} else {
				failed = false;
				web.reload();
			}
		}

		/** ページに `window.ruvo.postMessage` を用意する処理。違う場所のページでは何もしない。 */
		private String bridge() {
			return "(() => { if (location.origin !== " + JSONObject.quote(origin)
					+ " || window.ruvo) { return; } const host = window." + HOST
					+ "; window.ruvo = { postMessage(value) { const text = JSON.stringify(value); "
					+ "host.post(" + JSONObject.quote(secret)
					+ ", text === undefined ? \"null\" : text); } }; })();";
		}

		/** HTML の最初の処理より先に受け口を用意する。 */
		private String prepared(String html) {
			Matcher type = DOCTYPE.matcher(html);
			int at = type.find() ? type.end() : 0;

			return html.substring(0, at) + "<script>" + bridge() + "</script>" + html.substring(at);
		}

		/** ページの値を受け取る。枠の中のページは合言葉を知らないので、送れない。 */
		private final class Receiver {
			/** WebView の別のスレッドから呼ばれる。 */
			@JavascriptInterface
			public void post(String given, String text) {
				handler.post(() -> {
					if (!secret.isEmpty() && secret.equals(given) && text != null) {
						send("message", "data", text, "origin", origin.equals("null") ? "" : origin);
					}
				});
			}
		}

		/** 名前と値を交互に並べて、イベントにする。 */
		private void send(String event, Object... pairs) {
			JSONObject value = new JSONObject();

			try {
				for (int at = 0; at < pairs.length; at += 2) {
					value.put((String) pairs[at], pairs[at + 1]);
				}
			} catch (JSONException impossible) {
				throw new IllegalStateException(impossible);
			}

			emit(event, value);
		}

		private String title() {
			return web.getTitle() == null ? "" : web.getTitle();
		}

		/** 場所、題名、戻れるかが変わったときだけ知らせる。 */
		private void changed() {
			String url = address(web.getUrl());
			// 題名のないページでは、Android は URL を題名として返す。
			String title = title();
			String latest = url + "\n" + title + "\n" + web.canGoBack() + web.canGoForward();

			if (!latest.equals(place)) {
				place = latest;
				send("navigate", "url", url, "title", title, "canGoBack", web.canGoBack(),
						"canGoForward", web.canGoForward());
			}
		}

		/** アプリが並べたホスト名に合うか。`*.` で始まるものは、その下の名前に合う。 */
		private boolean isListed(Uri url) {
			List<String> listed = hosts;
			String name = url.getHost() == null ? "" : url.getHost().toLowerCase(Locale.ROOT);

			if (listed == null) {
				return true;
			}

			for (String item : listed) {
				if (item.startsWith("*.") ? name.endsWith(item.substring(1)) : name.equals(item)) {
					return true;
				}
			}

			return false;
		}

		/** 移ってよいかを TS に聞く。返事がないまま時間が過ぎたら断る。UI スレッドで呼ぶ。 */
		private void ask(String url, Consumer<Boolean> done) {
			int token = ++lastToken;

			waiting.put(token, done);
			send("link", "token", token, "url", url);
			handler.postDelayed(() -> decide(token, false), ASK_MS);
		}

		/** 返事は一度だけ使う。 */
		void decide(int token, boolean allow) {
			Consumer<Boolean> done = waiting.remove(token);

			if (done != null) {
				done.accept(allow);
			}
		}

		@Override
		void close() {
			views.remove(id, this);

			for (Integer token : new ArrayList<>(waiting.keySet())) {
				decide(token, false);
			}

			web.stopLoading();
			web.destroy();
		}

		/** 移動の確認と、読み込みの進み具合。 */
		private final class Client extends WebViewClient {
			@Override
			public boolean shouldOverrideUrlLoading(WebView from, WebResourceRequest request) {
				Uri url = request.getUrl();

				if (!request.isForMainFrame()) {
					String scheme = url.getScheme() == null ? "" : url.getScheme();

					return !FRAME_SCHEMES.contains(scheme.toLowerCase(Locale.ROOT));
				}

				if (!isOpenable(url, allowHttp) || !isListed(url)) {
					return true;
				}

				if (!asks) {
					return false;
				}

				ask(url.toString(), (allow) -> {
					if (allow && from == web) {
						from.loadUrl(url.toString());
					}
				});
				return true;
			}

			/** フォームの送信は上の確認を通らないので、ここで確かめる。通信のスレッドで呼ばれる。 */
			@Override
			public WebResourceResponse shouldInterceptRequest(WebView from, WebResourceRequest request) {
				if (!request.isForMainFrame() || request.getMethod().equalsIgnoreCase("GET")) {
					return null;
				}

				Uri url = request.getUrl();
				boolean allowed = isOpenable(url, allowHttp) && isListed(url);

				if (allowed && asks) {
					CompletableFuture<Boolean> answer = new CompletableFuture<>();

					handler.post(() -> ask(url.toString(), answer::complete));

					try {
						allowed = answer.get(ASK_MS + 1000, TimeUnit.MILLISECONDS);
					} catch (InterruptedException | ExecutionException | TimeoutException late) {
						allowed = false;
					}
				}

				return allowed ? null : new WebResourceResponse("text/plain", "utf-8", 403,
						"Forbidden", new HashMap<>(), new ByteArrayInputStream(new byte[0]));
			}

			@Override
			public void onPageStarted(WebView from, String url, Bitmap icon) {
				failed = false;

				// アプリの HTML には、開くときに用意してある。
				if (address(url).isEmpty()) {
					secret = htmlSecret;
					origin = "null";
				} else {
					secret = UUID.randomUUID().toString();
					origin = origin(url);
					web.evaluateJavascript(bridge(), null);
				}

				send("loadStart", "url", address(url));
			}

			@Override
			public void onPageFinished(WebView from, String url) {
				changed();

				if (!failed) {
					// 始まりの通知が前のページで動いたときのために、もう一度用意する。
					web.evaluateJavascript(bridge(), null);
					send("load", "url", address(url), "title", title());
				}
			}

			@Override
			public void doUpdateVisitedHistory(WebView from, String url, boolean isReload) {
				changed();
			}

			@Override
			public void onReceivedError(
					WebView from, WebResourceRequest request, WebResourceError error) {
				if (request.isForMainFrame()) {
					fail(error.getErrorCode() == ERROR_TIMEOUT ? "timeout" : "io");
				}
			}

			/** 証明書が正しくない通信は、続けない。 */
			@Override
			public void onReceivedSslError(WebView from, SslErrorHandler handler, SslError error) {
				handler.cancel();

				if (error.getUrl() != null && error.getUrl().equals(from.getUrl())) {
					fail("io");
				}
			}

			/** ページの処理が落ちても、アプリは終わらせない。落ちた表示は使えないので作り直す。 */
			@Override
			public boolean onRenderProcessGone(WebView from, RenderProcessGoneDetail detail) {
				ViewGroup.LayoutParams size = from.getLayoutParams();

				clip.removeView(from);
				from.destroy();

				if (from == web) {
					web = make();
					web.setTranslationX(from.getTranslationX());
					web.setTranslationY(from.getTranslationY());
					clip.addView(web, size);
					secret = "";
					fail("io");
				}

				return true;
			}
		}

		private void fail(String code) {
			if (!failed) {
				failed = true;
				emit("error", code);
			}
		}

		/** 題名の変化。ページが開く確認の画面は出さない。 */
		private final class Chrome extends WebChromeClient {
			@Override
			public void onReceivedTitle(WebView from, String title) {
				changed();
			}

			@Override
			public boolean onJsAlert(WebView from, String url, String message, JsResult result) {
				result.cancel();
				return true;
			}

			@Override
			public boolean onJsConfirm(WebView from, String url, String message, JsResult result) {
				result.cancel();
				return true;
			}

			@Override
			public boolean onJsPrompt(WebView from, String url, String message, String initial,
					JsPromptResult result) {
				result.cancel();
				return true;
			}

			@Override
			public boolean onJsBeforeUnload(
					WebView from, String url, String message, JsResult result) {
				result.confirm();
				return true;
			}
		}
	}
}
