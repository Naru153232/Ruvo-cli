// 値の写しを作る structuredClone と、メッセージを渡し合う MessageChannel を用意する。
import "ruvo-web:events";
import { failure, install } from "ruvo-web:install";

/** 循環と共有を保って写す。関数など、写せない値は断る。 */
function clone(value, seen) {
	if (typeof value === "function" || typeof value === "symbol") {
		throw failure("The value could not be cloned", "DataCloneError");
	}

	if (typeof value !== "object" || value === null) {
		return value;
	}

	if (seen.has(value)) {
		return seen.get(value);
	}

	/** 中身をたどる前に覚え、循環でも同じ写しを返す。 */
	const keep = (copy) => {
		seen.set(value, copy);
		return copy;
	};

	if (value instanceof Date) {
		return keep(new Date(value.getTime()));
	}

	if (value instanceof RegExp) {
		return keep(new RegExp(value.source, value.flags));
	}

	if (value instanceof ArrayBuffer) {
		return keep(value.slice(0));
	}

	if (ArrayBuffer.isView(value)) {
		const buffer = clone(value.buffer, seen);
		const length = value instanceof DataView ? value.byteLength : value.length;
		// Buffer などの継承した型は、標準の型に戻す。
		const Type = globalThis[Object.prototype.toString.call(value).slice(8, -1)];

		return keep(new Type(buffer, value.byteOffset, length));
	}

	// Blob と File の中身は列挙されないので、それぞれの作り方で写す。
	if (globalThis.File && value instanceof File) {
		return keep(new File([value], value.name, { type: value.type, lastModified: value.lastModified }));
	}

	if (globalThis.Blob && value instanceof Blob) {
		return keep(value.slice(0, value.size, value.type));
	}

	if (value instanceof Map) {
		const copy = keep(new Map());

		value.forEach((item, key) => copy.set(clone(key, seen), clone(item, seen)));
		return copy;
	}

	if (value instanceof Set) {
		const copy = keep(new Set());

		value.forEach((item) => copy.add(clone(item, seen)));
		return copy;
	}

	if (value instanceof Error) {
		const Type = { EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError }[value.name] ?? Error;
		const copy = keep(new Type(value.message));

		copy.stack = value.stack;

		if ("cause" in value) {
			copy.cause = clone(value.cause, seen);
		}

		return copy;
	}

	if (value instanceof WeakMap || value instanceof WeakSet || value instanceof Promise) {
		throw failure("The value could not be cloned", "DataCloneError");
	}

	const kind = Object.prototype.toString.call(value);

	if (kind === "[object Number]" || kind === "[object String]" || kind === "[object Boolean]") {
		return keep(Object(value.valueOf()));
	}

	const copy = keep(Array.isArray(value) ? new Array(value.length) : {});

	for (const key of Object.keys(value)) {
		copy[key] = clone(value[key], seen);
	}

	return copy;
}

/** 写しを返す。所有権を移す指定は、写しで代える。 */
function structuredClone(value) {
	return clone(value, new Map());
}

class MessagePort extends EventTarget {
	#other = null;
	#handler = null;

	/** 二つの口をつなぐ。 */
	static join(a, b) {
		a.#other = b;
		b.#other = a;
	}

	get onmessage() {
		return this.#handler;
	}

	set onmessage(handler) {
		this.#handler = handler;
	}

	/** 今の処理が終わってから、相手に届ける。 */
	postMessage(message) {
		const other = this.#other;
		const data = structuredClone(message);

		if (other) {
			setTimeout(() => other.dispatchEvent(new MessageEvent("message", { data })), 0);
		}
	}

	start() {}

	close() {
		if (this.#other) {
			this.#other.#other = null;
			this.#other = null;
		}
	}
}

const { join } = MessagePort;

delete MessagePort.join;

class MessageChannel {
	port1 = new MessagePort();
	port2 = new MessagePort();

	constructor() {
		join(this.port1, this.port2);
	}
}

install({ structuredClone, MessagePort, MessageChannel });
