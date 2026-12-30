/**
 * タブの表示状態をアプリの一時停止と再開に対応させる。
 *
 * 主な機能
 * - タブの非表示と復帰の通知
 * - 戻る・進むで復元されたページの再開
 */

/**
 * 表示状態を監視する。同じ状態を続けて通知しない。
 *
 * @param {(active: boolean) => void} onChange 表示中なら true
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 */
export function watchLifecycle(onChange, signal) {
	let active = document.visibilityState === "visible";
	/**
	 * 変わったときだけ通知する。
	 *
	 * @param {boolean} next 新しい状態
	 */
	const change = (next) => {
		if (next !== active) {
			active = next;
			onChange(next);
		}
	};

	document.addEventListener("visibilitychange", () => {
		change(document.visibilityState === "visible");
	}, { signal });
	// ページの保存と復元では visibilitychange が届かないブラウザがある。
	window.addEventListener("pagehide", () => change(false), { signal });
	window.addEventListener("pageshow", () => change(document.visibilityState === "visible"), { signal });

	// バックグラウンドで開いたタブは、復帰するまで変化が届かない。
	if (!signal?.aborted) {
		onChange(active);
	}
}
