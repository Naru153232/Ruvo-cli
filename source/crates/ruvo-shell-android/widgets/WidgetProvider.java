/**
 * ウィジェットを置いた、端末を再起動した、などの連絡を OS から受け取る。
 * アプリの画面がなくても呼ばれるので、JS は動かさず、保存済みの表示データだけを使う。
 */
package dev.ruvo.shell;

import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;

/**
 * ウィジェットの受け口の共通の処理。マニフェストから、自分のクラスに対応する名前を読む。
 * 種類ごとの中身のない子クラスは、ruvo-android-package の widget_classes.rs がアプリごとに作る。
 */
public class WidgetProvider extends AppWidgetProvider {
	private static final String NAME_KEY = "dev.ruvo.widget";
	private static final String NAME_PREFIX = "ruvo:";

	/** 置かれているものに、最後に保存した中身を表示する。 */
	@Override
	public void onUpdate(Context context, AppWidgetManager manager, int[] ids) {
		String name = nameOf(context, new ComponentName(context, getClass()));

		if (name == null) {
			return;
		}

		manager.updateAppWidget(ids, WidgetViews.create(context, WidgetUpdater.read(context, name)));
	}

	/** 受け口に対応する、アプリのコードで使う名前を返す。Ruvo のものでなければ null。 */
	static String nameOf(Context context, ComponentName component) {
		try {
			ActivityInfo info = context.getPackageManager()
					.getReceiverInfo(component, PackageManager.GET_META_DATA);
			String value = info.metaData == null ? null : info.metaData.getString(NAME_KEY);

			if (value == null || !value.startsWith(NAME_PREFIX)) {
				return null;
			}

			return value.substring(NAME_PREFIX.length());
		} catch (PackageManager.NameNotFoundException missing) {
			return null;
		}
	}
}
