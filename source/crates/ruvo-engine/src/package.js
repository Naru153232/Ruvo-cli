/**
 * ビルド時に確定した関数だけを登録する。差し替えや再接続の処理は持たない。
 */
function installPackage(entry, factories) {
	installRuvoRuntime((modules, load, guard) => {
		for (const [id, run] of factories) {
			modules.set(id, { run, exports: null });
		}

		let started = false;

		return {
			/** 最初の画面サイズが決まった後、一度だけエントリを評価する。 */
			start() {
				if (started) {
					return "false";
				}

				started = true;
				return String(guard(() => load(entry)));
			},
		};
	});
}
