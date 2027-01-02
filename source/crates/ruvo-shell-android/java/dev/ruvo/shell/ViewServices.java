// 配布時に選んだ窓口を生成し、依頼、画面の応答、取り消し、破棄を対応する窓口へ渡す。
package dev.ruvo.shell;

import android.app.Activity;
import android.content.Intent;
import android.os.Handler;
import dev.ruvo.shell.RuvoView.Service;
import java.util.function.BooleanSupplier;

/** 窓口の番号は Rust の bridge/service.rs と合わせる。省いた機能は null のままにする。 */
final class ViewServices {
	private final Handler handler;
	private final BooleanSupplier finished;
	/** 通信、機密情報、生体認証、共有の順。使わないものは null。 */
	private final Service[] services;
	/** センサーと端末の状態。使わないアプリでは null。 */
	private final Service device;
	/** 写真の選択と保存。使わないアプリでは null。 */
	private final Service photos;
	/** バックグラウンドの予約。使わないアプリでは null。 */
	private final Service background;
	/** 連絡先とカレンダー。使わないアプリでは null。 */
	private final Service contacts;
	private final Service calendar;
	/** Web のページと PDF の表示。使わない配布版では空。 */
	private final Service[] pages;

	/** 具象クラスは生成された DeviceFeatures だけが参照する。 */
	ViewServices(RuvoView view, Activity context, Handler handler, BooleanSupplier finished) {
		this.handler = handler;
		this.finished = finished;
		services = new Service[] {
			DeviceFeatures.network(view, context, handler),
			DeviceFeatures.secrets(view, context, handler),
			DeviceFeatures.biometrics(view, context, handler),
			DeviceFeatures.share(view, context, handler),
			DeviceFeatures.picker(view, context, handler),
			DeviceFeatures.clipboardData(view, context, handler),
			DeviceFeatures.appNative(view, context, handler),
		};
		device = DeviceFeatures.device(view, context, handler);
		photos = DeviceFeatures.photos(view, context, handler);
		background = DeviceFeatures.background(view, context, handler);
		contacts = DeviceFeatures.contacts(view, context, handler);
		calendar = DeviceFeatures.calendar(view, context, handler);
		pages = java.util.stream.Stream.of(
				DeviceFeatures.webView(view, context, handler),
				DeviceFeatures.pdf(view, context, handler))
				.filter(java.util.Objects::nonNull).toArray(Service[]::new);
	}

	/** センサーの通知は背面に回ったら停止する。 */
	void setHidden(boolean hidden) {
		if (device != null) {
			device.setHidden(hidden);
		}
	}

	/** 連絡先とカレンダーに許可画面の結果を伝える。 */
	boolean permissionResult(int code) {
		return (contacts != null && contacts.permissionResult(code))
				|| (calendar != null && calendar.permissionResult(code));
	}

	/** 常駐処理から順に、画面が持つすべての窓口を閉じる。 */
	void close() {
		close(photos);
		close(device);
		close(background);
		close(contacts);
		close(calendar);

		for (Service page : pages) {
			page.close();
		}

		for (Service service : services) {
			close(service);
		}
	}

	/** 選択されていない機能の窓口は作られていない。 */
	private static void close(Service service) {
		if (service != null) {
			service.close();
		}
	}

	/** 使える窓口の番号をビットで返す。 */
	int serviceSupport() {
		int flags = 0;

		for (int index = 0; index < services.length; index++) {
			if (services[index] != null && !finished.getAsBoolean() && services[index].available()) {
				flags |= 1 << index;
			}
		}

		return flags;
	}

	/** アプリで定義した名前と、組み込んだサービスの名前を合わせて返す。 */
	String nativeModules() {
		if (finished.getAsBoolean()) {
			return "[]";
		}

		Service code = services[services.length - 1];
		String names = code == null ? "[]" : code.modules();
		java.util.List<String> own = new java.util.ArrayList<>();

		if (device != null) {
			own.add("\"motion\",\"system\"");
		}

		if (background != null && background.available()) {
			own.add("\"background\"");
		}

		if (photos != null) {
			own.add("\"photos\"");
		}

		if (contacts != null) {
			own.add("\"contacts\"");
		}

		if (calendar != null) {
			own.add("\"calendar\"");
		}

		for (Service page : pages) {
			own.add("\"" + page.modules() + "\"");
		}

		if (own.isEmpty()) {
			return names;
		}

		String list = String.join(",", own);

		return names.length() <= 2 ? "[" + list + "]" : "[" + list + "," + names.substring(1);
	}

	/** 種類ごとの窓口に渡す。内容は記録しない。 */
	boolean startService(int kind, long token, String request) {
		boolean own = kind == services.length - 1
				&& (device != null || background != null || photos != null
						|| contacts != null || calendar != null || pages.length > 0);

		if (finished.getAsBoolean() || kind < 0 || kind >= services.length
				|| (services[kind] == null && !own)) {
			return false;
		}

		try {
			org.json.JSONObject body = new org.json.JSONObject(request);
			Service selected = kind == services.length - 1
					? nativeService(body.optString("module")) : services[kind];

			return selected != null && selected.start(token, body);
		} catch (org.json.JSONException invalid) {
			return false;
		}
	}

	/** 端末やページの窓口を優先し、該当しなければアプリのネイティブコードに渡す。 */
	private Service nativeService(String module) {
		if (device != null && Service.ownsDevice(module)) {
			return device;
		}

		if (background != null && "background".equals(module)) {
			return background;
		}

		if (photos != null && "photos".equals(module)) {
			return photos;
		}

		if (contacts != null && "contacts".equals(module)) {
			return contacts;
		}

		if (calendar != null && "calendar".equals(module)) {
			return calendar;
		}

		for (Service page : pages) {
			if (page.modules().equals(module)) {
				return page;
			}
		}

		return services[services.length - 1];
	}

	/** 番号は全種類で重ならないので、すべての窓口に取り消しを伝える。 */
	void cancelService(long token) {
		if (photos != null) {
			photos.cancel(token);
		}

		if (contacts != null) {
			contacts.cancel(token);
		}

		if (calendar != null) {
			calendar.cancel(token);
		}

		for (Service page : pages) {
			page.cancel(token);
		}

		for (Service service : services) {
			if (service != null) {
				service.cancel(token);
			}
		}
	}

	/** 開いた画面の閉じた通知を、依頼した窓口に渡す。 */
	boolean serviceScreenClosed(int request, int result, Intent data) {
		if (photos != null && !finished.getAsBoolean() && photos.receive(request, result, data)) {
			return true;
		}

		if (contacts != null && !finished.getAsBoolean() && contacts.receive(request, result, data)) {
			return true;
		}

		for (Service service : services) {
			if (service != null && !finished.getAsBoolean() && service.receive(request, result, data)) {
				return true;
			}
		}

		return false;
	}

	/** ネイティブ部品の一覧を置き換える。View の変更は、Engine の処理が終わってから行う。 */
	void setNativeViews(String json) {
		Service code = services[services.length - 1];

		if (code != null || pages.length > 0) {
			handler.post(() -> {
				if (finished.getAsBoolean()) {
					return;
				}

				if (code != null) {
					code.views(json);
				}

				for (Service page : pages) {
					page.views(json);
				}
			});
		}
	}
}
