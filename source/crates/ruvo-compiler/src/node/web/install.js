// ブラウザ標準の機能を、ないホストにだけ用意する。ブラウザ自身の実装は置き換えない。

/** まだない名前だけを、標準の機能と同じく列挙されない値として置く。 */
export function install(values) {
	for (const [name, value] of Object.entries(values)) {
		if (globalThis[name] === undefined) {
			Object.defineProperty(globalThis, name, { value, writable: true, configurable: true });
		}
	}
}

/** 標準の名前を持つ例外を作る。DOMException を読み込んでいなければ Error で代える。 */
export function failure(message, name) {
	if (globalThis.DOMException) {
		return new DOMException(message, name);
	}

	const error = new Error(message);

	error.name = name;
	return error;
}
