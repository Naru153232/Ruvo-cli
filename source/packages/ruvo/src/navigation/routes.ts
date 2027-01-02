// 画面の宣言を照合し、URL とパラメータを相互変換する。DOM の URL API は使わない。
import { message } from "ruvo/messages";
import { Fragment } from "ruvo/jsx-runtime";
import type { Child, Component, Style } from "ruvo/jsx-runtime";
import { styleText } from "ruvo/props";

export type Path = `/${string}`;

/** タブだけを使うアプリに Router やブラウザの履歴を読み込まずに済むよう、Router 側が登録する。 */
export type TabRouter = {
	readonly selected: string | undefined;
	declare(paths: readonly string[]): () => void;
	select(next: string): void;
};
export const tabRouters = new WeakMap<Component, TabRouter>();

type Name<S extends string> = S extends `:${infer N}` ? N : never;
type Names<P extends string> = P extends `${infer Part}/${infer Tail}`
	? Name<Part> | Names<Tail> : Name<P>;

/** 例えば /books/:id の id は必須の文字列。 */
export type RouteParams<P extends string> = Readonly<
	Record<string extends P ? string : Names<P>, string>
>;
export type ArgumentsFor<P extends Path> = [Names<P>] extends [never]
	? [] : [params: RouteParams<P>];

export type Route<P extends string = string> = {
	readonly path: string;
	readonly pattern: P;
	readonly params: RouteParams<P>;
	readonly query: Readonly<Record<string, string>>;
	readonly active: boolean;
	/** 下に戻れる画面があるか。 */
	readonly canGoBack: boolean;
};

/** `default.css` に出入りの動きがある名前。向きは、新しい画面が現れる側。 */
const PRESETS = [
	"fade",
	"fade-left",
	"fade-right",
	"fade-top",
	"fade-bottom",
	"slide-left",
	"slide-right",
	"slide-top",
	"slide-bottom",
	"push-left",
	"push-right",
	"push-top",
	"push-bottom",
	"zoom",
	"zoom-out",
	"pop",
	"flip",
	"flip-up",
	"rotate",
] as const;

/**
 * 画面の出し方。React Native の `slide_from_right` などの名前も使える。
 * ほかの1語はアプリの CSS のクラス名、空白を含む文字列は CSS の `animation` の値として扱う。
 */
export type ScreenAnimation =
	| "default"
	| "none"
	| (typeof PRESETS)[number]
	| CustomScreenAnimation
	| "fade_from_bottom"
	| "slide_from_right"
	| "slide_from_left"
	| "slide_from_top"
	| "slide_from_bottom"
	| (string & {});

/** 動きの途中の形。`from`、`to`、`"50%"` のような位置に、その時のスタイルを書く。 */
export type ScreenKeyframes = { [at in "from" | "to" | `${number}%`]?: Style };

export type ScreenAnimationSpec = {
	/** 新しい画面が現れる動き。 */
	enter: ScreenKeyframes;
	/** 戻って消える動き。省略すると `enter` の逆。 */
	exit?: ScreenKeyframes;
	/** 追加するときの、前の画面の動き。省略すると動かさない。 */
	pushed?: ScreenKeyframes;
	/** 戻るときの、前の画面の動き。省略すると `pushed` の逆。 */
	returned?: ScreenKeyframes;
	/** 時間(ミリ秒)。`animationDuration` の指定が優先する。 */
	duration?: number;
	/** CSS の `animation-timing-function` の値。 */
	easing?: string;
};

/** `screenAnimation` が作る、`animation` に渡す値。 */
export type CustomScreenAnimation = {
	readonly name: string;
	readonly css: string;
	readonly duration?: number;
	readonly easing: string;
};

let created = 0;

/** 途中の形を `@keyframes` にする。`reverse` は時間の向きを逆にする。 */
function keyframesText(name: string, frames: ScreenKeyframes, reverse: boolean): string {
	const steps = Object.entries(frames).map(([key, style]) => {
		const at = key === "from" ? 0 : key === "to" ? 100 : Number.parseFloat(key);

		return `${reverse ? 100 - at : at}% { ${styleText(style)} }`;
	});

	return `@keyframes ${name} { ${steps.join(" ")} }`;
}

/**
 * TS で画面の動きを作る。CSS の `@keyframes` に一度だけ変換し、動かすのは Engine なので、
 * 毎フレームの JavaScript はない。部品の外で一度だけ呼ぶ。
 */
export function screenAnimation(spec: ScreenAnimationSpec): CustomScreenAnimation {
	const name = `ruvo-custom-${++created}`;
	const exit = spec.exit ?? spec.enter;
	const returned = spec.returned ?? spec.pushed;
	const rules = [
		keyframesText(`${name}-enter`, spec.enter, false),
		keyframesText(`${name}-exit`, exit, !spec.exit),
	];

	if (spec.pushed) {
		rules.push(keyframesText(`${name}-pushed`, spec.pushed, false));
	}

	if (returned) {
		rules.push(keyframesText(`${name}-returned`, returned, !spec.returned));
	}

	return { name, css: rules.join(" "), duration: spec.duration, easing: spec.easing ?? "ease-out" };
}

/**
 * アプリの CSS で作る動きの名前か。`animation="lift"` は `.ruvo-screen-lift` などのクラスになる。
 * 空白を含む指定は、CSS の `animation` の値として扱う。
 */
export function screenClassName(animation: string): boolean {
	return animation !== "default" && animation !== "none" && /^[A-Za-z_][\w-]*$/.test(animation);
}

/** 指定が用意した動きなら、その名前を返す。`slide_from_right` と `slide-right` は同じ。 */
export function screenPreset(animation: string): string | undefined {
	const name = animation.replace(/_/g, "-").replace("-from-", "-");

	return (PRESETS as readonly string[]).includes(name) ? name : undefined;
}

type ScreenProps<P extends Path> = {
	path: P;
	component: Component<Route<NoInfer<P>>>;
	animation?: ScreenAnimation;
	/** 画面の出入りにかける時間(ミリ秒)。 */
	animationDuration?: number;
	/** 端から指を動かして戻れるか。省略すると iOS だけ戻れる。 */
	gestureEnabled?: boolean;
};

/** Router の直下で、パスと表示するコンポーネントを結び付ける。 */
export function Screen<const P extends Path>(_props: ScreenProps<P>): never {
	throw new Error(message("routes.outside"));
}

type Segment = { literal: string } | { name: string };
export type Definition = {
	pattern: string;
	component: Component;
	animation?: ScreenAnimation;
	animationDuration?: number;
	gestureEnabled?: boolean;
	parts: Segment[];
	score: string;
};
export type Match = {
	definition: Definition;
	path: string;
	params: Route["params"];
	query: Route["query"];
};

const FORBIDDEN = /[\u0000-\u001f\u007f\\]/;

/** 区切りを分けてから復号する。%2F を含む値も 1 区間として扱う。 */
function decode(value: string): string {
	const result = decodeURIComponent(value);

	if (FORBIDDEN.test(result)) {
		throw new RangeError(message("routes.character"));
	}

	return result;
}

/** 絶対パスの各区間を調べる。上位階層や空の区間は許可しない。 */
function segments(path: string): string[] {
	if (!path.startsWith("/") || /[?#]/.test(path)) {
		throw new RangeError(message("routes.invalid"));
	}

	if (path === "/") {
		return [];
	}

	const parts = path.slice(1).split("/").map(decode);

	if (parts.some((part) => !part || part === "." || part === "..")) {
		throw new RangeError(message("routes.segment"));
	}

	return parts;
}

/** 変数名の誤りや同じ名前の繰り返しを宣言時に知らせる。 */
function patternParts(pattern: string): Segment[] {
	const names = new Set<string>();

	return segments(pattern).map((part) => {
		if (!part.startsWith(":")) {
			return { literal: part };
		}

		const name = part.slice(1);

		if (!/^[a-zA-Z_][a-zA-Z_0-9]*$/.test(name) || names.has(name)) {
			throw new RangeError(message("routes.param_name"));
		}

		names.add(name);
		return { name };
	});
}

/** 引数を必ず 1 区間ずつ符号化し、不足した名前や余分な名前も検出する。 */
export function formatPath(pattern: string, params?: Readonly<Record<string, string>>): string {
	if (!params) {
		if (pattern.split("?")[0].split("/").some((part) => part.startsWith(":"))) {
			throw new TypeError(message("routes.no_params"));
		}

		return pattern;
	}

	let used = 0;
	const parts = patternParts(pattern).map((part) => {
		if ("literal" in part) {
			return part.literal;
		}

		if (!Object.prototype.hasOwnProperty.call(params, part.name)
			|| typeof params[part.name] !== "string") {
			throw new TypeError(message("routes.missing_param", part.name));
		}

		used++;
		return params[part.name];
	});

	if (used !== Object.keys(params).length) {
		throw new TypeError(message("routes.extra"));
	}

	return "/" + parts.map(encodeURIComponent).join("/");
}

/** 宣言の順序によらず同じ深さの固定文字列を変数より優先する。 */
export function definitions(children: Child): Definition[] {
	const result: Definition[] = [];
	const known = new Set<string>();

	/** 条件付きの画面、配列、フラグメントを宣言順に展開する。 */
	function add(child: Child): void {
		if (child == null || typeof child === "boolean") {
			return;
		}

		if (Array.isArray(child)) {
			return child.forEach(add);
		}

		if (typeof child === "object" && child.type === Fragment) {
			return add(child.props.children);
		}

		if (typeof child !== "object" || child.type !== Screen) {
			throw new TypeError(message("routes.child"));
		}

		const { path, component, animation, animationDuration, gestureEnabled } = child.props;

		if (typeof path !== "string" || typeof component !== "function") {
			throw new TypeError(message("routes.props"));
		}

		const parts = patternParts(path);
		const key = JSON.stringify(parts.map((part) => "literal" in part ? part.literal : null));

		if (known.has(key)) {
			throw new RangeError(message("routes.duplicate", path));
		}

		known.add(key);
		const score = parts.map((part) => "literal" in part ? "1" : "0").join("");

		result.push({
			pattern: path, component, animation, animationDuration, gestureEnabled, parts, score,
		});
	}
	add(children);

	if (!result.length) {
		throw new RangeError(message("routes.empty"));
	}

	return result.sort((a, b) => a.score < b.score ? 1 : a.score === b.score ? 0 : -1);
}

/** クエリは同名の最後の値を使用する。プロトタイプのない辞書で受け取る。 */
function readQuery(search: string): Record<string, string> {
	const query: Record<string, string> = Object.create(null);

	for (const pair of search.split("&")) {
		if (!pair) {
			continue;
		}

		const [name, ...value] = pair.replace(/\+/g, " ").split("=");

		query[decode(name)] = decode(value.join("="));
	}

	return query;
}

/** 外部 URL や保存された履歴は、登録済みの画面と一致する場合だけ受け入れる。 */
export function match(routes: Definition[], input: string): Match | undefined {
	if (typeof input !== "string" || input.length > 4096 || input.includes("#")) {
		return;
	}

	try {
		const [raw, ...search] = input.split("?");
		const parts = segments(raw);
		const definition = routes.find((item) => item.parts.length === parts.length
			&& item.parts.every((part, i) => "name" in part || parts[i] === part.literal));

		if (!definition) {
			return;
		}

		const params: Record<string, string> = Object.create(null);

		definition.parts.forEach((part, i) => {
			if ("name" in part) {
				params[part.name] = parts[i];
			}
		});
		const query = readQuery(search.join("?"));
		const pairs = Object.entries(query)
			.map(([k, v]) => encodeURIComponent(k) + "=" + encodeURIComponent(v));
		const suffix = pairs.length ? "?" + pairs.join("&") : "";
		const path = "/" + parts.map(encodeURIComponent).join("/") + suffix;

		if (path.length > 4096) {
			return;
		}

		return { definition, path, params: Object.freeze(params), query: Object.freeze(query) };
	} catch {
		return;
	}
}

/**
 * OS から届くリンクによくある末尾の `/`、`#...`、パスのないクエリを、画面のパスへ直す。
 * `#/` で始まる部分は、Web 版の画面のパスとして使う。
 */
function trimLink(rest: string): string {
	const hashed = /^\/?#\//.exec(rest);
	const value = hashed ? rest.slice(hashed[0].length - 1) : rest.split("#")[0];
	const start = value.indexOf("?");
	const path = start < 0 ? value : value.slice(0, start);
	const query = start < 0 ? "" : value.slice(start);

	return (path.length > 1 && path.endsWith("/") ? path.slice(0, -1) : path || "/") + query;
}

/** 外部のリンクは、アプリが許可した接頭辞とパスの境界が一致する場合だけ解決する。 */
export function linkPath(url: string, prefixes: readonly string[]): string | undefined {
	if (typeof url !== "string") {
		return;
	}

	if (url.startsWith("/")) {
		return url;
	}

	if (url.startsWith("#/")) {
		return url.slice(1);
	}

	for (const prefix of prefixes) {
		if (!/^[A-Za-z][A-Za-z0-9+.-]*:\/\/[^/?#\\\s]+(?:\/[^?#\\\s]+)*$/.test(prefix)) {
			continue;
		}

		const rest = url.slice(prefix.length);

		if (!url.startsWith(prefix) || (rest && !"/?#".includes(rest[0]))) {
			continue;
		}

		return trimLink(rest);
	}

	return;
}
