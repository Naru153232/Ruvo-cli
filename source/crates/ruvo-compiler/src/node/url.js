// Node.js の url。古い parse と format と、標準の URL を用意する。
"use strict";
require("ruvo-web:url");
const querystring = require("ruvo-node:querystring");

/** `parse` が返す部分。書かれていない部分は null。 */
function Url() {
	Object.assign(this, {
		protocol: null, slashes: null, auth: null, host: null, port: null, hostname: null, hash: null,
		search: null, query: null, pathname: null, path: null, href: null,
	});
}

/** 正しい URL でなくても、書かれた部分に分ける。 */
function parse(source, parseQuery = false, slashesDenoteHost = false) {
	if (source instanceof Url) {
		return source;
	}

	const result = new Url();
	const text = String(source).trim();
	const [, protocol, slashes, rest] = /^([a-z][a-z0-9+.-]*:)?(\/\/)?(.*)$/is.exec(text);
	let tail = rest;

	result.protocol = protocol?.toLowerCase() ?? null;

	// `mailto:` などは、`//` がなくても宛先を持つ。
	const isAddress = !slashes && result.protocol && !/^(?:https?|ftp|gopher|file|wss?|javascript):$/.test(result.protocol);

	if (isAddress || (slashes && (protocol || slashesDenoteHost))) {
		const end = rest.search(/[/?#\\]/);
		const authority = end < 0 ? rest : rest.slice(0, end);
		const at = authority.lastIndexOf("@");
		const [, hostname, port] = /^(\[[^\]]*\]|[^:]*)(?::(\d*))?/.exec(authority.slice(at + 1));

		tail = end < 0 ? "" : rest.slice(end);
		result.slashes = slashes ? true : null;
		result.auth = at < 0 ? null : decodeURIComponent(authority.slice(0, at));
		result.port = port || null;
		result.hostname = hostname.replace(/^\[|\]$/g, "").toLowerCase();
		result.host = hostname.toLowerCase() + (port ? `:${port}` : "");
	} else if (slashes) {
		tail = slashes + rest;
	}

	const [, pathname, search, hash] = /^([^?#]*)(\?[^#]*)?(#.*)?$/s.exec(tail);

	result.hash = hash ?? null;
	result.search = search ?? (parseQuery ? "" : null);
	result.query = parseQuery ? querystring.parse(search?.slice(1) ?? "") : (search?.slice(1) ?? null);
	result.pathname = pathname || (result.slashes && result.hostname ? "/" : null);
	result.path = result.pathname || search ? `${result.pathname ?? ""}${search ?? ""}` : null;
	result.href = format(result);
	return result;
}

/** 部分をつないで文字列にする。 */
function format(source) {
	if (typeof source === "string") {
		return parse(source).href;
	}

	if (source instanceof URL) {
		return source.href;
	}

	const { protocol, auth, hostname, port, hash, pathname } = source;
	const scheme = protocol ? (protocol.endsWith(":") ? protocol : `${protocol}:`) : "";
	const host = source.host ?? (hostname
		? `${hostname.includes(":") ? `[${hostname}]` : hostname}${port ? `:${port}` : ""}` : "");
	const query = source.search
		?? (source.query && typeof source.query === "object" ? querystring.stringify(source.query) : "");
	const slashes = source.slashes || (host && (!scheme || /^(?:https?|ftp|file|wss?):$/.test(scheme)));
	const user = auth ? `${encodeURIComponent(auth).replace(/%3A/i, ":")}@` : "";
	const path = pathname && slashes && host && !pathname.startsWith("/") ? `/${pathname}` : (pathname ?? "");

	return scheme + (slashes ? "//" : "") + (host ? user + host : "")
		+ path.replace(/[?#]/g, encodeURIComponent)
		+ (query ? (query.startsWith("?") ? query : `?${query}`) : "")
		+ (hash ? (hash.startsWith("#") ? hash : `#${hash}`) : "");
}

/** 相対の URL を `from` からたどる。 */
function resolve(from, to) {
	const base = new URL(from, "resolve://");
	const result = new URL(to, base);

	return result.protocol === "resolve:"
		? result.pathname + result.search + result.hash
		: result.href;
}

module.exports = {
	Url,
	parse,
	format,
	resolve,
	resolveObject: (from, to) => parse(resolve(typeof from === "string" ? from : format(from), to)),
	URL,
	URLSearchParams,
	domainToASCII: (name) => URL.parse(`https://${name}`)?.hostname ?? "",
	domainToUnicode: (name) => name,
	fileURLToPath: (url) => decodeURIComponent(new URL(url).pathname),
	pathToFileURL: (path) => new URL(`file://${encodeURI(path).replace(/[?#]/g, encodeURIComponent)}`),
	/** http の依頼に渡す形にする。 */
	urlToHttpOptions: (url) => ({
		protocol: url.protocol, hostname: url.hostname, port: url.port, hash: url.hash, search: url.search,
		pathname: url.pathname, path: `${url.pathname}${url.search}`, href: url.href,
	}),
};
