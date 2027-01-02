/**
 * WebAssembly の Engine を読み込み、ブラウザの機能とつなぐ。
 *
 * 主な機能
 * - Engine が呼ぶ関数の提供。並びは src/wasm/ffi.rs と一致させること
 * - 画面更新とタイマーの依頼のまとめ
 * - Engine が停止した後の呼び出しの抑止
 */

import { Elements } from "./elements.js";
import { Accessibility } from "./accessibility.js";
import { CanvasRenderer } from "./canvas-renderer.js";
import { Device } from "./device.js";
import { showDiagnostic } from "./diagnostics.js";
import { compileEngine } from "./engine.js";
import { Fonts } from "./fonts.js";
import { Images } from "./images.js";
import { NativeScroll } from "./native-scroll.js";
import { call, encodeError } from "./script-host.js";
import { WasmMemory } from "./wasm-memory.js";

const SHAPE_LENGTH = 12;

/** ブラウザのタイマーが待てる最長の時間 (約 24.8 日)。超えると、すぐに動いてしまう。 */
const MAX_DELAY = 2 ** 31 - 1;

/** スクロールがこの時間だけ止まったら、読み上げ情報を更新する (ミリ秒)。 */
const SEMANTICS_QUIET = 150;

/** 自動で動き続ける画面でも、この間隔では読み上げ情報を更新する (ミリ秒)。 */
const SEMANTICS_LIMIT = 1000;

/**
 * Engine の記録を書く関数。番号は src/wasm/platform.rs と一致させること。
 *
 * 開発中は共通の JS が console を包み、書いた記録を開発サーバーにも送る。Engine の記録は Engine が
 * 自分で送るので、2 回届かないように、包まれる前の関数を覚えておく。
 */
const LOG_METHODS = [console.debug, console.info, console.warn, console.error].map((method) =>
	method.bind(console),
);

/**
 * @typedef {object} HostServices ページ側が用意する機能
 * @property {(host: WasmHost) => ImportTable} [imports] 起動方式が必要とする追加関数
 * @property {() => void} [afterFrame] 描画に成功したときの通知
 * @property {(text: string, numbers: number[], field: HTMLInputElement | null) => void} startTextInput 文字入力を始める、または更新する
 * @property {() => void} stopTextInput 文字入力を終える
 * @property {(numbers: number[]) => void} selectText 入力欄の外で選んだ範囲の両端が変わったとき
 */

/** @typedef {Record<string, (...args: number[]) => number | void>} ImportTable Engine に渡す関数 */

/** 動いている Engine。 */
export class WasmHost {
	/**
	 * 部品を用意する。Engine は `load` で読み込む。
	 *
	 * @param {HTMLCanvasElement} canvas 描画面
	 * @param {HostServices} services ページ側の機能
	 */
	constructor(canvas, services) {
		this.canvas = canvas;
		this.services = services;
		this.renderer = new CanvasRenderer(canvas);
		/** @type {CanvasRenderer} 描画の命令の先。ブラウザのスクロールの面を描く間は切り替わる。 */
		this.drawing = this.renderer;
		/** @type {CanvasRenderer | null} */
		this.pageRenderer = null;
		this.native = new NativeScroll(canvas);
		this.accessibility = new Accessibility((low, high) => this.run("ruvo_activate", low, high), {
			adjust: (low, high, isIncrease) => this.run("ruvo_adjust", low, high, Number(isIncrease)),
			releaseFocus: () => canvas.focus({ preventScroll: true }),
		});
		this.events = new AbortController();
		this.signal = this.events.signal;
		this.device = new Device(this.signal);
		this.fonts = new Fonts(() => this.run("ruvo_fonts_loaded"));
		this.images = new Images((id, width, height, error) => {
			this.run("ruvo_image_loaded", id, width, height, error);
		});
		/** @type {WasmMemory} `load` が終わるまでは使えない。 */
		this.memory = /** @type {any} */ (null);
		/** @type {number | null} */
		this.frame = null;
		this.wakeTimer = 0;
		this.semanticsTimer = 0;
		/** @type {number | null} 後に回した読み上げ情報を、遅くとも更新する時刻。 */
		this.semanticsDeadline = null;
		this.hasFailed = false;
		/** @type {DataTransfer | null} コピーの操作中だけ、書き込み先になる。 */
		this.copyTarget = null;
	}

	/**
	 * 先にコンパイルした Engine をこの画面に接続する。単独での起動時だけここで読み込む。
	 *
	 * @param {WebAssembly.Module | string | URL} [source] 用意した Engine または wasm の場所
	 */
	async load(source) {
		const module = source instanceof WebAssembly.Module
			? source
			: await compileEngine(this.signal, source);
		const imports = { ruvo: { ...this.createImports(), ...this.createDrawImports() } };
		const instance = await WebAssembly.instantiate(module, imports);

		/** @type {any} */
		this.exports = instance.exports;
		this.memory = new WasmMemory(this.exports);
	}

	/** 異常終了した Engine への入口を先に閉じ、購読・予約・読み込みを取り消す。 */
	stop() {
		if (this.hasFailed) {
			return;
		}

		this.hasFailed = true;
		clearTimeout(this.wakeTimer);
		clearTimeout(this.semanticsTimer);

		if (this.frame !== null) {
			globalThis.cancelAnimationFrame?.(this.frame);
			this.frame = null;
		}

		this.events.abort();
		this.images.dispose();
		this.fonts.dispose();
		this.accessibility.dispose();
		this.trim();
		this.native.dispose();
		this.elements.dispose();
	}

	/**
	 * Engine の関数を呼ぶ。
	 *
	 * 停止した Engine は内部の状態が壊れているため、一度でも例外が出たら以後は呼ばない。
	 *
	 * @param {string} name 関数の名前
	 * @param {...(number | string)} args 引数。文字列は停止を確認してから番地と長さに変換する
	 * @returns {number} 戻り値。呼べなければ 0
	 */
	run(name, ...args) {
		if (this.hasFailed) {
			return 0;
		}

		try {
			// 文字列の確保も Wasm の呼び出しなので、停止判定と例外処理の内側で行う。
			const values = args.some((arg) => typeof arg === "string")
				? args.flatMap((arg) => typeof arg === "string" ? this.memory.writeString(arg) : arg)
				: args;

			return this.exports[name](...values) ?? 0;
		} catch (error) {
			this.stop();
			console.error(error);
			const element = document.getElementById("ruvo-diagnostics");

			if (element?.hidden) {
				showDiagnostic((navigator.language.startsWith("ja") ? `Engine が停止しました。再読み込みしてください。\n${error}` : `The engine stopped. Please reload.\n${error}`));
			}

			return 0;
		}
	}

	/**
	 * コピーの操作の間だけ、文字の書き込み先をイベントのデータにする。
	 *
	 * 許可を求めずに書け、HTTPS でないページでも使える。
	 *
	 * @param {DataTransfer} target 書き込み先
	 * @param {() => boolean} copy コピーの処理
	 * @returns {boolean} 処理の戻り値
	 */
	copyInto(target, copy) {
		this.copyTarget = target;

		try {
			return copy();
		} finally {
			this.copyTarget = null;
		}
	}

	/** 次の画面更新で 1 回だけ描く。 */
	requestFrame() {
		if (this.hasFailed || this.frame !== null) {
			return;
		}

		this.frame = requestAnimationFrame(() => {
			this.frame = null;
			this.run("ruvo_frame");

			if (!this.hasFailed) {
				this.services.afterFrame?.();
			}
		});
	}

	/**
	 * 指定した時間の後に Engine を起こす。前の依頼は取り消す。
	 *
	 * @param {number} delay ミリ秒。負なら取り消すだけ
	 */
	wakeAfter(delay) {
		clearTimeout(this.wakeTimer);

		if (!this.hasFailed && delay >= 0) {
			// 上限で起きたときは、Engine が残りの時間でもう一度頼む。
			this.wakeTimer = setTimeout(() => this.run("ruvo_wake"), Math.min(delay, MAX_DELAY));
		}
	}

	/** 命令の送り先にかかわらず、画面とスクロール両方の作業用の面を手放す。 */
	trim() {
		this.renderer.trim();
		this.pageRenderer?.trim();
	}

	/** 読み上げ情報の更新を、スクロールが落ち着くか期限が来るまで待つ。 */
	deferSemantics() {
		if (this.hasFailed) {
			return;
		}

		const now = performance.now();

		this.semanticsDeadline ??= now + SEMANTICS_LIMIT;
		clearTimeout(this.semanticsTimer);
		this.semanticsTimer = setTimeout(() => {
			this.semanticsDeadline = null;
			this.run("ruvo_semantics");
		}, Math.max(0, Math.min(SEMANTICS_QUIET, this.semanticsDeadline - now)));
	}

	/**
	 * アプリの JS を動かし、結果かエラーを Engine に渡す。
	 *
	 * @param {string} name エラーの位置に使う名前
	 * @param {() => string} work 処理
	 * @returns {number} 成功なら 1
	 */
	runScript(name, work) {
		if (this.hasFailed) {
			return 0;
		}

		let result;
		let isOk = 1;

		try {
			result = work();
		} catch (error) {
			result = encodeError(error, name);
			isOk = 0;
		}

		// アプリの処理中に同期で届いたイベントから停止した可能性がある。
		if (this.hasFailed) {
			return 0;
		}

		this.exports.ruvo_set_result(...this.memory.writeString(result));
		return isOk;
	}

	/** アプリのカスタム要素。使うときだけ DOM に層を作る。 */
	elements = new Elements();

	/**
	 * 描画以外の、Engine が呼ぶ関数を作る。
	 *
	 * @returns {ImportTable} 関数の一覧
	 */
	createImports() {
		const { fonts, images, services } = this;
		/** @type {(pointer: number, length: number) => string} */
		const read = (pointer, length) => this.memory.readString(pointer, length);
		/** @type {ImportTable} */
		const table = {
			now: () => performance.now(),
			request_frame: () => this.requestFrame(),
			wake_after: (delay) => this.wakeAfter(delay),
			log: (level, text, length) => {
				(LOG_METHODS[level] ?? LOG_METHODS[1])(read(text, length));
			},
			semantics: (text, length) => {
				clearTimeout(this.semanticsTimer);
				this.semanticsDeadline = null;
				this.accessibility.update(read(text, length));
			},
			shift_semantics: (start, end, count, offset) =>
				Number(this.accessibility.shift(start, end, count, offset)),
			semantics_later: () => this.deferSemantics(),
			native_layout: (x, y, width, view, height, top, margin) => {
				this.native.layout({ x, y, width, view, height, top, margin });
			},
			native_end: () => {
				this.pageRenderer?.trim();
				this.native.hide();
			},
			draw_target: (target) => {
				if (target === 0) {
					this.drawing = this.renderer;
					return;
				}

				this.pageRenderer ??= new CanvasRenderer(this.native.canvas);
				this.drawing = this.pageRenderer;
			},
			diagnostic: (text, length) => {
				showDiagnostic(read(text, length) || null);
			},
			set_cursor: (name, length) => {
				this.canvas.style.cursor = read(name, length);
				this.native.root.style.cursor = this.canvas.style.cursor;
			},
			element_overlays: (text, length) => this.elements.update(read(text, length)),
			device_support: () => this.device.support(),
			impact: (style) => Number(this.device.impact(style)),
			set_screen: (orientation, keepsAwake) => this.device.setScreen(orientation, keepsAwake !== 0),
			write_clipboard: (text, length) => {
				if (this.copyTarget) {
					this.copyTarget.setData("text/plain", read(text, length));
					return;
				}

				navigator.clipboard?.writeText(read(text, length)).catch((error) => {
					console.warn((navigator.language.startsWith("ja") ? `クリップボードに書けません: ${error}` : `Cannot write to the clipboard: ${error}`));
				});
			},
			text_selection: (numbers, count) => {
				services.selectText(Array.from(this.memory.readFloats(numbers, count)));
			},
			text_input_start: (text, length, numbers, count, low, high) => {
				const values = Array.from(this.memory.readFloats(numbers, count));
				const value = read(text, length);

				services.startTextInput(value, values, this.accessibility.editor(low, high));
			},
			text_input_stop: () => services.stopTextInput(),
			load_image: (id, source, length) => {
				images.load(id, read(source, length));
			},
			load_image_data: (id, data, length, shared) => {
				images.loadData(id, this.memory.readBytes(data, length), shared ? data : null);
			},
			release_image: (id) => images.release(id),
			js_call: (name, nameLength, argument, argumentLength) => {
				const method = read(name, nameLength);
				const value = read(argument, argumentLength);

				return this.runScript("", () => call(method, value));
			},
			font_register: (css, length) => fonts.register(read(css, length)),
			font_add: (family, familyLength, weight, weightLength, isItalic, data, length, key) => {
				const bytes = this.memory.copyBytes(data, length);
				const [name, range] = [read(family, familyLength), read(weight, weightLength)];

				return Number(fonts.add(name, range, isItalic !== 0, bytes, key));
			},
			font_face: (key, family, familyLength, weight, weightLength, isItalic, range, rangeLength, local, localLength, data, length) => {
				const name = read(local, localLength);
				const source = name ? `local(${JSON.stringify(name)})` : this.memory.copyBytes(data, length);
				const unicodeRange = read(range, rangeLength);

				return Number(fonts.add(read(family, familyLength), read(weight, weightLength), isItalic !== 0, source, key, unicodeRange));
			},
			font_release: (key) => fonts.release(key),
			font_reset: () => {
				fonts.list.length = 0;
			},
			font_width: (font, letterSpacing, text, length) => fonts.width(font, read(text, length), letterSpacing),
			font_ascent: (font) => fonts.ascent(font),
			font_descent: (font) => fonts.descent(font),
		};

		return { ...table, ...services.imports?.(this) };
	}

	/**
	 * 描画のために Engine が呼ぶ関数を作る。
	 *
	 * @returns {ImportTable} 関数の一覧
	 */
	createDrawImports() {
		const { fonts, images } = this;
		/** @type {(pointer: number, count?: number) => Float32Array} */
		const floats = (pointer, count = SHAPE_LENGTH) => this.memory.readFloats(pointer, count);
		/** @type {ImportTable} */
		const table = {
			draw_resize: (width, height) => this.drawing.resize(width, height),
			draw_trim: () => this.trim(),
			draw_begin: (scale, background) => {
				this.drawing.begin(scale, background);
			},
			draw_fill: (shape, color) => {
				this.drawing.fill(floats(shape), color);
			},
			draw_brush_color: (color) => this.drawing.useColor(color),
			draw_brush_gradient: (isRadial, place, offsets, colors, count) => {
				const values = this.memory.readInts(colors, count);

				this.drawing.useGradient(isRadial !== 0, floats(place, 4), floats(offsets, count), values);
			},
			draw_brush_conic: (x, y, angle, offsets, colors, count) => {
				this.drawing.useConic(x, y, angle, floats(offsets, count), this.memory.readInts(colors, count));
			},
			draw_shape: (shape) => this.drawing.fillShape(floats(shape)),
			draw_path: (path, length, isEvenOdd) => {
				this.drawing.fillPath(floats(path, length), isEvenOdd ? "evenodd" : "nonzero");
			},
			draw_stroke: (path, length, options, dash, dashLength) => {
				this.drawing.strokePath(floats(path, length), floats(options, 5), floats(dash, dashLength));
			},
			draw_ring: (outer, inner, color) => {
				this.drawing.ring(floats(outer), floats(inner), color);
			},
			draw_quad: (points, color) => {
				this.drawing.quad(floats(points), color);
			},
			draw_shadow: (shape, blur, color, cutout) => this.drawing.shadow(floats(shape), blur, color, cutout ? floats(cutout) : null),
			draw_text: (font, text, length, x, y, color, letterSpacing) => {
				const value = this.memory.readString(text, length);

				this.drawing.text(value, fonts.list[font], x, y, color, letterSpacing);
			},
			draw_image: (id, rect, clip) => {
				const image = images.get(id);

				if (image) {
					this.drawing.image(image, floats(rect, 4), floats(clip));
				}
			},
			draw_push_clip: (shape) => this.drawing.pushClip(floats(shape)),
			draw_push_clip_path: (path, length) => this.drawing.pushClipPath(floats(path, length)),
			draw_push_clip_shape: (path, length, isEvenOdd) => {
				this.drawing.pushClipPath(floats(path, length), isEvenOdd ? "evenodd" : "nonzero");
			},
			draw_begin_mask: () => this.drawing.beginMask(),
			draw_push_transform: (matrix) => this.drawing.pushTransform(floats(matrix, 6)),
			draw_push_projection: (matrix, place, width, height) => {
				this.drawing.pushProjection(floats(matrix, 9).slice(), floats(place, 6), width, height);
			},
			draw_pop_projection: () => this.drawing.popProjection(),
			draw_pop: () => this.drawing.pop(),
			draw_push_opacity: (opacity) => this.drawing.pushOpacity(opacity),
			draw_pop_opacity: () => this.drawing.popOpacity(),
			draw_push_filter: (filters, length) => this.drawing.pushFilter(floats(filters, length).slice()),
			draw_pop_filter: () => this.drawing.popFilter(),
			draw_backdrop: (filters, length) => this.drawing.backdrop(floats(filters, length).slice()),
		};

		return table;
	}
}
