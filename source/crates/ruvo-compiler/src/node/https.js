// Node.js の https。http と同じ処理で、宛先の形式を省いたときの既定だけを変える。
"use strict";
const http = require("ruvo-node:http");

/** 設定だけを渡した依頼に、https の既定を補う。 */
function request(input, ...rest) {
	const isAddress = typeof input === "string" || input instanceof URL;

	return http.request(isAddress ? input : { ...input, protocol: input.protocol ?? "https:" }, ...rest);
}

module.exports = {
	...http,
	request,
	get(...args) {
		return request(...args).end();
	},
};
