/** AndroidKeyStore の鍵で暗号化した値を、バックアップに含まれないアプリ専用領域に置く。 */
package dev.ruvo.shell;

import android.content.Context;
import android.os.Handler;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.security.MessageDigest;
import java.util.HashSet;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

import javax.crypto.AEADBadTagException;
import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/** 機密情報の保存を使うアプリと開発ホストだけがコンパイルする。 */
final class SecretStore implements RuvoView.Service {
	private static final String ALIAS = "ruvo.secrets";
	private static final String KEYSTORE = "AndroidKeyStore";
	private static final String CIPHER = "AES/GCM/NoPadding";
	private static final int TAG_BITS = 128;

	private final RuvoView view;
	private final Context context;
	private final Handler handler;
	/** 依頼した順に一件ずつ処理し、UI スレッドを待たせない。 */
	private final ExecutorService worker = Executors.newSingleThreadExecutor();
	private final Set<Long> pending = new HashSet<>();

	/** 結果を返す画面と、OS の呼び出しに使う値を受け取る。 */
	SecretStore(RuvoView view, Context context, Handler handler) {
		this.view = view;
		this.context = context.getApplicationContext();
		this.handler = handler;
	}

	/** 鍵の保管場所は、対応するすべての端末にある。 */
	@Override
	public boolean available() {
		return true;
	}

	/** 保存先を分けられない依頼は受け付けない。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (request.optString("scope").isEmpty()) {
			return false;
		}

		pending.add(token);
		worker.execute(() -> run(token, request));
		return true;
	}

	/** 結果を受け取らないようにする。始めた保存や削除は取り消せない。 */
	@Override
	public void cancel(long token) {
		pending.remove(token);
	}

	/** 受け付けた保存を終えてから、スレッドを止める。 */
	@Override
	public void close() {
		pending.clear();
		worker.shutdown();
	}

	/** 一件を処理し、結果を UI スレッドに戻す。値や鍵の名前は記録しない。 */
	private void run(long token, JSONObject request) {
		int code = RuvoView.Service.OK;
		int kind = RuvoView.Service.DONE;
		byte[] value = null;

		try {
			String key = request.getString("key");
			File file = file(request.getString("scope"), key);

			switch (request.getString("op")) {
				case "get":
					kind = RuvoView.Service.SECRET;
					value = file.exists() ? decrypt(file, key) : null;
					break;
				case "set":
					encrypt(file, key, request.getString("value"));
					break;
				default:
					Files.deleteIfExists(file.toPath());
			}
		} catch (AEADBadTagException broken) {
			code = RuvoView.Service.CORRUPT;
		} catch (IOException | GeneralSecurityException | JSONException | RuntimeException failure) {
			code = RuvoView.Service.IO;
		}

		int result = code;
		int answered = kind;
		byte[] content = value;

		handler.post(() -> {
			if (pending.remove(token)) {
				view.serviceResult(token, result, answered, 0, null, content);
			}
		});
	}

	/** 保存先と名前から、パスの区切りを含まないファイル名を作る。 */
	private File file(String scope, String key) throws GeneralSecurityException {
		byte[] digest = MessageDigest.getInstance("SHA-256")
				.digest(scope.getBytes(StandardCharsets.UTF_8));
		File root = new File(context.getNoBackupFilesDir(), "ruvo-secrets");

		return new File(new File(root, hex(digest)), hex(key.getBytes(StandardCharsets.UTF_8)));
	}

	/** 小文字の16進数にする。 */
	private static String hex(byte[] bytes) {
		StringBuilder text = new StringBuilder(bytes.length * 2);

		for (byte item : bytes) {
			text.append(Character.forDigit((item >> 4) & 0xf, 16));
			text.append(Character.forDigit(item & 0xf, 16));
		}

		return text.toString();
	}

	/** 端末の外に出ない鍵を返す。なければ作る。 */
	private static SecretKey secretKey() throws GeneralSecurityException, IOException {
		KeyStore store = KeyStore.getInstance(KEYSTORE);

		store.load(null);

		if (store.getKey(ALIAS, null) instanceof SecretKey) {
			return (SecretKey) store.getKey(ALIAS, null);
		}

		KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE);

		generator.init(new KeyGenParameterSpec.Builder(
				ALIAS, KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
				.setBlockModes(KeyProperties.BLOCK_MODE_GCM)
				.setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
				.setKeySize(256)
				.build());
		return generator.generateKey();
	}

	/** 初期化ベクトルの長さ、初期化ベクトル、暗号文の順に書き、一度に差し替える。 */
	private static void encrypt(File file, String key, String value)
			throws GeneralSecurityException, IOException {
		Cipher cipher = Cipher.getInstance(CIPHER);

		cipher.init(Cipher.ENCRYPT_MODE, secretKey());
		// 名前を認証の対象にし、別の名前のファイルと入れ替えても読めないようにする。
		cipher.updateAAD(key.getBytes(StandardCharsets.UTF_8));
		byte[] sealed = cipher.doFinal(value.getBytes(StandardCharsets.UTF_8));
		byte[] iv = cipher.getIV();
		File folder = file.getParentFile();

		if (folder == null || (!folder.isDirectory() && !folder.mkdirs())) {
			throw new IOException();
		}

		File next = new File(folder, "next");

		try (RandomAccessFile output = new RandomAccessFile(next, "rw")) {
			output.setLength(0);
			output.write(iv.length);
			output.write(iv);
			output.write(sealed);
			output.getFD().sync();
		}

		Files.move(next.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE);
	}

	/** 書いた形式を読み戻す。壊れていれば AEADBadTagException になる。 */
	private static byte[] decrypt(File file, String key)
			throws GeneralSecurityException, IOException {
		byte[] data = Files.readAllBytes(file.toPath());
		int length = data.length > 0 ? data[0] & 0xff : 0;

		if (length == 0 || data.length <= 1 + length) {
			throw new AEADBadTagException();
		}

		Cipher cipher = Cipher.getInstance(CIPHER);

		cipher.init(Cipher.DECRYPT_MODE, secretKey(), new GCMParameterSpec(TAG_BITS, data, 1, length));
		cipher.updateAAD(key.getBytes(StandardCharsets.UTF_8));
		return cipher.doFinal(data, 1 + length, data.length - 1 - length);
	}
}
