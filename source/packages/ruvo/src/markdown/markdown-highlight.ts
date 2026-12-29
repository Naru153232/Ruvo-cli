// `ruvo/markdown` のコードの色分け。よく使う言語を、コメント、文字列、予約語などに分ける。
// 文法を厳密には読まないので、色が合わない所があっても、文字は変えない。

/** [文字, 色の種類] の並び。種類がない所は地の色。 */
export type MarkdownToken = [string] | [string, string];

type Language = {
	/** 先頭の位置から調べる正規表現と、色の種類。 */
	rules: [RegExp, string | null][];
	words?: Set<string>;
	types?: Set<string>;
	/** 予約語の大文字と小文字を区別しない。 */
	ignoreCase?: boolean;
};

/** 空白で区切った語の集まり。 */
function set(words: string): Set<string> {
	return new Set(words.split(" "));
}

const SLASH: [RegExp, string][] = [
	[/\/\/.*/y, "comment"],
	[/\/\*[\s\S]*?(?:\*\/|$)/y, "comment"],
];
const HASH: [RegExp, string][] = [[/(?<![^\s])#.*/y, "comment"]];
const STRINGS: [RegExp, string][] = [
	[/"(?:\\[\s\S]|[^"\\\n])*"?/y, "string"],
	[/'(?:\\[\s\S]|[^'\\\n])*'?/y, "string"],
];
const NUMBER: [RegExp, string] = [/(?<![\w$])(?:0[xXbBoO][\da-fA-F_]+|\d[\d_]*(?:\.\d+)?(?:[eE][+-]?\d+)?)[a-z0-9]*/y, "number"];
const PUNCT: [RegExp, string] = [/[{}()[\];,.:?!<>=+\-*/%&|^~@]+?/y, "punct"];

/** C に似た言語の規則。 */
function clike(words: string, types = "", extra: [RegExp, string | null][] = []): Language {
	return { rules: [...SLASH, ...extra, ...STRINGS, NUMBER, PUNCT], words: set(words), types: set(types) };
}

const script = clike(
	"abstract as async await break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in instanceof interface keyof let new null of private protected public readonly return satisfies set static super switch this throw true try type typeof undefined var void while yield",
	"string number boolean object unknown never any bigint symbol",
	[[/`(?:\\[\s\S]|[^`\\])*`?/y, "string"]],
);

// JSX のタグ名と属性名。
script.rules.unshift([/<\/?(?=[A-Za-z>])[\w.-]*/y, "tag"], [/(?<=\s)[a-zA-Z][\w-]*(?==[{"'])/y, "attr"]);

const shell: Language = {
	rules: [
		...HASH,
		...STRINGS,
		[/\$(?:\w+|\{[^}\n]*\}?)/y, "type"],
		[/(?<=^[ \t]*|[;&|]\s*|\$\s)[A-Za-z_][\w.-]*(?![\w=.-])/my, "function"],
		[/(?<=\s)--?[\w-]+/y, "attr"],
		NUMBER,
		PUNCT,
	],
	words: set("case do done elif else esac export fi for function if in local return then until while"),
};

const markup: Language = {
	rules: [
		[/<!--[\s\S]*?(?:-->|$)/y, "comment"],
		[/<\/?[A-Za-z][\w:.-]*|\/?>/y, "tag"],
		[/(?<=\s)[^\s"'<>\/=]+(?==)/y, "attr"],
		[/(?<==)(?:"[^"]*"?|'[^']*'?)/y, "string"],
	],
};

const styles: Language = {
	rules: [
		SLASH[1]!,
		...STRINGS,
		[/@[\w-]+/y, "keyword"],
		[/(?<![\w-])--[\w-]+|(?<=[{;]\s*|^[ \t]*)[a-z-]+(?=\s*:[^{]*(?:;|}|$))/my, "attr"],
		[/#[\da-fA-F]{3,8}\b|(?<![\w-])-?\d*\.?\d+(?:[a-z]+|%)?/y, "number"],
		[/[\w-]+(?=\()/y, "function"],
		[/[.#]?[A-Za-z_][\w-]*(?=[^{};]*\{)/y, "tag"],
		PUNCT,
	],
};

const data: Language = {
	rules: [
		...SLASH,
		[/"(?:\\[\s\S]|[^"\\\n])*"(?=\s*:)/y, "attr"],
		...STRINGS,
		NUMBER,
		PUNCT,
	],
	words: set("true false null"),
};

const config: Language = {
	rules: [
		...HASH,
		[/(?<=^[ \t]*(?:- )?)[\w."-]+(?=[ \t]*[:=])/my, "attr"],
		[/(?<=^[ \t]*)\[[^\]\n]*\]/my, "tag"],
		...STRINGS,
		NUMBER,
		PUNCT,
	],
	words: set("true false null yes no on off"),
};

const diff: Language = {
	rules: [
		[/^@@.*/my, "keyword"],
		[/^\+.*/my, "string"],
		[/^-.*/my, "tag"],
		[/.+/y, null],
	],
};

const python: Language = {
	rules: [
		...HASH,
		[/[rbfu]{0,2}(?:"""[\s\S]*?(?:"""|$)|'''[\s\S]*?(?:'''|$))/y, "string"],
		...STRINGS,
		[/@[\w.]+/y, "attr"],
		NUMBER,
		PUNCT,
	],
	words: set("and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield match case"),
	types: set("int str float bool list dict set tuple bytes object"),
};

const sql: Language = {
	rules: [[/--.*/y, "comment"], SLASH[1]!, ...STRINGS, NUMBER, PUNCT],
	words: set("select from where insert into values update delete create table drop alter join left right inner outer on group by order having limit offset as and or not null is in like between distinct union index primary key foreign references default unique"),
	types: set("integer int text real blob varchar boolean date timestamp numeric"),
	ignoreCase: true,
};

const rust = clike(
	"as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while",
	"bool char f32 f64 i8 i16 i32 i64 i128 isize str u8 u16 u32 u64 u128 usize String Vec Option Result Box",
	[[/#!?\[[^\]\n]*\]?/y, "attr"]],
);
const swift = clike(
	"actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough false fileprivate for func guard if import in init inout internal is let nil open operator private protocol public repeat rethrows return self Self some static struct subscript super switch throw throws true try typealias var weak where while",
	"Bool Character Double Float Int String Void Array Dictionary Optional",
);
const java = clike(
	"abstract as assert break case catch class companion const continue data default do else enum extends final finally for fun if implements import in instanceof interface is native new null object override package private protected public return sealed static super suspend switch synchronized this throw throws transient try val var void volatile when while true false",
	"boolean byte char double float int long short String Int Long Boolean Unit",
	[[/@[\w.]+/y, "attr"]],
);
const cpp = clike(
	"alignas auto break case catch class const constexpr continue default delete do else enum explicit extern false final for friend goto if inline mutable namespace new noexcept nullptr operator override private protected public register return signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual volatile while",
	"bool char double float int long short void size_t uint8_t uint32_t int32_t uint64_t int64_t",
	[[/(?<=^[ \t]*)#\s*\w+/my, "keyword"]],
);
const go = clike(
	"break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var true false nil",
	"bool byte error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint32 uint64",
	[[/`[^`]*`?/y, "string"]],
);

const LANGUAGES: Record<string, Language> = {
	ts: script, tsx: script, js: script, jsx: script, mjs: script, cjs: script, typescript: script, javascript: script,
	sh: shell, bash: shell, shell: shell, zsh: shell, console: shell, powershell: shell, ps1: shell,
	html: markup, xml: markup, svg: markup, plist: markup, vue: markup,
	css: styles, scss: styles,
	json: data, jsonc: data, json5: data,
	yaml: config, yml: config, toml: config, ini: config, env: config,
	diff, patch: diff,
	python, py: python,
	sql,
	rust, rs: rust,
	swift,
	java, kotlin: java, kt: java,
	c: cpp, cpp, "c++": cpp, h: cpp, objc: cpp,
	go, golang: go,
};

// 1 文字ずつ調べるので、大きすぎるコードは色を付けない。
const LIMIT = 50_000;

/** コードを色の種類ごとに区切る。知らない言語は全体を 1 つにする。 */
export function highlightCode(code: string, lang: string): MarkdownToken[] {
	const language = LANGUAGES[lang.toLowerCase()];

	if (!language || code.length > LIMIT) {
		return [[code]];
	}

	const out: MarkdownToken[] = [];
	const word = /[A-Za-z_$][\w$]*/y;

	const push = (text: string, kind: string | null | undefined) => {
		const last = out[out.length - 1];

		if (last && last[1] === (kind ?? undefined)) {
			last[0] += text;
		} else {
			out.push(kind ? [text, kind] : [text]);
		}
	};

	let at = 0;

	outer: while (at < code.length) {
		for (const [pattern, kind] of language.rules) {
			pattern.lastIndex = at;

			const found = pattern.exec(code);

			if (found?.[0]) {
				push(found[0], kind);
				at = pattern.lastIndex;

				continue outer;
			}
		}

		word.lastIndex = at;

		const found = word.exec(code)?.[0];

		if (found) {
			const key = language.ignoreCase ? found.toLowerCase() : found;
			const next = code.slice(at + found.length).trimStart()[0];
			const kind = language.words?.has(key)
				? "keyword"
				: language.types?.has(key)
					? "type"
					: next === "("
						? "function"
						: language.words && /^[A-Z][a-z]/.test(found)
							? "type"
							: null;

			push(found, kind);
			at += found.length;
		} else {
			push(code[at]!, null);
			at++;
		}
	}

	return out;
}
