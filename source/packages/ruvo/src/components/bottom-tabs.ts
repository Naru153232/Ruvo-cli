// 画面下のタブ。iOS では OS のタブバー (SwiftUI の TabView) を使い、ほかは Ruvo が描く。Router のタブと連携する。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { SearchBar } from "ruvo/display";
import { GlassView } from "ruvo/layout";
import { Platform } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { nativeAvailable, nativeView } from "ruvo/native";
import { declareTabs, router } from "ruvo/router";
import { createContext, useContext, useLayoutEffect, useRef, useState } from "ruvo/state";
import { badgeText, iconView } from "ruvo/tab-items";
import type { TabIcon } from "ruvo/tab-items";

export type BottomTabItem = {
	/** Router と連携するときはタブの開始パス。`value` を指定するときは好きな値。 */
	value: string;
	label: string;
	/** `import` した画像、`<Icon />` のような部品、または選択の状態から作る関数。 */
	icon?: TabIcon;
	/** 選んでいる間のアイコン。省略すると `icon` を使う。 */
	selectedIcon?: TabIcon;
	/** 押せなくする。 */
	disabled?: boolean;
	/** 0 と空文字は表示しない。`true` は数字のない点。 */
	badge?: number | string | boolean;
	/** `search` は検索のタブ。iOS 18 以降は OS の検索タブになり、ほかは虫眼鏡の絵柄になる。 */
	role?: "search";
	/** 横のバーで、項目をまとめる見出し。 */
	section?: string;
	/** バーに出さない。 */
	hidden?: boolean;
	/** SF Symbols の名前。iOS の OS のタブバーで、`icon` より優先する。 */
	systemIcon?: string;
	/** 選んでいる間の SF Symbols の名前。省略すると `systemIcon` を使う。 */
	selectedSystemIcon?: string;
};

/** 検索のタブを選んでいる間に出す検索欄。 */
export type BottomTabSearch = {
	value?: string;
	placeholder?: string;
	onChange?: (text: string) => void;
	/** キーボードで決定したとき。 */
	onSubmit?: (text: string) => void;
};

/** 自分で作るタブやバーに渡す状態。 */
export type BottomTabState = {
	selected: boolean;
	press: () => void;
};

/** 外側にタブバーがあるか。内側のバーは、画面の端の余白を重ねて入れない。 */
export const InsideBottomTabs = createContext(false);

export type BottomTabsProps = ElementProps["view"] & {
	items: readonly BottomTabItem[];
	/** 省略すると Router の表示中のタブに従う。 */
	value?: string;
	onChange?: (value: string) => void;
	/** 選んでいるタブの色。 */
	tint?: string;
	/** 選んでいないタブの色。 */
	inactiveTint?: string;
	/** `false` は見出しを隠して、アイコンだけにする。`selected` は選んだタブだけに出す (Ruvo が描く)。 */
	labels?: boolean | "selected";
	/** タブバーの上に置く小さなバー。再生中の曲などに使う。 */
	accessory?: Child;
	/** `role: "search"` のタブを選んでいる間に、OS の検索欄を出す。 */
	search?: BottomTabSearch;
	/** `side` は左に縦のバーを置く。`adaptive` は幅が 600 以上のときだけ横に置く。省略すると下。 */
	layout?: "bottom" | "side" | "adaptive";
	/** `onScrollDown` は、中身を下へスクロールする間はバーを隠し、上へ戻すと出す。 */
	minimizeBehavior?: "never" | "onScrollDown";
	/** バーを隠す。 */
	hidden?: boolean;
	/** 下と左右の安全な領域の余白を入れるか。省略すると、ほかのタブの中に置いたときだけ入れない。 */
	safeArea?: boolean;
	/** `glass` は、中身の上に浮かぶ半透明のバーにする。`standard` は中身の下に置く平らなバー。 */
	appearance?: "standard" | "glass";
	/** `false` は、iOS でも OS のタブバーを使わず Ruvo が描く。CSS でバーの見た目を変えるときに使う。 */
	native?: boolean;
	/** タブ 1 つの中身を自分で作る。押下、選択の状態、読み上げは BottomTabs が持つ。 */
	renderTab?: (item: BottomTabItem, state: BottomTabState) => Child;
	/** バー全体を自分で作る。`states` は `items` と同じ順。 */
	renderBar?: (items: readonly BottomTabItem[], states: readonly BottomTabState[]) => Child;
} & Parts<"bar" | "tab" | "icon" | "badge" | "indicator" | "content" | "accessory">;

const SystemBar = nativeView("tabBar", ["select"]);

/** OS のタブバー。子は OS に渡す絵柄で、画面には出さない。 */
function systemBar(
	props: BottomTabsProps, selected: string | undefined, press: (next: string) => void, inset: boolean,
): VNode {
	const { items, tint, inactiveTint, labels = true, appearance = "standard" } = props;
	const height = inset ? "calc(49px + env(safe-area-inset-bottom))" : "49px";
	// ガラスは中身の上に重ね、ほかは中身の下に場所を取る。
	const place = appearance === "glass"
		? { position: "absolute", left: 0, right: 0, bottom: 0, height }
		: { flexShrink: 0, height };
	const slot = (item: BottomTabItem, chosen: boolean): VNode => {
		// 状態から作る関数は、`selectedIcon` がなければ選択中の絵柄も作る。
		const source = chosen
			? item.selectedIcon ?? (typeof item.icon === "function" ? item.icon : undefined)
			: item.icon;

		return jsx("view", {
			// 色の指定がない絵柄を黒にそろえ、OS が色を付ける形として扱えるようにする。
			style: { position: "absolute", visibility: "hidden", color: "#000000" },
			children: source && !item.systemIcon ? iconView(source, chosen, "ruvo-bottom-icon") : null,
		}, `${item.value}:${chosen}`);
	};

	return jsx(SystemBar, {
		style: place,
		items: items.map((item) => ({
			value: item.value,
			label: item.label,
			icon: item.systemIcon ?? null,
			selectedIcon: item.selectedSystemIcon ?? null,
			badge: badgeText(item.badge) || null,
			disabled: item.disabled === true,
			role: item.role ?? null,
		})),
		selected: selected ?? null,
		tint: tint ?? null,
		inactiveTint: inactiveTint ?? null,
		labels: labels !== false,
		onSelect: (next: string) => press(next),
		// 項目ごとに、通常と選択中の 2 つを順に並べる。
		children: items.flatMap((item) => [slot(item, false), slot(item, true)]),
	});
}

/** 検索のタブで、絵柄の指定がないときに使う虫眼鏡。 */
const SearchIcon = (): VNode => jsx("svg", {
	viewBox: "0 0 24 24",
	fill: "none",
	stroke: "currentColor",
	"stroke-width": 2,
	children: [
		jsx("circle", { cx: 10, cy: 10, r: 6 }),
		jsx("path", { d: "M15 15l5 5" }),
	],
});

/** タブを 1 つ作る。 */
function tab(item: BottomTabItem, state: BottomTabState, props: BottomTabsProps): VNode {
	const { selected, press } = state;
	const { renderTab, tint, inactiveTint, labels = true } = props;
	const color = selected ? tint : inactiveTint;
	const source = (selected ? item.selectedIcon : undefined) ?? item.icon
		?? (item.role === "search" ? jsx(SearchIcon, {}) : undefined);
	const badge = badgeText(item.badge);
	const indicator = jsx("view", {
		class: "ruvo-bottom-indicator",
		children: [
			source ? iconView(source, selected, "ruvo-bottom-icon") : null,
			item.badge === true
				? jsx("view", { class: "ruvo-bottom-badge ruvo-bottom-dot" })
				: badge ? jsx("text", { class: "ruvo-bottom-badge", children: badge }) : null,
		],
	});
	const shown = labels === "selected" ? selected : labels;
	const label = shown ? jsx("text", { children: item.label }) : null;

	return jsx("button", {
		class: selected ? "ruvo-bottom-tab ruvo-checked" : "ruvo-bottom-tab",
		role: "tab",
		"aria-selected": selected,
		"aria-label": badge.trim() ? `${item.label} ${badge}` : item.label,
		disabled: item.disabled,
		style: color ? { color } : undefined,
		onPress: press,
		children: renderTab ? renderTab(item, state) : [indicator, label],
	}, item.value);
}

/** 選んでいるタブと、押したときの処理を作る。`NativeBottomTabs` と共有する。 */
export function useBottomTabs(
	items: readonly BottomTabItem[],
	value: string | undefined, onChange: ((value: string) => void) | undefined,
): { selected: string | undefined; press: (next: string) => void } {
	const selected = value ?? router.tab;
	const [paths] = useState<string[]>(() => []);

	// 起動時のリンクは Router が結び付くときに届く。それは子の処理で先に動くので、描く間に知らせる。
	paths.splice(0, paths.length, ...(value === undefined ? items.map((item) => item.value) : []));

	const forget = declareTabs(paths);

	useLayoutEffect(() => () => forget(), []);

	/** 選び直したときは、そのタブの最初の画面に戻る。 */
	const press = (next: string): void => {
		if (value === undefined) {
			if (next === router.tab) {
				router.popToTop();
			} else {
				router.select(next as `/${string}`);
			}
		}

		onChange?.(next);
	};

	return { selected, press };
}

/** 下へ送るとバーを隠し、上へ戻すと出す。向きが分かるまでの小さな動きは数えない。 */
function useMinimize(enabled: boolean, selected: string | undefined) {
	const [minimized, setMinimized] = useState(false);
	const last = useRef(0);

	useLayoutEffect(() => {
		last.current = 0;
		setMinimized(false);
	}, [selected]);

	const onScroll = enabled
		? (event: { left: number; top: number }): void => {
			// 中の横スクロールの通知で、向きの判定を乱さない。
			if (event.left !== 0) {
				return;
			}

			const moved = event.top - last.current;

			if (Math.abs(moved) < 8) {
				return;
			}

			last.current = event.top;
			setMinimized(moved > 0 && event.top > 0);
		}
		: undefined;

	return { minimized: enabled && minimized, onScroll };
}

/** バーの上に置く、アクセサリーと検索欄。どちらもなければ null。 */
function dock(
	accessory: Child, search: BottomTabSearch | undefined, glass: boolean, style: Record<string, string>,
): VNode | null {
	const parts: VNode[] = [];
	const wrap = (name: string, children: Child): VNode => glass
		? jsx(GlassView, { class: name, children }, name)
		: jsx("view", { class: name, children }, name);

	if (accessory) {
		parts.push(wrap("ruvo-bottom-accessory", accessory));
	}

	if (search) {
		parts.push(wrap("ruvo-bottom-search", jsx(SearchBar, {
			native: true,
			value: search.value,
			placeholder: search.placeholder,
			onChange: search.onChange,
			onSearch: (text: string) => search.onSubmit?.(text),
		})));
	}

	return parts.length > 0 ? jsx("view", { class: "ruvo-bottom-dock", style, children: parts }) : null;
}

/** 子の下にタブバーを置く。キーボードの表示中はバーを隠す。 */
export const BottomTabs: Component<BottomTabsProps> = (props) => {
	const {
		items, value, onChange, appearance = "standard", renderTab, renderBar,
		children, tint, inactiveTint, labels, hidden, safeArea, class: given, className, native = true,
		accessory, search, layout = "bottom", minimizeBehavior = "never", ...rest
	} = props;
	const viewport = useViewport();
	const nested = useContext(InsideBottomTabs);
	const { selected, press } = useBottomTabs(items, value, onChange);
	const visible = items.filter((item) => !item.hidden);
	const states = visible.map((item) => ({
		selected: item.value === selected,
		press: () => press(item.value),
	}));
	const side = layout === "side" || (layout === "adaptive" && viewport.width >= 600);
	// OS のタブバーは iOS 26 以降いつもガラスになる。`standard` と書いたときは、平らなバーを Ruvo が描く。
	// 横のバーと、選んだタブだけの見出しは Ruvo が描く。
	const system = native && props.appearance !== "standard" && !renderTab && !renderBar
		&& !side && labels !== "selected" && nativeAvailable("tabBar");
	const inset = safeArea ?? !nested;
	const typing = viewport.keyboardHeight > 0;
	const { minimized, onScroll } = useMinimize(minimizeBehavior === "onScrollDown" && !side, selected);
	const showBar = (side || !typing) && !hidden && !minimized;
	const names = [
		"ruvo-bottom-tabs",
		`ruvo-bottom-${Platform.name}`,
		system ? "ruvo-bottom-system" : appearance === "glass" ? "ruvo-bottom-glass" : "",
		side ? "ruvo-bottom-side" : "",
		inset ? "" : "ruvo-bottom-inline",
		className ?? given,
	];
	const content = jsx("view", { class: "ruvo-bottom-tabs-content", onScroll, children: children as Child });
	const searching = search && visible.some((item) => item.value === selected && item.role === "search");
	// 浮かぶバーでは、その上に重ねる。ほかは中身とバーの間に並べる。
	const floating = appearance === "glass" && !side;
	let place: Record<string, string> = {};

	if (floating) {
		const below = !showBar ? "env(safe-area-inset-bottom)" : system
			? "calc(49px + env(safe-area-inset-bottom))"
			: "calc(max(env(safe-area-inset-bottom), 12px) + 66px)";

		place = { position: "absolute", left: "0px", right: "0px", bottom: typing ? "0px" : below };
	} else if (!showBar && !typing && inset) {
		place = { paddingBottom: "calc(env(safe-area-inset-bottom) + 8px)" };
	}

	const above = dock(
		typing ? null : accessory, searching ? search : undefined, system || appearance === "glass", place,
	);
	let bar: VNode | null = null;

	if (showBar) {
		bar = system ? systemBar({ ...props, items: visible }, selected, press, inset) : renderBar
			? jsx("view", { class: "ruvo-bottom-custom", children: renderBar(visible, states) })
			: jsx("view", {
				class: labels === false ? "ruvo-bottom-bar" : "ruvo-bottom-bar ruvo-bottom-labels",
				role: "tablist",
				children: visible.flatMap((item, index) => {
					const made = tab(item, states[index]!, props);

					// 横のバーは、見出しが変わるところに区切りの文字を入れる。
					return side && item.section && item.section !== visible[index - 1]?.section
						? [jsx("text", { class: "ruvo-bottom-section", children: item.section }, `section:${item.section}`), made]
						: [made];
				}),
			});
	}

	return jsx(InsideBottomTabs.Provider, {
		value: true,
		children: jsx("view", {
			...rest,
			class: names.filter(Boolean).join(" "),
			children: [jsx("view", { class: "ruvo-bottom-main", children: [content, above] }), bar],
		}),
	});
};

withParts(BottomTabs, {
	bar: "ruvo-bottom-bar",
	tab: "ruvo-bottom-tab",
	icon: "ruvo-bottom-icon",
	badge: "ruvo-bottom-badge",
	indicator: "ruvo-bottom-indicator",
	content: "ruvo-bottom-tabs-content",
	accessory: "ruvo-bottom-accessory",
}, true);
