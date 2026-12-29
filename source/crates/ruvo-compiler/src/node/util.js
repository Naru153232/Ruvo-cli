// Node.js の util のうち、npm の部品がよく使う関数を用意する。
"use strict";

const custom = Symbol.for("nodejs.util.promisify.custom");
const inspectCustom = Symbol.for("nodejs.util.inspect.custom");

/** 値を、記録で読みやすい一行にする。 */
function inspect(value, options) {
	return show(value, typeof options === "object" && options ? (options.depth ?? 2) : 2, []);
}

inspect.custom = inspectCustom;
inspect.defaultOptions = {};

/** `depth` 段より深い中身は、種類だけを書く。 */
function show(value, depth, parents) {
	if (typeof value === "string") {
		return `'${value.replace(/\\/g, "\\\\").replace(/'/g, "\\'").replace(/\n/g, "\\n")}'`;
	}

	if (typeof value === "function") {
		return `[${/^class\b/.test(Function.prototype.toString.call(value)) ? "class" : "Function"}: ${value.name || "(anonymous)"}]`;
	}

	if (typeof value === "bigint") {
		return `${value}n`;
	}

	if (typeof value !== "object" || value === null) {
		return Object.is(value, -0) ? "-0" : String(value);
	}

	if (typeof value[inspectCustom] === "function") {
		const result = value[inspectCustom](depth, {}, inspect);

		return typeof result === "string" ? result : show(result, depth, parents);
	}

	if (value instanceof Error) {
		return value.stack?.includes(value.message) ? value.stack : `${value.name}: ${value.message}`;
	}

	if (value instanceof Date) {
		return Number.isNaN(value.getTime()) ? "Invalid Date" : value.toISOString();
	}

	if (value instanceof RegExp) {
		return String(value);
	}

	if (parents.includes(value)) {
		return "[Circular *1]";
	}

	const name = value.constructor?.name ?? "[Object: null prototype]";

	if (depth !== null && depth < 0) {
		return Array.isArray(value) ? "[Array]" : `[${name}]`;
	}

	const next = depth === null ? null : depth - 1;
	const inner = (item) => show(item, next, [...parents, value]);
	const isList = Array.isArray(value) || (ArrayBuffer.isView(value) && !(value instanceof DataView));
	const items = isList ? Array.from(value, inner)
		: value instanceof Map ? Array.from(value, ([key, item]) => `${inner(key)} => ${inner(item)}`)
		: value instanceof Set ? Array.from(value, inner)
		: [];

	if (!isList) {
		for (const key of Object.keys(value)) {
			items.push(`${/^[A-Za-z_$][\w$]*$/.test(key) ? key : show(key, 0, [])}: ${inner(value[key])}`);
		}
	}

	const size = value instanceof Map || value instanceof Set ? `(${value.size})`
		: isList && !Array.isArray(value) ? `(${value.length})` : "";
	const head = (name === "Object" || name === "Array") && !size ? "" : `${name}${size} `;
	const [open, close] = isList ? ["[", "]"] : ["{", "}"];

	return items.length ? `${head}${open} ${items.join(", ")} ${close}` : `${head}${open}${close}`;
}

/** %s、%d、%j などを置き換え、残りは空白でつなぐ。 */
function format(...args) {
	const plain = (value) => (typeof value === "string" ? value : inspect(value));

	if (typeof args[0] !== "string") {
		return args.map(plain).join(" ");
	}

	const rest = args.slice(1);
	const text = args[0].replace(/%[sdifjoOc%]/g, (mark) => {
		if (mark === "%%") {
			return "%";
		}

		if (!rest.length) {
			return mark;
		}

		const value = rest.shift();

		switch (mark) {
			case "%s":
				return typeof value === "object" && value !== null ? inspect(value, { depth: 0 }) : String(value);
			case "%d":
				return String(Number(value));
			case "%i":
				return String(parseInt(value, 10));
			case "%f":
				return String(parseFloat(value));
			case "%j":
				return JSON.stringify(value);
			case "%c":
				return "";
			default:
				return inspect(value);
		}
	});

	return [text, ...rest.map(plain)].join(" ");
}

/** ArrayBuffer と DataView の、範囲の中のバイトがすべて同じか。 */
function sameBytes(a, b) {
	const bytes = (value) => (ArrayBuffer.isView(value)
		? new Uint8Array(value.buffer, value.byteOffset, value.byteLength) : new Uint8Array(value));
	const other = bytes(b);

	return a.byteLength === b.byteLength && bytes(a).every((byte, index) => byte === other[index]);
}

/** 中身まで同じかを調べる。 */
function isDeepStrictEqual(a, b, pairs = []) {
	if (Object.is(a, b)) {
		return true;
	}

	if (typeof a !== "object" || typeof b !== "object" || !a || !b
		|| Object.getPrototypeOf(a) !== Object.getPrototypeOf(b)) {
		return false;
	}

	if (pairs.some(([x, y]) => x === a && y === b)) {
		return true;
	}

	const seen = [...pairs, [a, b]];
	const same = (x, y) => isDeepStrictEqual(x, y, seen);

	if (a instanceof Date || a instanceof Number || a instanceof String || a instanceof Boolean) {
		return Object.is(a.valueOf(), b.valueOf());
	}

	if (a instanceof RegExp) {
		return String(a) === String(b);
	}

	if (a instanceof Error && (a.message !== b.message || a.name !== b.name)) {
		return false;
	}

	if (a instanceof Map) {
		return a.size === b.size && [...a].every(([key, value]) => b.has(key) && same(value, b.get(key)));
	}

	if (a instanceof Set) {
		return a.size === b.size
			&& [...a].every((value) => b.has(value) || [...b].some((other) => same(value, other)));
	}

	if (types.isAnyArrayBuffer(a) || a instanceof DataView) {
		return sameBytes(a, b);
	}

	const keys = Object.keys(a);

	return keys.length === Object.keys(b).length
		&& keys.every((key) => Object.prototype.hasOwnProperty.call(b, key) && same(a[key], b[key]));
}

/** 最後の引数が (error, value) の関数を Promise を返す関数にする。 */
function promisify(work) {
	if (work[custom]) {
		return work[custom];
	}

	return function (...args) {
		return new Promise((resolve, reject) => {
			work.call(this, ...args, (error, value) => {
				if (error) {
					reject(error);
				} else {
					resolve(value);
				}
			});
		});
	};
}

promisify.custom = custom;

/** Promise を返す関数を、最後の引数で結果を受け取る関数にする。 */
function callbackify(work) {
	return function (...args) {
		const done = args.pop();

		work.apply(this, args).then(
			(value) => queueMicrotask(() => done(null, value)),
			(error) => queueMicrotask(() => done(error ?? new Error("Rejected without a reason"))),
		);
	};
}

const tag = (value) => Object.prototype.toString.call(value).slice(8, -1);
const types = {
	isAnyArrayBuffer: (value) => /ArrayBuffer$/.test(tag(value)),
	isArrayBufferView: (value) => ArrayBuffer.isView(value),
	isAsyncFunction: (value) => tag(value) === "AsyncFunction",
	isBoxedPrimitive: (value) => typeof value === "object" && /^(?:Number|String|Boolean|Symbol|BigInt)$/.test(tag(value)),
	isGeneratorObject: (value) => tag(value) === "Generator",
	isNativeError: (value) => value instanceof Error,
	isProxy: () => false,
	isTypedArray: (value) => ArrayBuffer.isView(value) && !(value instanceof DataView),
};

for (const name of [
	"ArrayBuffer", "BigInt64Array", "BigUint64Array", "DataView", "Date", "Float32Array", "Float64Array",
	"GeneratorFunction", "Int16Array", "Int32Array", "Int8Array", "Map", "Promise", "RegExp", "Set",
	"SharedArrayBuffer", "Uint16Array", "Uint32Array", "Uint8Array", "Uint8ClampedArray", "WeakMap", "WeakSet",
]) {
	types[`is${name}`] = (value) => tag(value) === name;
}

module.exports = {
	callbackify,
	debug: () => () => {},
	debuglog: () => Object.assign(() => {}, { enabled: false }),
	/** 非推奨の警告は出さず、関数をそのまま返す。 */
	deprecate: (work) => work,
	format,
	/** 古い書き方の継承をつなぐ。 */
	inherits(child, parent) {
		child.super_ = parent;
		Object.setPrototypeOf(child.prototype, parent.prototype);
	},
	inspect,
	isArray: Array.isArray,
	isBoolean: (value) => typeof value === "boolean",
	isBuffer: (value) => value instanceof Uint8Array && typeof value.readUInt8 === "function",
	isDate: types.isDate,
	isDeepStrictEqual: (a, b) => isDeepStrictEqual(a, b),
	isError: (value) => value instanceof Error,
	isFunction: (value) => typeof value === "function",
	isNull: (value) => value === null,
	isNullOrUndefined: (value) => value === null || value === undefined,
	isNumber: (value) => typeof value === "number",
	isObject: (value) => typeof value === "object" && value !== null,
	isPrimitive: (value) => value === null || !/^(?:object|function)$/.test(typeof value),
	isRegExp: types.isRegExp,
	isString: (value) => typeof value === "string",
	isSymbol: (value) => typeof value === "symbol",
	isUndefined: (value) => value === undefined,
	promisify,
	stripVTControlCharacters: (text) => text.replace(/\u001b\[[0-9;]*[A-Za-z]/g, ""),
	styleText: (_, text) => text,
	types,
	/** 使うときだけ読めるよう、Node.js と同じ名前で全体の値を返す。 */
	get TextEncoder() {
		require("ruvo-web:text");
		return globalThis.TextEncoder;
	},
	get TextDecoder() {
		require("ruvo-web:text");
		return globalThis.TextDecoder;
	},
};
