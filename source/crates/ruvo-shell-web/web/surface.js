/**
 * 開発・配布で共通の描画面を作り、入力とウィンドウの変化を Engine に渡す。
 */

import { caretMotion, historyAction, isSelectAll, modifierBits, watchKeyboard } from "./keyboard-input.js";
import { watchLifecycle } from "./lifecycle.js";
import { watchPointer } from "./pointer-input.js";
import { SelectionHandles } from "./selection-handles.js";
import { TextInput } from "./text-input.js";
import { watchFontScale, watchViewport } from "./viewport.js";
import { WasmHost } from "./wasm-host.js";

/**
 * 画面の大きさと利用者の設定の変化を Engine に渡す。最初の値もここで渡る。
 *
 * @param {WasmHost} host Engine
 * @param {HTMLCanvasElement} canvas 描画面
 * @returns {Promise<void>} 最初の値を渡したら完了する
 */
function connectViewport(host, canvas) {
	const probe = /** @type {HTMLElement} */ (document.getElementById("ruvo-safe-area"));
	const dark = matchMedia("(prefers-color-scheme: dark)");
	const reduced = matchMedia("(prefers-reduced-motion: reduce)");
	// Windows のコントラストテーマは、prefers-contrast の more に当たるとは限らない。
	const contrast = matchMedia("(prefers-contrast: more), (forced-colors: active)");
	const opaque = matchMedia("(prefers-reduced-transparency: reduce)");
	const touch = matchMedia("(hover: none), (pointer: coarse)");
	const settings = [dark, reduced, contrast, opaque, touch];
	let fontScale = 1;

	return new Promise((resolve) => {
		/** @type {import("./viewport.js").Viewport | null} */
		let latest = null;
		/** 覚えている値をまとめて渡す。 */
		const send = () => {
			if (latest) {
				const { width, height, scale, safeArea, keyboardHeight } = latest;
				const flags = settings.map((query) => Number(query.matches));
				const lengths = [width, height, scale, ...safeArea, keyboardHeight];

				host.run("ruvo_viewport", ...lengths, fontScale, ...flags);
				resolve();
			}
		};

		settings.forEach((query) => query.addEventListener("change", send, { signal: host.signal }));
		watchFontScale((value) => {
			if (value !== fontScale) {
				fontScale = value;
				send();
			}
		}, host.signal);
		watchViewport(canvas, probe, (viewport) => {
			latest = viewport;
			send();
		}, host.signal);
	});
}

/**
 * Engine が並べた数値を、選択範囲の両端に直す。
 *
 * @param {number[]} numbers 端ごとの x、y、高さ。選んでいなければ空
 * @returns {import("./selection-handles.js").Caret[]} 先頭と末尾。選んでいなければ空
 */
function readCarets(numbers) {
	if (numbers.length < 6) {
		return [];
	}

	const [startX, startY, startHeight, endX, endY, endHeight] = numbers;

	return [
		{ x: startX, y: startY, height: startHeight },
		{ x: endX, y: endY, height: endHeight },
	];
}

/**
 * ポインター、キー、フォーカスを Engine に渡す。
 *
 * @param {WasmHost} host Engine
 * @param {HTMLCanvasElement} canvas 描画面
 * @param {TextInput} textInput 編集中の欄
 * @param {SelectionHandles} selection 選択範囲のつまみ
 */
function connectInput(host, canvas, textInput, selection) {
	const isApple = /Mac|iPhone|iPad/.test(navigator.platform);

	const handlers = {
		/** @param {import("./pointer-input.js").PointerInput} input 入力 */
		onPointer: ({ phase, id, kind, x, y, button, modifiers, pressure, tiltX, tiltY }) => {
			const pen = [pressure, tiltX, tiltY];

			selection.handlePointer(kind, phase);
			host.run("ruvo_pointer", phase, id, kind, x, y, button, modifiers, ...pen);
		},
		/** @param {import("./pointer-input.js").WheelInput} input 入力 */
		onWheel: ({ x, y, deltaX, deltaY }) => {
			host.run("ruvo_wheel", x, y, deltaX, deltaY);
		},
		isMenuUsed: () => host.run("ruvo_menu_used") !== 0,
	};

	watchPointer(canvas, handlers, host.signal);
	// ブラウザのスクロールの面でも、同じ入力を受ける。座標は描画面の左上からのままにする。
	watchPointer(host.native.root, {
		...handlers,
		onWheel: ({ x, y, deltaX, deltaY }) => {
			// 内側に動かせる要素がなければ、ブラウザ標準のスクロールに任せる。
			if (host.run("ruvo_native_wheel", x, y, deltaX, deltaY) === 0) {
				return false;
			}

			host.run("ruvo_wheel", x, y, deltaX, deltaY);
			return true;
		},
	}, host.signal, canvas);
	host.native.watch((top) => host.run("ruvo_native_scroll", top), host.signal);
	watchKeyboard((event, isDown) => {
		const flags = [Number(isDown), Number(event.repeat), modifierBits(event)];

		if (host.run("ruvo_key", event.key, event.code, ...flags) !== 0) {
			return true;
		}

		if (!isDown) {
			return false;
		}

		if (!textInput.isEditing) {
			return isSelectAll(event, isApple) && host.run("ruvo_select_all") !== 0;
		}

		const action = historyAction(event, isApple);

		// Engine が値を書き換えるとブラウザの履歴とずれるため、戻せるものがないときも任せない。
		if (action) {
			host.run("ruvo_restore_edit", Number(action === "redo"));
			return true;
		}

		if (!textInput.isMultiline) {
			return false;
		}

		const pageDirection = ["PageUp", "PageDown"].indexOf(event.key);

		// Ctrl を伴うものは、ブラウザがタブの切り替えに使う。
		if (pageDirection >= 0 && !event.ctrlKey && !event.altKey && !event.metaKey) {
			// 1行ずつの移動を重ね、横の位置を保つ。
			host.run("ruvo_move_page", pageDirection, textInput.pageLines(), Number(event.shiftKey));
			return true;
		}

		// 折り返しの位置はブラウザと違うため、複数行の欄では Engine がキャレットを動かす。
		const motion = caretMotion(event, isApple);

		if (motion >= 0) {
			host.run("ruvo_move_caret", motion, Number(event.shiftKey));
		}

		return motion >= 0;
	}, host.signal);
	window.addEventListener("focus", () => host.run("ruvo_focus", 1), { signal: host.signal });
	window.addEventListener("blur", () => host.run("ruvo_focus", 0), { signal: host.signal });
}

/**
 * 画面の文字を選んでコピーする操作を Engine に渡す。
 *
 * @param {WasmHost} host Engine
 * @param {TextInput} textInput 編集中の欄
 */
function connectCopy(host, textInput) {
	/**
	 * 入力欄や診断の文字のように、ブラウザ自身がコピーするものがあるかを返す。
	 *
	 * @returns {boolean} ブラウザに任せるなら true
	 */
	const isNative = () => textInput.isEditing || getSelection()?.isCollapsed === false;

	// Safari は、ここで止めておかないと、DOM の選択がないときに copy を出さない。
	document.addEventListener("beforecopy", (event) => {
		if (!isNative() && host.run("ruvo_has_selection") !== 0) {
			event.preventDefault();
		}
	}, { signal: host.signal });
	document.addEventListener("copy", (event) => {
		if (isNative() || !event.clipboardData) {
			return;
		}

		const { clipboardData } = event;
		const hasCopied = host.copyInto(clipboardData, () => host.run("ruvo_copy_selection") !== 0);

		if (hasCopied) {
			event.preventDefault();
		}
	}, { signal: host.signal });
}

/**
 * タブの表示状態と描画面の喪失に対応する。
 *
 * @param {WasmHost} host Engine
 * @param {HTMLCanvasElement} canvas 描画面
 * @param {() => void} [onResume] 表示時の通知
 */
function connectLifecycle(host, canvas, onResume) {
	let initial = true;

	watchLifecycle((isVisible) => {
		host.run("ruvo_lifecycle", Number(isVisible));

		if (isVisible && !initial && !host.hasFailed) {
			host.requestFrame();
			onResume?.();
		}

		initial = false;
	}, host.signal);
	// 画面の内容が前と同じでも、消えた中身を描き直す。
	for (const surface of [canvas, host.native.canvas]) {
		surface.addEventListener("contextrestored", () => host.run("ruvo_redraw"), { signal: host.signal });
	}
}

/**
 * 画面の初期値を渡した後、一度だけアプリを開始する。
 *
 * @param {string} initial 同梱版の素材。開発版では使わない
 * @param {Pick<import("./wasm-host.js").HostServices, "imports" | "afterFrame"> & {
 *   module?: WebAssembly.Module
 * }} [services] 追加の機能と先に読み込んだ Engine
 * @param {() => void} [onResume] 表示時の処理
 * @returns {Promise<WasmHost | null>} 動作中のホスト
 */
export async function mount(initial, { module, ...services } = {}, onResume) {
	const canvas = /** @type {HTMLCanvasElement} */ (document.getElementById("ruvo-surface"));
	const textInput = new TextInput(canvas, {
		onEdit: (edit) => {
			const selection = [edit.selectionStart, edit.selectionEnd, Number(edit.isBackward)];

			host.run("ruvo_edit", edit.value, ...selection, edit.compositionStart, edit.compositionEnd);
		},
		onRestore: (isRedo) => host.run("ruvo_restore_edit", Number(isRedo)),
		onBlur: () => host.run("ruvo_edit_end"),
	});
	const selection = new SelectionHandles({
		hold: (isEnd) => host.run("ruvo_hold_selection", Number(isEnd)),
		extend: (x, y) => host.run("ruvo_extend_selection", x, y),
		copy: () => host.run("ruvo_copy_selection"),
		selectAll: () => host.run("ruvo_select_all"),
	});
	const host = new WasmHost(canvas, {
		...services,
		startTextInput: (text, numbers, field) => textInput.start(text, numbers, field),
		stopTextInput: () => textInput.stop(),
		selectText: (numbers) => selection.update(readCarets(numbers)),
	});

	/** アプリの非同期処理が画面を変えたとき、共通の JS がこれを呼ぶ。 */
	const wake = () => host.wakeAfter(0);
	const globals = /** @type {any} */ (globalThis);

	host.signal.addEventListener("abort", () => {
		if (globals.__ruvoWake === wake) {
			delete globals.__ruvoWake;
		}

		textInput.dispose();
		selection.root.remove?.();
	}, { once: true });

	try {
		await host.load(module);
		await connectViewport(host, canvas);
		host.run("ruvo_language", navigator.language);

		if (!host.run("ruvo_start", initial)) {
			host.stop();
			return null;
		}

		globals.__ruvoWake = wake;
		connectInput(host, canvas, textInput, selection);
		connectCopy(host, textInput);
		connectLifecycle(host, canvas, onResume);

		if (!host.hasFailed) {
			canvas.focus({ preventScroll: true });
		}

		return host.hasFailed ? null : host;
	} catch (error) {
		host.stop();
		throw error;
	}
}
