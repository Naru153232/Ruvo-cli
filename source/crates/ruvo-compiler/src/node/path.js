// Node.js の path のうち、POSIX の区切りの操作を用意する。ファイルには触れない。
"use strict";

// "." と ".." と重なる区切りをまとめる。
function normalize(path) {
	var absolute = path.charAt(0) === "/";
	var parts = [];

	path.split("/").forEach(function (part) {
		if (part === "" || part === ".") {
			return;
		}

		if (part === ".." && parts.length && parts[parts.length - 1] !== "..") {
			parts.pop();
		} else if (part !== ".." || !absolute) {
			parts.push(part);
		}
	});

	var joined = (absolute ? "/" : "") + parts.join("/");

	// 末尾の区切りは残す。
	return joined ? joined + (joined !== "/" && /[^/]\/$/.test(path) ? "/" : "") : ".";
}

// 部分をつないで整える。
function join() {
	return normalize(Array.prototype.filter.call(arguments, Boolean).join("/"));
}

// 右から順に、絶対パスになるまでつなぐ。
function resolve() {
	var result = "";

	for (var i = arguments.length - 1; i >= 0 && result.charAt(0) !== "/"; i--) {
		if (arguments[i]) {
			result = result ? arguments[i] + "/" + result : arguments[i];
		}
	}

	return normalize(result.charAt(0) === "/" ? result : "/" + result).replace(/(.)\/$/, "$1");
}

// 最後の区切りより前を返す。
function dirname(path) {
	var index = path.replace(/\/+$/, "").lastIndexOf("/");

	return index < 0 ? (path.charAt(0) === "/" ? "/" : ".") : path.slice(0, index) || "/";
}

// 最後の名前を返す。末尾が suffix なら取り除く。
function basename(path, suffix) {
	var name = path.replace(/\/+$/, "").split("/").pop();

	return suffix && name.endsWith(suffix) ? name.slice(0, -suffix.length) : name;
}

// 最後の名前の拡張子を返す。
function extname(path) {
	var name = basename(path);
	var index = name.lastIndexOf(".");

	return index > 0 && name !== ".." ? name.slice(index) : "";
}

// from から to への相対パスを返す。
function relative(from, to) {
	var a = resolve(from).split("/").filter(Boolean);
	var b = resolve(to).split("/").filter(Boolean);
	var same = 0;

	while (same < a.length && same < b.length && a[same] === b[same]) {
		same++;
	}

	return a.slice(same).map(function () {
		return "..";
	}).concat(b.slice(same)).join("/");
}

// 名前と場所に分ける。
function parse(path) {
	var base = basename(path);
	var ext = extname(path);
	var root = path.charAt(0) === "/" ? "/" : "";
	var dir = dirname(path);

	return {
		root: root,
		dir: dir === "." && !/^\.\//.test(path) ? "" : dir,
		base: base,
		ext: ext,
		name: ext ? base.slice(0, -ext.length) : base,
	};
}

// 分けた部分をつなぐ。
function format(parts) {
	var dir = parts.dir || parts.root || "";
	var base = parts.base || (parts.name || "") + (parts.ext || "");

	return dir ? (dir === parts.root ? dir + base : dir + "/" + base) : base;
}

module.exports = {
	sep: "/",
	delimiter: ":",
	normalize: normalize,
	join: join,
	resolve: resolve,
	dirname: dirname,
	basename: basename,
	extname: extname,
	relative: relative,
	parse: parse,
	format: format,
	isAbsolute: function (path) {
		return path.charAt(0) === "/";
	},
};
module.exports.posix = module.exports;
module.exports.win32 = module.exports;
