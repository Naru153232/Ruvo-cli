/**
 * 描画面の大きさと、画面を取り巻く条件を計測する。
 *
 * 主な機能
 * - 大きさと表示倍率の変化の監視
 * - セーフエリアの計測
 * - ソフトウェアキーボードが覆う高さの計測
 * - 利用者が設定した文字の大きさの計測
 */

/**
 * @typedef {object} Viewport 長さはすべて CSS ピクセル
 * @property {number} width 幅
 * @property {number} height 高さ
 * @property {number} scale 1 CSS ピクセルあたりの物理ピクセル
 * @property {number} pixelWidth 描画面の物理ピクセル幅
 * @property {number} pixelHeight 描画面の物理ピクセル高さ
 * @property {number[]} safeArea 上、右、下、左
 * @property {number} keyboardHeight キーボードが覆う高さ
 */

/** ブラウザが初めに使う文字の大きさ。 */
const BROWSER_FONT_SIZE = 16;

/** iOS の本文が、標準の設定で使う大きさ。 */
const IOS_BODY_FONT_SIZE = 17;

/**
 * 利用者が設定した文字の大きさの変化を監視する。最初の値も、測り終えると通知される。
 *
 * ページの拡大は CSS ピクセルの大きさを変えるだけなので、ここには含まれない。
 *
 * @param {(scale: number) => void} onChange 標準を 1 とした倍率の通知先
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 */
export function watchFontScale(onChange, signal) {
	const probe = document.createElement("div");
	const isIos = /iPhone|iPad/.test(navigator.platform)
		|| (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
	const standard = isIos ? IOS_BODY_FONT_SIZE : BROWSER_FONT_SIZE;

	probe.setAttribute("aria-hidden", "true");
	probe.style.cssText = "position: fixed; visibility: hidden; pointer-events: none; font-size: medium";

	if (isIos) {
		// iOS の設定は medium に反映されず、本文用のシステムフォントだけに反映される。
		probe.style.font = "-apple-system-body";
	}

	probe.style.width = "1em";
	probe.style.height = "1em";
	document.body.append(probe);

	const observer = new ResizeObserver(() => {
		onChange(parseFloat(getComputedStyle(probe).fontSize) / standard || 1);
	});

	signal?.addEventListener("abort", () => {
		observer.disconnect?.();
		probe.remove?.();
	}, { once: true });
	observer.observe(probe);
}

/**
 * キーボードが描画面の下端を覆う高さを求める。
 *
 * 指で拡大したときも visualViewport は小さくなるため、拡大中は 0 とみなす。
 *
 * @param {number} height 描画面の高さ
 * @param {{ height: number, offsetTop: number, scale: number } | null} visual 見えている範囲
 * @returns {number} 覆われた高さ
 */
export function keyboardOverlap(height, visual) {
	if (!visual || Math.abs(visual.scale - 1) > 0.01) {
		return 0;
	}

	return Math.max(0, Math.round(height - visual.height - visual.offsetTop));
}

/**
 * 現在の値を計測する。
 *
 * @param {HTMLCanvasElement} canvas 描画面
 * @param {HTMLElement} safeAreaProbe padding に env() を持つ要素
 * @returns {Viewport} 計測した値
 */
export function measureViewport(canvas, safeAreaProbe) {
	const { width, height } = canvas.getBoundingClientRect();
	const scale = window.devicePixelRatio || 1;
	const style = getComputedStyle(safeAreaProbe);
	const sides = [style.paddingTop, style.paddingRight, style.paddingBottom, style.paddingLeft];

	return {
		width,
		height,
		scale,
		pixelWidth: Math.max(1, Math.round(width * scale)),
		pixelHeight: Math.max(1, Math.round(height * scale)),
		safeArea: sides.map((side) => parseFloat(side) || 0),
		keyboardHeight: keyboardOverlap(height, window.visualViewport),
	};
}

/**
 * 大きさや倍率などが変わったときに通知する。最初の値も一度通知される。
 *
 * ResizeObserver の通知は描画の直前に届く。受け手がその場で描き直せば、
 * canvas の大きさを変えた瞬間の空白は見えない。
 *
 * @param {HTMLCanvasElement} canvas 描画面
 * @param {HTMLElement} safeAreaProbe padding に env() を持つ要素
 * @param {(viewport: Viewport) => void} onChange 通知先
 * @param {AbortSignal} [signal] ホスト停止時に監視を終える
 */
export function watchViewport(canvas, safeAreaProbe, onChange, signal) {
	let previous = "";
	/** 前回から変わったときだけ通知する。 */
	const update = () => {
		const viewport = measureViewport(canvas, safeAreaProbe);
		const current = JSON.stringify(viewport);

		if (current !== previous) {
			previous = current;
			onChange(viewport);
		}
	};
	/** 倍率は変化そのものを監視できないため、今の倍率から外れたら登録し直す。 */
	const watchScale = () => {
		const query = matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
		/** 新しい倍率を反映し、監視をやり直す。 */
		const handleChange = () => {
			update();
			watchScale();
		};

		query.addEventListener("change", handleChange, { once: true, signal });
	};
	const observer = new ResizeObserver(update);

	signal?.addEventListener("abort", () => observer.disconnect?.(), { once: true });
	observer.observe(canvas);
	observer.observe(safeAreaProbe, { box: "border-box" });
	window.visualViewport?.addEventListener("resize", update, { signal });
	window.visualViewport?.addEventListener("scroll", update, { signal });
	watchScale();
}
