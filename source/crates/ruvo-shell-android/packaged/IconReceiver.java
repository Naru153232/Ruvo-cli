/** 更新で選択中のアイコンがなくなったときに、ホーム画面から起動できるようにする。 */
package dev.ruvo.shell;

import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;

/** アイコンの別名を持つアプリだけが登録する。通知や端末情報の利用には依存しない。 */
public final class IconReceiver extends BroadcastReceiver {
	/** 更新後も有効な起動先があれば、選択中のアイコンを保つ。 */
	@Override
	public void onReceive(Context context, Intent intent) {
		if (!Intent.ACTION_MY_PACKAGE_REPLACED.equals(intent.getAction())) {
			return;
		}

		PackageManager manager = context.getPackageManager();
		String app = context.getPackageName();

		if (manager.getLaunchIntentForPackage(app) == null) {
			// 旧版で無効にした設定だけを解除し、マニフェストの既定値に戻す。
			manager.setComponentEnabledSetting(new ComponentName(app, "dev.ruvo.shell.IconDefault"),
					PackageManager.COMPONENT_ENABLED_STATE_DEFAULT, PackageManager.DONT_KILL_APP);
		}
	}
}
