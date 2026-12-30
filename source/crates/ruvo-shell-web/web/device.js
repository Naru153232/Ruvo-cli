/**
 * ブラウザが用意する端末の機能を、Engine の依頼に応じて使う。
 *
 * 主な機能
 * - 短い振動
 * - 画面の向きの固定
 * - 操作がないときに画面を消さない設定
 *
 * どれもブラウザや端末によって使えない。使えないものは、対応していないと答える。
 */

/** 対応状況を表すビット。並びは src/wasm/platform.rs と一致させること。 */
const HAPTICS = 1;
const ORIENTATION = 2;
const KEEP_AWAKE = 4;

/** 振動の長さ（ミリ秒）。ブラウザでは強さを変えられないため、長さで差を付ける。 */
const IMPACT_DURATIONS = [10, 20, 40, 5, [10, 40, 10], [30, 60, 30], [40, 40, 40, 40, 40]];

/** Engine の ScreenOrientation の順に並べた、固定する向き。空なら固定しない。 */
const ORIENTATIONS = ["", "portrait", "landscape"];

/**
 * 向きを固定する機能。TypeScript の標準の型には含まれない。
 *
 * @typedef {ScreenOrientation & { lock?: (orientation: string) => Promise<void> }} LockableOrientation
 */

/**
 * 向きを固定する機能を返す。
 *
 * @returns {LockableOrientation | undefined} 機能のないブラウザでは undefined
 */
function lockableOrientation() {
	const orientation = /** @type {LockableOrientation | undefined} */ (window.screen.orientation);

	return typeof orientation?.lock === "function" ? orientation : undefined;
}

/** 画面の設定を覚え、ブラウザが取り消したものを付け直す。 */
export class Device {
	/**
	 * タブが再び見えたときに備えて監視する。
	 *
	 * @param {AbortSignal} [signal] ホスト停止時に設定を戻す
	 */
	constructor(signal) {
		this.keepsAwake = false;
		this.orientation = "";
		/** @type {WakeLockSentinel | null} */
		this.wakeLock = null;
		this.isRequesting = false;
		// タブが隠れると、ブラウザは画面を消さない設定を取り消す。
		document.addEventListener("visibilitychange", () => this.updateWakeLock(), { signal });
		signal?.addEventListener("abort", () => this.setScreen(0, false), { once: true });
	}

	/**
	 * 使える機能を調べる。
	 *
	 * @returns {number} 対応するもののビット和
	 */
	support() {
		// パソコンのブラウザは、振動できなくても関数を持つ。
		const canVibrate = typeof navigator.vibrate === "function"
			&& matchMedia("(any-pointer: coarse)").matches;
		// 通常のタブでは向きを固定できない。
		const isApp = matchMedia("(display-mode: standalone), (display-mode: fullscreen)").matches;

		return (canVibrate ? HAPTICS : 0)
			| (isApp && lockableOrientation() ? ORIENTATION : 0)
			| ("wakeLock" in navigator ? KEEP_AWAKE : 0);
	}

	/**
	 * 短く振動させる。
	 *
	 * @param {number} style 弱い順の番号
	 * @returns {boolean} ブラウザが受け付けたか
	 */
	impact(style) {
		return navigator.vibrate(IMPACT_DURATIONS[style] ?? IMPACT_DURATIONS[0]);
	}

	/**
	 * 画面の向きと自動消灯の設定を変える。
	 *
	 * @param {number} orientation ORIENTATIONS の番号
	 * @param {boolean} keepsAwake 画面を消さないか
	 */
	setScreen(orientation, keepsAwake) {
		this.keepsAwake = keepsAwake;
		this.updateWakeLock();
		this.setOrientation(ORIENTATIONS[orientation] ?? "");
	}

	/**
	 * 画面の向きを固定するか、固定をやめる。
	 *
	 * @param {string} next 固定する向き。空ならやめる
	 */
	setOrientation(next) {
		if (next === this.orientation) {
			return;
		}

		this.orientation = next;

		if (!next) {
			window.screen.orientation?.unlock();
			return;
		}

		lockableOrientation()?.lock?.(next).catch((error) => {
			// 続けて別の向きを頼むと、前の依頼は取り消しとして失敗する。
			if (this.orientation === next) {
				console.warn((navigator.language.startsWith("ja") ? `画面の向きを固定できません: ${error}` : `Cannot lock the screen orientation: ${error}`));
			}
		});
	}

	/** 画面を消さない設定を、今の希望とタブの状態に合わせる。 */
	async updateWakeLock() {
		if (!("wakeLock" in navigator) || this.isRequesting) {
			return;
		}

		if (!this.keepsAwake) {
			const lock = this.wakeLock;

			this.wakeLock = null;
			await lock?.release();
			return;
		}

		if (document.visibilityState !== "visible" || (this.wakeLock && !this.wakeLock.released)) {
			return;
		}

		this.isRequesting = true;

		try {
			this.wakeLock = await navigator.wakeLock.request("screen");
		} catch (error) {
			// 省電力の設定などで断られる。タブが次に見えたときに、もう一度頼む。
			console.warn((navigator.language.startsWith("ja") ? `画面を消さない設定にできません: ${error}` : `Cannot keep the screen on: ${error}`));
		} finally {
			this.isRequesting = false;
		}

		// 待っている間に希望が変わったら、すぐに手放す。
		if (!this.keepsAwake && this.wakeLock) {
			await this.updateWakeLock();
		}
	}
}
