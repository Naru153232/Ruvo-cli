// JSX の属性を Engine へ送る値に変える。
import type { Pass, PropValue } from "ruvo/runtime";

// CSS の名前で持つ。`zIndex` と `z-index` のどちらの書き方も同じ扱いになる。
const UNITLESS = new Set([
	"animation-iteration-count",
	"aspect-ratio",
	"flex",
	"flex-grow",
	"flex-shrink",
	"fill-opacity",
	"flood-opacity",
	"font-weight",
	"grid-area",
	"grid-column",
	"grid-column-end",
	"grid-column-start",
	"grid-row",
	"grid-row-end",
	"grid-row-start",
	"line-height",
	"opacity",
	"order",
	"scale",
	"stop-opacity",
	"stroke-miterlimit",
	"stroke-opacity",
	"z-index",
]);

/** 簡略化した属性(仕様書14章)。`style` の宣言へ変えるので、そのままは送らない。 */
const SHORTHANDS = ["center", "gap", "padding", "size", "weight"];

/** 関数は送れないので、受け取る関数があることだけを Engine に知らせる属性。 */
const LISTENED = new Set([
	"onAccessibilityEscape",
	"onAccessibilityTap",
	"onAnimationCancel",
	"onAnimationEnd",
	"onHoverIn",
	"onHoverOut",
	"onLayout",
	"onMagicTap",
	"onMotionEnd",
	"onMoveShouldSetResponder",
	"onMoveShouldSetResponderCapture",
	"onPointerEnter",
	"onPointerLeave",
	"onPressIn",
	"onPressOut",
	"onStartShouldSetResponder",
	"onStartShouldSetResponderCapture",
	"onTransitionCancel",
	"onTransitionEnd",
]);

type Edges = number | { top?: number; right?: number; bottom?: number; left?: number };

/** 四辺の幅を `上 右 下 左` の文字列にする。 */
function edges(value: Edges | null | undefined): string | null {
	if (value === null || value === undefined) {
		return null;
	}

	if (typeof value === "number") {
		return `${value} ${value} ${value} ${value}`;
	}

	return [value.top, value.right, value.bottom, value.left].map((side) => side ?? 0).join(" ");
}

/** React Native の `accessibilityRole` と `role` の値を、Engine が知る WAI-ARIA の名前にする。 */
const ROLES: Record<string, string> = {
	adjustable: "slider",
	header: "heading",
	image: "img",
	imagebutton: "button",
	keyboardkey: "button",
	menubar: "menu",
	summary: "group",
	tabbar: "tablist",
	timer: "group",
	togglebutton: "button",
};

/** `accessibilityState` と `accessibilityValue` の項目を、`aria-*` の名前にする。 */
const PARTS: Record<string, string> = {
	busy: "aria-busy",
	checked: "aria-checked",
	disabled: "aria-disabled",
	expanded: "aria-expanded",
	max: "aria-valuemax",
	min: "aria-valuemin",
	now: "aria-valuenow",
	selected: "aria-selected",
	text: "aria-valuetext",
};

/** React Native の名前と、同じ働きの Ruvo の名前。両方を書いたときは Ruvo の名前が勝つ。 */
const SAME: Record<string, string> = {
	accessibilityElementsHidden: "aria-hidden",
	accessibilityHint: "aria-description",
	accessibilityLabel: "aria-label",
	accessibilityLanguage: "lang",
	accessibilityViewIsModal: "aria-modal",
	nativeID: "id",
};

type Props = Record<string, any>;

/** 値の形も変える属性。`set` は、まだ指定のない名前だけに入れる。 */
const CONVERTED: Record<string, (value: any, set: (name: string, value: unknown) => void) => void> = {
	accessibilityActions: (value, set) => set("accessibilityActions", value && JSON.stringify(value)),
	accessibilityLabelledBy: (value, set) =>
		set("aria-labelledby", Array.isArray(value) ? value.join(" ") : value),
	accessibilityLiveRegion: (value, set) => set("aria-live", value === "none" ? "off" : value),
	accessibilityOrder: (value, set) => set("accessibilityOrder", value && JSON.stringify(value)),
	accessibilityRole: (value, set) => set("role", ROLES[value] ?? value),
	accessibilityState: spread,
	accessibilityValue: spread,
	hitSlop: (value, set) => set("hitSlop", edges(value)),
	importantForAccessibility: (value, set) => {
		if (value === "no-hide-descendants") {
			set("aria-hidden", true);
		} else if (value === "yes" || value === "no") {
			set("accessible", value === "yes");
		}
	},
	pressRetentionOffset: (value, set) => set("pressRetentionOffset", edges(value)),
	role: (value, set) => set("role", ROLES[value] ?? value),
	tabIndex: (value, set) => set("focusable", value === undefined ? undefined : Number(value) >= 0),
};

/** 状態か値のまとまりを、`aria-*` に分ける。 */
function spread(value: Props | undefined, set: (name: string, value: unknown) => void): void {
	for (const [name, part] of Object.entries(value ?? {})) {
		if (PARTS[name]) {
			set(PARTS[name], part);
		}
	}
}

/** React Native の名前の属性を、Engine に送る名前と形にする。使っていなければ同じ値を返す。 */
function withNames(props: Props): Props {
	let changed: Props | null = null;

	for (const name in props) {
		const convert = Object.hasOwn(CONVERTED, name) ? CONVERTED[name] : undefined;

		const value = props[name];

		if (!convert && !Object.hasOwn(SAME, name)) {
			continue;
		}

		// よく使う `role` は、名前が同じなら写しを作らない。
		if (name === "role" && !Object.hasOwn(ROLES, value)) {
			continue;
		}

		const result: Props = (changed ??= { ...props });

		delete result[name];

		const set = (target: string, next: unknown): void => {
			if (target === name || props[target] === undefined) {
				result[target] = next;
			}
		};

		if (convert) {
			convert(value, set);
		} else {
			set(SAME[name]!, value);
		}
	}

	return changed ?? props;
}

const WEIGHTS: Record<string, number> = { medium: 500, semibold: 600 };

/** 属性値を Engine に送れる値にする。 */
function propValue(name: string, value: unknown): PropValue {
	if (value === null || value === undefined) {
		return null;
	}

	if (typeof value === "boolean" || typeof value === "number") {
		return name === "style" || name === "class" ? null : value;
	}

	if (name === "style" && typeof value === "object") {
		return Object.entries(value as Record<string, unknown>)
			.filter(([, v]) => v !== null && v !== undefined)
			.map(([k, v]) => {
				// 独自プロパティは大文字と小文字を区別し、単位も書いたとおりに送る。
				if (k.startsWith("--")) {
					return `${k}: ${v}`;
				}

				const css = k.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`);

				return `${css}: ${typeof v === "number" && v !== 0 && !UNITLESS.has(css) ? `${v}px` : v}`;
			})
			.join("; ");
	}

	if (LISTENED.has(name)) {
		return typeof value === "function" ? true : null;
	}

	// `Input` の選択範囲は、`"開始,終了"` の形で送る。
	if (name === "selection" && typeof value === "object") {
		const { start, end = start } = value as { start: number; end?: number };

		return `${start},${end}`;
	}

	// npm の部品が渡す関数や ref は、Engine では使えない。
	if (typeof value === "function") {
		return null;
	}

	if (name === "dangerouslySetInnerHTML") {
		return String((value as { __html?: unknown }).__html ?? "");
	}

	return String(value);
}

/** JSX の `style` を CSS の宣言の文字列にする。なければ空文字列。 */
export function styleText(style: unknown): string {
	const text = propValue("style", style);

	return typeof text === "string" ? text : "";
}

/** Engine に送る属性かどうか。 */
const isProp = (name: string) =>
	LISTENED.has(name) || name !== "children" && name !== "key" && name !== "ref" && name !== "className" &&
	!/^on[A-Z]/.test(name);

/** `className` は `class` の別名。 */
function withClass(props: Record<string, any>): Record<string, any> {
	return "className" in props ? { ...props, class: props.className ?? props.class } : props;
}

/**
 * 簡略化した属性を `style` の先頭へ足す。後の宣言が勝つので、優先順位は
 * CSS ファイル(`!important` を除く) < 簡略化した属性 < `style` になる。
 */
function withShorthand(props: Record<string, any>): Record<string, any> {
	if (!SHORTHANDS.some((name) => name in props)) {
		return props;
	}

	const { center, gap, padding, size, weight, style, ...rest } = props;
	const layout = propValue("style", {
		justifyContent: center ? "center" : null,
		alignItems: center ? "center" : null,
		textAlign: center ? "center" : null,
		gap,
		padding,
		fontSize: size,
		fontWeight: WEIGHTS[weight] ?? weight,
	});
	const merged = [layout, propValue("style", style)].filter(Boolean).join("; ");

	return merged ? { ...rest, style: merged } : rest;
}

/** 変わった属性の op を出す。 */
export function diffProps(
	pass: Pass,
	id: number,
	previous: Record<string, any>,
	next: Record<string, any>,
): void {
	const before = withShorthand(withNames(withClass(previous)));
	const after = withShorthand(withNames(withClass(next)));

	for (const name of new Set([...Object.keys(before), ...Object.keys(after)])) {
		if (!isProp(name)) {
			continue;
		}

		const value = propValue(name, after[name]);

		if (value !== propValue(name, before[name])) {
			pass.ops.push(["prop", id, name, value]);
		}
	}
}
