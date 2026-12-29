// Node.js の assert。条件が成り立たなければ AssertionError を投げる。
"use strict";
const { inspect, isDeepStrictEqual } = require("ruvo-node:util");

class AssertionError extends Error {
	constructor({ message, actual, expected, operator } = {}) {
		super(message ?? `${inspect(actual)} ${operator} ${inspect(expected)}`);
		this.name = "AssertionError";
		this.code = "ERR_ASSERTION";
		this.generatedMessage = message === undefined;
		Object.assign(this, { actual, expected, operator });
	}
}

/** 利用者が渡した例外は、そのまま投げる。 */
function check(passed, message, details) {
	if (!passed) {
		throw message instanceof Error ? message : new AssertionError({ message, ...details });
	}
}

/** `==` で比べる、ゆるい一致。 */
function loose(a, b) {
	if (typeof a !== "object" || typeof b !== "object" || !a || !b) {
		return a == b || (a !== a && b !== b);
	}

	const keys = Object.keys(a);

	return isDeepStrictEqual(a, b)
		|| (keys.length > 0 && keys.length === Object.keys(b).length && keys.every((key) => loose(a[key], b[key])));
}

/** 例外が、指定した型、正規表現、内容に合うか。 */
function matches(error, expected) {
	if (expected === undefined || typeof expected === "string") {
		return true;
	}

	if (expected instanceof RegExp) {
		return expected.test(String(error));
	}

	if (typeof expected === "function") {
		return error instanceof expected || (!(expected.prototype instanceof Error) && expected !== Error && expected(error) === true);
	}

	return Object.keys(expected).every((key) =>
		(expected[key] instanceof RegExp ? expected[key].test(error[key]) : isDeepStrictEqual(error[key], expected[key])));
}

const assert = (value, message) => check(value, message, { actual: value, expected: true, operator: "==" });
/** 二つの値を比べる関数を作る。 */
const compare = (operator, test) => (actual, expected, message) =>
	check(test(actual, expected), message, { actual, expected, operator });

Object.assign(assert, {
	AssertionError,
	ok: assert,
	equal: compare("==", (a, b) => a == b || (a !== a && b !== b)),
	notEqual: compare("!=", (a, b) => a != b),
	strictEqual: compare("strictEqual", Object.is),
	notStrictEqual: compare("notStrictEqual", (a, b) => !Object.is(a, b)),
	deepEqual: compare("deepEqual", loose),
	notDeepEqual: compare("notDeepEqual", (a, b) => !loose(a, b)),
	deepStrictEqual: compare("deepStrictEqual", isDeepStrictEqual),
	notDeepStrictEqual: compare("notDeepStrictEqual", (a, b) => !isDeepStrictEqual(a, b)),
	match: compare("match", (text, pattern) => pattern.test(text)),
	doesNotMatch: compare("doesNotMatch", (text, pattern) => !pattern.test(text)),
	fail(message = "Failed") {
		check(false, message, { operator: "fail" });
	},
	ifError(value) {
		if (value !== null && value !== undefined) {
			throw value;
		}
	},
	throws(work, expected, message) {
		let thrown = null;

		try {
			work();
		} catch (error) {
			thrown = { error };
		}

		check(thrown, typeof expected === "string" ? expected : (message ?? "Missing expected exception."), { operator: "throws" });

		if (!matches(thrown.error, expected)) {
			throw thrown.error;
		}
	},
	doesNotThrow(work) {
		work();
	},
	async rejects(work, expected, message) {
		let thrown = null;

		try {
			await (typeof work === "function" ? work() : work);
		} catch (error) {
			thrown = { error };
		}

		check(thrown, message ?? "Missing expected rejection.", { operator: "rejects" });

		if (!matches(thrown.error, expected)) {
			throw thrown.error;
		}
	},
	async doesNotReject(work) {
		await (typeof work === "function" ? work() : work);
	},
});
assert.strict = Object.assign((...args) => assert(...args), assert, {
	equal: assert.strictEqual, notEqual: assert.notStrictEqual,
	deepEqual: assert.deepStrictEqual, notDeepEqual: assert.notDeepStrictEqual,
});
assert.strict.strict = assert.strict;

module.exports = assert;
