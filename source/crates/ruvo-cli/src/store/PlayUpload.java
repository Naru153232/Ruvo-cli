// AAB を Google Play Developer API でトラックに送る。`java PlayUpload.java` で動かす。
// 引数: サービスアカウントの JSON、パッケージ名、AAB、トラック名。

import java.net.URI;
import java.net.URLEncoder;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyFactory;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.spec.PKCS8EncodedKeySpec;
import java.util.Base64;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

public class PlayUpload {
	static final String API = "https://androidpublisher.googleapis.com/androidpublisher/v3/applications/";
	static final String UPLOAD = "https://androidpublisher.googleapis.com/upload/androidpublisher/v3/applications/";
	static final HttpClient HTTP = HttpClient.newHttpClient();
	static String token;

	// JSON の文字列か数値を、名前で取り出す。
	static String field(String json, String name) {
		Matcher match = Pattern.compile("\"" + name + "\"\\s*:\\s*(?:\"((?:\\\\.|[^\"\\\\])*)\"|(\\d+))").matcher(json);

		if (!match.find()) {
			throw new IllegalStateException("Missing " + name + " in the response: " + json);
		}

		if (match.group(2) != null) {
			return match.group(2);
		}

		return match.group(1).replace("\\n", "\n").replace("\\/", "/").replace("\\u003d", "=").replace("\\\"", "\"");
	}

	static String base64(byte[] bytes) {
		return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes);
	}

	// サービスアカウントの秘密鍵で署名した JWT を、アクセストークンに換える。
	static String accessToken(String account) throws Exception {
		String pem = field(account, "private_key").replaceAll("-----[A-Z ]+-----", "").replaceAll("\\s", "");
		PrivateKey key = KeyFactory.getInstance("RSA")
			.generatePrivate(new PKCS8EncodedKeySpec(Base64.getDecoder().decode(pem)));
		long now = System.currentTimeMillis() / 1000;
		String audience = "https://oauth2.googleapis.com/token";
		String claims = "{\"iss\":\"" + field(account, "client_email")
			+ "\",\"scope\":\"https://www.googleapis.com/auth/androidpublisher\",\"aud\":\"" + audience
			+ "\",\"iat\":" + now + ",\"exp\":" + (now + 3600) + "}";
		String unsigned = base64("{\"alg\":\"RS256\",\"typ\":\"JWT\"}".getBytes(StandardCharsets.UTF_8)) + "."
			+ base64(claims.getBytes(StandardCharsets.UTF_8));
		Signature signature = Signature.getInstance("SHA256withRSA");

		signature.initSign(key);
		signature.update(unsigned.getBytes(StandardCharsets.UTF_8));
		String body = "grant_type=" + URLEncoder.encode("urn:ietf:params:oauth:grant-type:jwt-bearer", "UTF-8")
			+ "&assertion=" + unsigned + "." + base64(signature.sign());

		return field(send(HttpRequest.newBuilder(URI.create(audience))
			.header("Content-Type", "application/x-www-form-urlencoded")
			.POST(HttpRequest.BodyPublishers.ofString(body))), "access_token");
	}

	static String send(HttpRequest.Builder request) throws Exception {
		if (token != null) {
			request.header("Authorization", "Bearer " + token);
		}

		HttpResponse<String> response = HTTP.send(request.build(), HttpResponse.BodyHandlers.ofString());

		if (response.statusCode() / 100 != 2) {
			throw new IllegalStateException("HTTP " + response.statusCode() + ": " + response.body());
		}

		return response.body();
	}

	// 1 回の編集で、AAB を送り、トラックに置いて確定する。
	static void release(String app, Path aab, String track, String status, String query) throws Exception {
		String edit = field(send(HttpRequest.newBuilder(URI.create(API + app + "/edits"))
			.POST(HttpRequest.BodyPublishers.noBody())), "id");
		String version = field(send(HttpRequest
			.newBuilder(URI.create(UPLOAD + app + "/edits/" + edit + "/bundles?uploadType=media"))
			.header("Content-Type", "application/octet-stream")
			.POST(HttpRequest.BodyPublishers.ofFile(aab))), "versionCode");
		String body = "{\"releases\":[{\"versionCodes\":[\"" + version + "\"],\"status\":\"" + status + "\"}]}";

		send(HttpRequest.newBuilder(URI.create(API + app + "/edits/" + edit + "/tracks/" + track))
			.header("Content-Type", "application/json")
			.PUT(HttpRequest.BodyPublishers.ofString(body)));
		send(HttpRequest.newBuilder(URI.create(API + app + "/edits/" + edit + ":commit" + query))
			.POST(HttpRequest.BodyPublishers.noBody()));
		System.out.println("Uploaded version code " + version + " to the " + track + " track (" + status + ")");
	}

	public static void main(String[] args) {
		try {
			token = accessToken(Files.readString(Path.of(args[0])));
			Path aab = Path.of(args[2]);
			String status = "completed";
			String query = "";

			// 公開前のアプリは下書きだけ、審査中の変更があるアプリは送信の指定が必要になる。
			for (int attempt = 0; ; attempt++) {
				try {
					release(args[1], aab, args[3], status, query);
					return;
				} catch (IllegalStateException error) {
					String message = String.valueOf(error.getMessage());

					if (attempt < 2 && status.equals("completed") && message.contains("draft")) {
						status = "draft";
					} else if (attempt < 2 && query.isEmpty() && message.contains("changesNotSentForReview")) {
						query = "?changesNotSentForReview=true";
					} else {
						throw error;
					}
				}
			}
		} catch (Exception error) {
			System.err.println(error.getMessage());
			System.exit(1);
		}
	}
}
