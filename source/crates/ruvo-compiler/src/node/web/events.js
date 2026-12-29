// イベントと中止の合図。EventTarget、Event、AbortController、DOMException を用意する。
import { install } from "ruvo-web:install";

const CODES = {
	IndexSizeError: 1, NotFoundError: 8, NotSupportedError: 9, InvalidStateError: 11, SyntaxError: 12,
	InvalidAccessError: 15, SecurityError: 18, NetworkError: 19, AbortError: 20, QuotaExceededError: 22,
	TimeoutError: 23, DataCloneError: 25,
};

class Exception extends Error {
	/** `name` で失敗の種類を表す。 */
	constructor(message = "", name = "Error") {
		super(message);
		const label = typeof name === "object" ? (name.name ?? "Error") : name;

		Object.defineProperty(this, "name", { value: String(label), configurable: true });
	}

	/** 古い番号。対応する番号がなければ 0。 */
	get code() {
		return CODES[this.name] ?? 0;
	}
}

/** エンジンが持っていれば、それを使う。`instanceof` の結果をそろえるため。 */
const DOMException = globalThis.DOMException ?? Exception;

Object.defineProperty(Exception, "name", { value: "DOMException" });

class Event {
	#stopped = false;
	#prevented = false;

	constructor(type, { bubbles = false, cancelable = false, composed = false } = {}) {
		this.type = String(type);
		this.bubbles = Boolean(bubbles);
		this.cancelable = Boolean(cancelable);
		this.composed = Boolean(composed);
		this.timeStamp = performance.now();
		this.target = null;
		this.currentTarget = null;
		this.isTrusted = false;
	}

	get defaultPrevented() {
		return this.#prevented;
	}

	/** 残りの受け取り手を呼ばない指定があるか。 */
	get _stopped() {
		return this.#stopped;
	}

	preventDefault() {
		this.#prevented ||= this.cancelable;
	}

	/** 親子関係がないので、伝わる先はない。 */
	stopPropagation() {}

	stopImmediatePropagation() {
		this.#stopped = true;
	}

	composedPath() {
		return this.currentTarget ? [this.currentTarget] : [];
	}
}

class CustomEvent extends Event {
	constructor(type, options = {}) {
		super(type, options);
		this.detail = options.detail ?? null;
	}
}

class MessageEvent extends Event {
	constructor(type, options = {}) {
		super(type, options);
		this.data = options.data ?? null;
		this.origin = options.origin ?? "";
		this.lastEventId = options.lastEventId ?? "";
	}
}

class CloseEvent extends Event {
	constructor(type, options = {}) {
		super(type, options);
		this.code = options.code ?? 0;
		this.reason = options.reason ?? "";
		this.wasClean = options.wasClean ?? false;
	}
}

class ErrorEvent extends Event {
	constructor(type, options = {}) {
		super(type, options);
		this.message = options.message ?? "";
		this.error = options.error;
	}
}

class ProgressEvent extends Event {
	constructor(type, options = {}) {
		super(type, options);
		this.lengthComputable = options.lengthComputable ?? false;
		this.loaded = options.loaded ?? 0;
		this.total = options.total ?? 0;
	}
}

/** 受け取り手の一覧。継承先のプロパティと混ざらないように外に持つ。 */
const listeners = new WeakMap();

class EventTarget {
	/** 同じ関数の二重の登録は無視する。 */
	addEventListener(type, callback, options) {
		if (!callback) {
			return;
		}

		const { once = false, signal } = typeof options === "object" && options ? options : {};

		if (signal?.aborted) {
			return;
		}

		const all = listeners.get(this) ?? new Map();
		const list = all.get(String(type)) ?? [];

		listeners.set(this, all);

		if (!list.some((item) => item.callback === callback)) {
			all.set(String(type), [...list, { callback, once }]);
			signal?.addEventListener("abort", () => this.removeEventListener(type, callback));
		}
	}

	removeEventListener(type, callback) {
		const all = listeners.get(this);
		const list = all?.get(String(type));

		if (list) {
			all.set(String(type), list.filter((item) => item.callback !== callback));
		}
	}

	/** `on名前` のプロパティも呼ぶ。受け取り手の例外は、残りを止めずに後で知らせる。 */
	dispatchEvent(event) {
		event.target = event.currentTarget = this;
		const list = [...(listeners.get(this)?.get(event.type) ?? [])];
		const handler = this[`on${event.type}`];

		if (typeof handler === "function") {
			list.unshift({ callback: handler, once: false });
		}

		for (const { callback, once } of list) {
			if (once) {
				this.removeEventListener(event.type, callback);
			}

			try {
				if (typeof callback === "function") {
					callback.call(this, event);
				} else {
					callback.handleEvent(event);
				}
			} catch (error) {
				setTimeout(() => { throw error; }, 0);
			}

			if (event._stopped) {
				break;
			}
		}

		event.currentTarget = null;
		return !event.defaultPrevented;
	}
}

class AbortSignal extends EventTarget {
	aborted = false;
	reason = undefined;
	onabort = null;

	throwIfAborted() {
		if (this.aborted) {
			throw this.reason;
		}
	}

	/** 中止済みの合図を作る。 */
	static abort(reason) {
		const signal = new AbortSignal();

		abort(signal, reason);
		return signal;
	}

	/** 時間が過ぎると中止になる合図を作る。 */
	static timeout(delay) {
		const signal = new AbortSignal();

		setTimeout(() => abort(signal, new DOMException("The operation timed out", "TimeoutError")), delay);
		return signal;
	}

	/** どれか一つが中止になると中止になる合図を作る。 */
	static any(sources) {
		const signal = new AbortSignal();

		for (const source of sources) {
			if (source.aborted) {
				abort(signal, source.reason);
				break;
			}

			source.addEventListener("abort", () => abort(signal, source.reason), { once: true });
		}

		return signal;
	}
}

/** 一度だけ中止にする。 */
function abort(signal, reason = new DOMException("The operation was aborted", "AbortError")) {
	if (!signal.aborted) {
		signal.aborted = true;
		signal.reason = reason;
		signal.dispatchEvent(new Event("abort"));
	}
}

class AbortController {
	signal = new AbortSignal();

	abort(reason) {
		abort(this.signal, reason);
	}
}

install({
	DOMException, Event, CustomEvent, MessageEvent, CloseEvent, ErrorEvent, ProgressEvent, EventTarget,
	AbortSignal, AbortController,
});
