// Engine とのつなぎ: 接続、イベント、viewport、render の入口。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component } from "ruvo/jsx-runtime";
import { nativeEvent } from "ruvo/native-event";
import { measured } from "ruvo/references";
import { flush, recheck } from "ruvo/render";
import { respond } from "ruvo/responder";
import { batch, runtime } from "ruvo/runtime";
import type { AppEvent, Engine, Instance, Viewport } from "ruvo/runtime";
import { useEffect, useState } from "ruvo/state";

/** Engine を取得し、初回はイベントの受け口を登録する。 */
export function connect(): Engine {
	const engine = (globalThis as any).__ruvo as Engine | undefined;

	if (!engine) {
		throw new Error("ruvo: globalThis.__ruvo is missing; run the app in the Ruvo engine");
	}

	if (runtime.engine !== engine) {
		runtime.engine = engine;
		updateViewport(engine.viewport);
		engine.onEvent(dispatch);
	}

	return engine;
}

/** viewport の変化分を取り込む。 */
function updateViewport(change: Partial<Viewport> | undefined): void {
	if (!change) {
		return;
	}

	const safeArea = { ...runtime.viewport.safeArea, ...change.safeArea };

	runtime.viewport = { ...runtime.viewport, ...change, safeArea };
}

// viewport のイベントを逃さないよう、できるだけ早く登録する。
// このモジュールが評価し直されたときは、新しい受け口を登録し直す。
// viewport は起動時の値なので、同じ Engine なら読み直さない。
const engine = (globalThis as any).__ruvo as Engine | undefined;

if (engine && engine === runtime.engine) {
	engine.onEvent(dispatch);
} else if (engine) {
	connect();
}


/** アプリ全体のイベントを受け取る。戻り値を呼ぶと解除する。 */
export function onAppEvent(type: AppEvent, listener: (payload: any) => void): () => void {
	let set = runtime.listeners.get(type);

	if (!set) {
		runtime.listeners.set(type, (set = new Set()));
	}

	// 更新前後で同じ関数を購読しても、古い解除処理が新しい購読を消さないようにする。
	const registered = (payload: unknown) => listener(payload);

	set.add(registered);
	const unsubscribe = () => void set.delete(registered);

	// useEffect 内の登録はコンポーネントの破棄時に解除する。
	if (!runtime.busy) {
		runtime.engine?.onDispose?.(unsubscribe);
	}

	return unsubscribe;
}

/** 現在の viewport。 */
export function getViewport(): Viewport {
	return runtime.viewport;
}

/** viewport を返し、変化したらコンポーネントを描き直す。 */
export function useViewport(): Viewport {
	const [viewport, setViewport] = useState(runtime.viewport);

	useEffect(() => {
		setViewport(runtime.viewport);
		return onAppEvent("viewport", () => setViewport(runtime.viewport));
	}, []);
	return viewport;
}

/**
 * `element` か部品 (`render(App)`) を画面に出す。
 * 型が一致する部分は再利用するので、再読み込みでも state が残る。
 */
export function render(root: Child | Component): void {
	connect();
	const element = typeof root === "function" ? jsx(root, {}, runtime.rootKey) : root;
	const previous = { element: runtime.element, tree: runtime.tree };

	runtime.element = element;

	try {
		batch(flush);
	} catch (error) {
		if (runtime.tree === previous.tree) {
			runtime.element = previous.element;
		}

		throw error;
	}
}

/** entry の default export を表示する。呼び出しは compiler が追加する。 */
export function __ruvoStart(app: unknown, entry: string): void {
	if (typeof app !== "function") {
		return;
	}

	(app as { $$ruvo?: string }).$$ruvo ??= `${entry}#default`;
	render(jsx(app as Component, {}, runtime.rootKey));
}


type HostInstance = Extract<Instance, { kind: "host" }>;

/** ノード `id` から root までの要素を返す。 */
function pathTo(id: number, instance: Instance): HostInstance[] | null {
	if (instance.kind === "empty") {
		return null;
	}

	if (instance.kind === "text") {
		return instance.id === id ? [] : null;
	}

	if (instance.kind === "host" && instance.id === id) {
		return [instance];
	}

	for (const child of instance.children) {
		const path = pathTo(id, child);

		if (path) {
			return instance.kind === "host" ? [...path, instance] : path;
		}
	}

	return null;
}

/** 番号の要素を返す。画面になければ `null`。 */
function find(id: number): HostInstance | null {
	if (!runtime.tree) {
		return null;
	}

	if (runtime.found?.id !== id) {
		runtime.found = (pathTo(id, runtime.tree)?.[0] as HostInstance | undefined) ?? null;
	}

	return runtime.found;
}

/** 利用者の操作として、端末の操作を一度だけ許すイベント。 */
const PRESSES: readonly string[] = [
	"accessibilityaction", "accessibilityescape", "accessibilitytap", "click", "contextmenu",
	"longpress", "magictap", "menuclose",
];

/** 押し続けている間に届き、ハンドラーが動いたら続くクリックを止めるイベント。 */
const HOLDS: readonly string[] = ["longpress", "contextmenu"];

/** 親に伝えないイベント。スクロールの位置は、動いた要素だけのもの。 */
const DIRECT: readonly string[] = [
	"accessibilityaction", "accessibilityescape", "accessibilitytap", "animationcancel", "animationend",
	"control", "error", "layout", "load", "magictap", "menuclose", "menuopen", "momentumscrollbegin",
	"momentumscrollend", "motionend", "pointerenter", "pointerleave", "scroll", "transitioncancel",
	"transitionend",
];

/** ポインターのイベントと、指だけに届ける React Native の名前。 */
const TOUCHES: Readonly<Record<string, string>> = {
	pointercancel: "ontouchcancel",
	pointerdown: "ontouchstart",
	pointermove: "ontouchmove",
	pointerup: "ontouchend",
};

/** 一つのイベントに複数の名前があるもの。先の名前があれば、後の名前は呼ばない。 */
const NAMES: Readonly<Record<string, readonly string[]>> = {
	click: ["onpress", "onclick"],
	input: ["onchange", "oninput"],
	keydown: ["onkeydown", "onkeypress"],
	pointerenter: ["onpointerenter", "onhoverin"],
	pointerleave: ["onpointerleave", "onhoverout"],
};

/** 要素の属性から、イベントを受け取る関数の名前を探す。大文字と小文字は区別しない。 */
function handlerOf(props: Record<string, any>, wanted: readonly string[]): string | undefined {
	const names = Object.keys(props);

	return wanted
		// `onChange={undefined}` があっても、もう一方の名前を呼ぶ。
		.map((w) => names.find((key) => key.toLowerCase() === w && props[key]))
		.find(Boolean);
}

/**
 * Engine のイベントをアプリか要素のハンドラーへ配る。
 * ハンドラーが `preventDefault()` を呼んだら true を返し、Engine の既定の動作を止める。
 * 長押しとメニューは、呼ばなくてもハンドラーがあれば "heard" を返し、続くクリックだけを止める。
 */
function dispatch(id: number, type: string, payload: any): true | "heard" | undefined {
	let handled = false;
	let heard = false;
	const preventDefault = () => void (handled = true);

	/** 画面が処理しなかったキーはアプリ全体の購読先にも渡す。 */
	function notifyApp(event: unknown): void {
		for (const listener of [...(runtime.listeners.get(type) ?? [])]) {
			listener(event);

			if (handled && (type === "keydown" || type === "keyup")) {
				break;
			}
		}
	}
	batch(() => {
		if (id === 0) {
			if (type === "viewport") {
				updateViewport(payload);
			}

			if (type === "pause" || type === "resume") {
				runtime.background = type === "pause";
			}

			// Router がまだ表示されていなければ、表示した時点で受け取れるように残す。
			if (type === "link") {
				runtime.link = payload?.url;
			}

			// 購読の前に届いた押下も、後から受け取れるように残す。
			if (type === "notification") {
				runtime.pressed = payload;
			}

			runtime.motion?.event(type);
			const event = { ...payload, type, preventDefault };

			const previous = runtime.gesture;

			// メニューの項目や OS の帯のボタンを選ぶ操作も、押下と同じく端末操作を一度だけ許す。
			const chosen = type === "menu" || type === "dialog"
				|| (type === "native" && payload?.module === "toolbar");

			runtime.gesture = chosen ? {} : undefined;

			try {
				notifyApp(event);
			} finally {
				runtime.gesture = previous;
			}

			return;
		}

		// 全体を囲む要素はアプリの要素ではないが、キーはアプリ全体の購読先に渡す。
		// 計測は参照を外した時点で取り消しているので、ツリー全体を探す必要はない。
		if (type === "measured") {
			measured(id, payload);
			return;
		}

		// スクロールは動いた要素だけに届けるので、祖先を調べずに済む。
		const scrolled = type === "scroll" ? find(id) : null;
		let path = id === runtime.wrapper ? [] : scrolled ? [scrolled] : runtime.tree && pathTo(id, runtime.tree);

		if (!path) {
			// 触れた要素が画面ごと消えていても、離していない指を数え続けない。
			if (type === "pointerup" || type === "pointercancel") {
				respond({ ...payload, type }, [], find);
			}

			return;
		}

		if (DIRECT.includes(type)) {
			path = path.slice(0, 1);
		}

		// 閉じ直した場合は、直前の退場の通知で新しい画面を消さない。
		if (type === "motionend") {
			const token = path[0]?.props["data-ruvo-motion-end"];

			if (path[0]?.id !== id || !Number.isSafeInteger(token) || token <= 0 || token !== payload?.token) {
				return;
			}
		}

		// 制御された input を元に戻せるよう、Engine が表示している値を覚える。
		if (type === "input" && path[0]?.id === id && "value" in path[0].props) {
			path[0].props.value = payload?.value;
		}

		let stopped = false;
		const stopPropagation = () => void (stopped = true);
		const event = {
			...payload,
			type,
			stopPropagation,
			preventDefault,
			/** React Native と同じ名前の値。読んだときだけ作る。 */
			get nativeEvent() {
				return nativeEvent(type, this);
			},
		};
		// `onPress` はクリックとタップの共通名。入力は `onChange` で、`onInput` も受け付ける。
		const wanted = [NAMES[type] ?? [`on${type}`]];

		if (TOUCHES[type] && payload?.pointerType !== "mouse") {
			wanted.push([TOUCHES[type]]);
		}

		const previous = runtime.gesture;

		runtime.gesture = PRESSES.includes(type) ? {} : undefined;

		try {
			for (const element of path) {
				// `onChangeText` は `onChange` と別に、新しい文字だけを受け取る。
				if (type === "input" && element === path[0]) {
					element.props.onChangeText?.(payload?.value);
				}

				for (const names of wanted) {
					const name = handlerOf(element.props, names);

					if (name) {
						heard = HOLDS.includes(type);
						element.props[name]?.(event);
					}
				}

				if (stopped) {
					break;
				}
			}

			// 受け持つ要素があれば、Engine はこの指でスクロールを始めない。
			if (TOUCHES[type] && respond(event, path, find)) {
				handled = true;
			}

			// 開いた行のように、外側に触れたら閉じる部品に知らせる。
			if (type === "pointerdown") {
				for (const listener of [...(runtime.listeners.get("touchstart") ?? [])]) {
					listener(path);
				}
			}
		} finally {
			runtime.gesture = previous;

			// 制御された input は、state が変わらない場合や処理が失敗した場合も比較し直す。
			if (type === "input") {
				recheck(id);
			}
		}

		if (!stopped && !handled && (type === "keydown" || type === "keyup")) {
			notifyApp(event);
		}
	});
	return handled || (heard ? "heard" : undefined);
}
