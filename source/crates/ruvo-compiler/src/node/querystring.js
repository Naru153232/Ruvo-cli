// Node.js の querystring。`a=1&b=2` と、名前ごとの値を変換する。
"use strict";

/** encodeURIComponent が残す記号のうち、Node.js と違うものはない。 */
const escape = (text) => encodeURIComponent(text);

/** 読めない `%XX` は、そのまま残す。 */
function unescape(text) {
	try {
		return decodeURIComponent(text);
	} catch {
		return text;
	}
}

/** 同じ名前が続けば、値を配列にまとめる。 */
function parse(text, separator = "&", equals = "=", { maxKeys = 1000, decodeURIComponent: decode = unescape } = {}) {
	const result = Object.create(null);

	if (typeof text !== "string" || !text) {
		return result;
	}

	for (const item of text.split(separator).slice(0, maxKeys || undefined)) {
		if (!item) {
			continue;
		}

		const at = item.indexOf(equals);
		const [name, value] = (at < 0 ? [item, ""] : [item.slice(0, at), item.slice(at + equals.length)])
			.map((part) => decode(part.replace(/\+/g, " ")));

		result[name] = name in result ? [result[name], value].flat() : value;
	}

	return result;
}

/** 文字列、数、真偽値だけを値として書く。 */
function stringify(values, separator = "&", equals = "=", { encodeURIComponent: encode = escape } = {}) {
	const show = (value) => (["string", "number", "bigint", "boolean"].includes(typeof value) ? String(value) : "");

	return Object.entries(values ?? {})
		.flatMap(([name, value]) => [value].flat().map((item) => `${encode(name)}${equals}${encode(show(item))}`))
		.join(separator);
}

module.exports = { parse, decode: parse, stringify, encode: stringify, escape, unescape };
