// ruvo/rn-style。React Native の style を、Engine が読む CSS の宣言に直す。
import { getViewport } from "ruvo/app";
import { Platform } from "ruvo/environment";
import type { Style } from "ruvo/jsx-runtime";
import { localeDirection, systemLocale } from "ruvo/locale";

/** 配列や偽の値を含む、React Native の style。 */
export type StyleProp<T = Record<string, unknown>> =
	Style | false | null | undefined | T | readonly StyleProp<T>[];

/** 型定義が参照する、React Native の style の名前。値は実行時に CSS へ直す。 */
export type ViewStyle = Record<string, any>;
export type TextStyle = Record<string, any>;
export type ImageStyle = Record<string, any>;

type Flat = Record<string, any>;

/** 後に展開するほど勝つ順。同じ辺は、個別の指定が軸の指定より、軸の指定が一括の指定より勝つ。 */
const AXES: Record<string, readonly string[]> = {
	marginHorizontal: ["marginLeft", "marginRight"],
	marginVertical: ["marginTop", "marginBottom"],
	paddingHorizontal: ["paddingLeft", "paddingRight"],
	paddingVertical: ["paddingTop", "paddingBottom"],
};

const SHORTHANDS = ["margin", "padding", "flex", "borderWidth", "borderRadius", "borderColor"];

/** CSS にないので、個別に変換するか捨てる指定。 */
const HANDLED = new Set([
	"shadowColor", "shadowOffset", "shadowOpacity", "shadowRadius", "elevation",
	"textShadowColor", "textShadowOffset", "textShadowRadius",
	"includeFontPadding", "textAlignVertical", "borderCurve",
]);

/** 文字の向きが右から左の言語かどうか。 */
export function isRightToLeft(): boolean {
	return localeDirection(systemLocale() ?? "en") === "rtl";
}

/** 入れ子の配列を一つの指定にまとめる。後の指定が勝つ。 */
export function flattenStyle(style: unknown): Flat | undefined {
	if (!style || typeof style !== "object") {
		return undefined;
	}

	if (!Array.isArray(style)) {
		return style as Flat;
	}

	const result: Flat = {};

	for (const part of style) {
		Object.assign(result, flattenStyle(part));
	}

	return result;
}

/** 数値は px にする。 */
function px(value: unknown): string {
	return typeof value === "number" ? `${value}px` : String(value);
}

/** 色に不透明度を掛ける。 */
function fade(color: string, opacity: number): string {
	return opacity >= 1 ? color : `color-mix(in srgb, ${color} ${opacity * 100}%, transparent)`;
}

/** `transform` の配列を CSS の関数の並びにする。 */
function transformText(list: readonly Flat[]): string {
	const parts: string[] = [];

	for (const item of list) {
		for (const [name, value] of Object.entries(item)) {
			if (name === "matrix") {
				const matrix = value as number[];

				parts.push(`${matrix.length === 16 ? "matrix3d" : "matrix"}(${matrix.join(",")})`);
			} else if (name.startsWith("translate") || name === "perspective") {
				parts.push(`${name}(${px(value)})`);
			} else {
				parts.push(`${name}(${value})`);
			}
		}
	}

	return parts.length > 0 ? parts.join(" ") : "none";
}

/** 影の指定を `box-shadow` と `text-shadow` にする。 */
function shadows(flat: Flat, result: Flat): void {
	const { shadowColor, shadowOffset, shadowOpacity = 0, shadowRadius = 0, elevation } = flat;

	if (shadowOpacity > 0) {
		const color = fade(String(shadowColor ?? "black"), shadowOpacity);

		result.boxShadow =
			`${shadowOffset?.width ?? 0}px ${shadowOffset?.height ?? 0}px ${shadowRadius}px ${color}`;
	} else if (elevation > 0 && Platform.os === "android") {
		result.boxShadow = `0px ${elevation / 2}px ${elevation}px rgba(0,0,0,0.3)`;
	}

	if (flat.textShadowColor !== undefined) {
		const { width = 0, height = 0 } = flat.textShadowOffset ?? {};

		result.textShadow =
			`${width}px ${height}px ${flat.textShadowRadius ?? 0}px ${flat.textShadowColor}`;
	}
}

/** 書き出し先の名前。`start` と `end` は、文字の向きに合わせる。 */
function cssName(name: string): string {
	const rtl = isRightToLeft();
	const start = rtl ? "Right" : "Left";
	const end = rtl ? "Left" : "Right";

	switch (name) {
		case "start":
			return "insetInlineStart";
		case "end":
			return "insetInlineEnd";
		case "marginStart":
			return "marginInlineStart";
		case "marginEnd":
			return "marginInlineEnd";
		case "paddingStart":
			return "paddingInlineStart";
		case "paddingEnd":
			return "paddingInlineEnd";
		case "borderStartWidth":
			return `border${start}Width`;
		case "borderEndWidth":
			return `border${end}Width`;
		case "borderStartColor":
			return `border${start}Color`;
		case "borderEndColor":
			return `border${end}Color`;
		case "borderTopStartRadius":
			return `borderTop${start}Radius`;
		case "borderTopEndRadius":
			return `borderTop${end}Radius`;
		case "borderBottomStartRadius":
			return `borderBottom${start}Radius`;
		case "borderBottomEndRadius":
			return `borderBottom${end}Radius`;
		case "resizeMode":
			return "objectFit";
		case "writingDirection":
			return "direction";
		default:
			return name;
	}
}

/** 値を CSS の形にする。`undefined` は書き出さない。 */
function cssValue(name: string, value: any): unknown {
	if (value === null || value === undefined) {
		return undefined;
	}

	switch (name) {
		case "lineHeight":
			// React Native の数値は倍率ではなく長さ。
			return px(value);
		case "transform":
			return typeof value === "string" ? value : transformText(value);
		case "transformOrigin":
			return Array.isArray(value) ? value.map(px).join(" ") : value;
		case "fontVariant":
			return Array.isArray(value) ? value.join(" ") : value;
		case "resizeMode":
			return value === "stretch" ? "fill" : value === "center" ? "scale-down" : value;
		case "flex":
			// React Native の 0 は固定の大きさ、負の値は縮むだけ。
			return value === 0 ? "0 0 auto" : value < 0 ? "0 1 auto" : value;
		case "display":
			// `display: flex` を書くと Engine は横並びにするので、書かない。
			return value === "flex" ? undefined : value;
		case "textAlign":
			return value === "auto" ? undefined : value;
		default:
			return value;
	}
}

/**
 * React Native の style を、Ruvo の要素に渡す style にする。文字列は CSS とみなして、
 * そのまま返す。
 */
export function toStyle(style: unknown): Style | undefined {
	if (typeof style === "string") {
		return style;
	}

	const flat = flattenStyle(style);

	if (!flat) {
		return undefined;
	}

	const result: Flat = {};
	const names = Object.keys(flat);
	const rank = (name: string) => (SHORTHANDS.includes(name) ? 0 : name in AXES ? 1 : 2);
	// 枠線は、React Native では幅を書くだけで実線になる。CSS では種類も必要になる。
	const bordered = names.some((name) => /^border.*(Width|Style)$/.test(name));

	if (bordered) {
		result.borderStyle = "solid";
		result.borderWidth = 0;
		result.borderColor = "black";
	}

	for (const name of names.sort((a, b) => rank(a) - rank(b))) {
		if (HANDLED.has(name)) {
			continue;
		}

		const value = cssValue(name, flat[name]);

		if (value === undefined) {
			continue;
		}

		for (const target of AXES[name] ?? [cssName(name)]) {
			result[target] = value;
		}
	}

	shadows(flat, result);

	return result as Style;
}

const absoluteFill = { position: "absolute", left: 0, right: 0, top: 0, bottom: 0 } as const;

export const StyleSheet = {
	/** 指定の一覧をそのまま返す。変換は部品が行う。 */
	create<T extends Record<string, any>>(styles: T): T {
		return styles;
	},
	flatten: flattenStyle,
	/** 二つを重ねる。後の指定が勝つ。 */
	compose(first: unknown, second: unknown): any {
		return first && second ? [first, second] : first || second;
	},
	absoluteFill,
	absoluteFillObject: absoluteFill,
	/** 画面の 1 ピクセルの太さ。 */
	get hairlineWidth(): number {
		return 1 / (getViewport().scale || 1);
	},
};
