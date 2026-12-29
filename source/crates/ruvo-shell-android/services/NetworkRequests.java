/** https の通信を一件ずつ別のスレッドで行う。Cookie、キャッシュ、転送は使わない。 */
package dev.ruvo.shell;

import android.os.Handler;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.SocketTimeoutException;
import java.net.URL;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** 通信を使うアプリと開発ホストだけがコンパイルする。窓口の呼び出しは UI スレッドから行う。 */
final class NetworkRequests implements RuvoView.Service {
	/** OS 側の時間切れ。SDK が指定できる最長の 120 秒より長くし、先に SDK が中止する。 */
	private static final int LIMIT_MS = 130_000;
	/** src/ruvo-platform の HTTP_RESPONSE_BYTES と同じ値。 */
	private static final int MAX_BODY = 4 * 1024 * 1024;
	/** src/ruvo-platform の HTTP_IMAGE_BYTES、HTTP_RAW_BYTES と同じ値。 */
	private static final int MAX_LARGE = 8 * 1024 * 1024;

	private final RuvoView view;
	private final Handler handler;
	private final ExecutorService workers = Executors.newCachedThreadPool();
	/** 待っている依頼。値は、接続を始めるまで null。 */
	private final Map<Long, HttpURLConnection> pending = new HashMap<>();

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	NetworkRequests(RuvoView view, Handler handler) {
		this.view = view;
		this.handler = handler;
	}

	/** 接続はいつでも試せる。到達できるかは通信するまで分からない。 */
	@Override
	public boolean available() {
		return true;
	}

	/** 別のスレッドで通信を始める。 */
	@Override
	public boolean start(long token, JSONObject request) {
		pending.put(token, null);
		workers.execute(() -> run(token, request));
		return true;
	}

	/** 結果を受け取らないようにし、接続を閉じる。送信済みの内容は取り消せない。 */
	@Override
	public void cancel(long token) {
		HttpURLConnection connection = pending.remove(token);

		if (connection != null) {
			drop(connection);
		}
	}

	/** ソケットを閉じる処理は UI スレッドで行わない。停止後は専用のスレッドを使う。 */
	private void drop(HttpURLConnection connection) {
		if (workers.isShutdown()) {
			new Thread(connection::disconnect).start();
		} else {
			workers.execute(connection::disconnect);
		}
	}

	/** 画面の破棄に合わせて、残った通信を止める。 */
	@Override
	public void close() {
		for (Long token : pending.keySet().toArray(new Long[0])) {
			cancel(token);
		}

		workers.shutdown();
	}

	/** 一件を最後まで読み、結果を UI スレッドに戻す。失敗の詳しい文は渡さない。 */
	private void run(long token, JSONObject request) {
		HttpURLConnection connection = null;
		int code = RuvoView.Service.IO;
		int status = 0;
		String head = null;
		byte[] body = null;

		try {
			connection = open(request);
			HttpURLConnection opened = connection;

			handler.post(() -> {
				if (pending.containsKey(token)) {
					pending.put(token, opened);
				} else {
					drop(opened);
				}
			});
			send(connection, request);
			status = connection.getResponseCode();
			head = headers(connection);
			boolean large = request.optBoolean("image") || request.optBoolean("raw");

			body = read(connection, status, large ? MAX_LARGE : MAX_BODY);
			code = body == null ? RuvoView.Service.TOO_LARGE : RuvoView.Service.OK;
		} catch (SocketTimeoutException timeout) {
			code = RuvoView.Service.TIMEOUT;
		} catch (SecurityException denied) {
			code = RuvoView.Service.DENIED;
		} catch (IOException | JSONException | RuntimeException failure) {
			code = RuvoView.Service.IO;
		} finally {
			if (connection != null) {
				connection.disconnect();
			}
		}

		int result = code;
		int answered = status;
		String names = result == RuvoView.Service.OK ? head : null;
		byte[] content = result == RuvoView.Service.OK ? body : null;

		handler.post(() -> {
			if (pending.containsKey(token)) {
				pending.remove(token);
				int kind = request.optBoolean("image")
						? RuvoView.Service.IMAGE
						: RuvoView.Service.HTTP;

				view.serviceResult(token, result, kind, answered, names, content);
			}
		});
	}

	/** 端末に何も残さず、転送もたどらない接続を用意する。 */
	private static HttpURLConnection open(JSONObject request) throws IOException, JSONException {
		URL url = new URL(request.getString("url"));
		HttpURLConnection connection = (HttpURLConnection) url.openConnection();

		// 画像の取得はヘッダーを付けないので、転送をたどる。OS は https から http へは進まない。
		connection.setInstanceFollowRedirects(request.optBoolean("image"));
		connection.setUseCaches(false);
		connection.setConnectTimeout(LIMIT_MS);
		connection.setReadTimeout(LIMIT_MS);
		connection.setRequestMethod(request.getString("method"));
		JSONArray headers = request.getJSONArray("headers");

		for (int index = 0; index < headers.length(); index++) {
			JSONArray header = headers.getJSONArray(index);

			connection.setRequestProperty(header.getString(0), header.getString(1));
		}

		return connection;
	}

	/** 本文があれば送る。長さを決めて送り、OS が自動で送り直さないようにする。 */
	private static void send(HttpURLConnection connection, JSONObject request)
			throws IOException, JSONException {
		if (request.isNull("body")) {
			return;
		}

		byte[] bytes = Base64.decode(request.getString("body"), Base64.DEFAULT);

		connection.setDoOutput(true);
		connection.setFixedLengthStreamingMode(bytes.length);

		try (OutputStream output = connection.getOutputStream()) {
			output.write(bytes);
		}
	}

	/** ヘッダーを名前と値の組の JSON にする。状態の行と、OS が足した項目は除く。 */
	private static String headers(HttpURLConnection connection) {
		JSONArray pairs = new JSONArray();

		for (Map.Entry<String, List<String>> entry : connection.getHeaderFields().entrySet()) {
			String name = entry.getKey();

			if (name == null || name.startsWith("X-Android-")) {
				continue;
			}

			for (String value : entry.getValue()) {
				pairs.put(new JSONArray().put(name).put(value));
			}
		}

		return pairs.toString();
	}

	/** 上限まで読む。超えたら null を返し、残りは読まない。 */
	private static byte[] read(HttpURLConnection connection, int status, int limit)
			throws IOException {
		InputStream stream = status >= 400
				? connection.getErrorStream()
				: connection.getInputStream();

		if (stream == null) {
			return new byte[0];
		}

		try (InputStream input = stream) {
			ByteArrayOutputStream output = new ByteArrayOutputStream();
			byte[] buffer = new byte[16 * 1024];
			int count;

			while ((count = input.read(buffer)) >= 0) {
				if (output.size() + count > limit) {
					return null;
				}

				output.write(buffer, 0, count);
			}

			return output.toByteArray();
		}
	}
}
