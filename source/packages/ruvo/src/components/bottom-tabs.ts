// 画面下のタブ。iOS では OS のタブバー (SwiftUI の TabView) を使い、ほかは Ruvo が描く。Router のタブと連携する。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { useViewport } from "ruvo/app";
import { SearchBar } from "ruvo/display";
import { GlassView, TabScrollContext } from "ruvo/layout";
import { Platform } from "ruvo/environment";
import { jsx, withParts } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, Parts, ScrollEvent, VNode } from "ruvo/jsx-runtime";
import { nativeAvailable, nativeView } from "ruvo/native";
import { Router } from "ruvo/router";
import { tabRouters } from "ruvo/routes";
import { createContext, useContext, useLayoutEffect, useMemo, useState } from "ruvo/state";
import { badgeText, iconView, useRouterTabs } from "ruvo/tab-items";
import type { TabIcon } from "ruvo/tab-items";

export type BottomTabItem = {
	/** Router と連携するときはタブの開始パス。`value` を指定するときは好きな値。 */
	value: string;
	label: string;
	/** `import` した画像、`<Icon />` のような部品、または選択の状態から作る関数。 */
	icon?: TabIcon;
	/** 選んでいる間のアイコン。省略すると `icon` を使う。 */
	selectedIcon?: TabIcon;
	/** `selectedIcon` の別名。選択前にガラスが重なる間にも使う。 */
	activeIcon?: TabIcon;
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

/**
 * タブに添える内容の表示位置と操作。layout は画面の幅に応じて決まった後の値。
 * placement は SwiftUI の `tabViewBottomAccessoryPlacement` と同じ名前にする。
 */
export type BottomAccessoryState = {
	selected: string | undefined;
	placement: "expanded" | "inline";
	minimized: boolean;
	searching: boolean;
	layout: "bottom" | "side";
	/** 表示中の一覧にある有効な項目を選ぶ。 */
	select: (value: string) => void;
};

/** バーの押下だけをアクセサリーからの選択と区別する。 */
type BarState = BottomAccessoryState & { press: (value: string) => void };

type TabContent = Child | ((state: BottomAccessoryState) => Child);

/** 外側にタブバーがあるか。内側のバーは、画面の端の余白を重ねて入れない。 */
export const InsideBottomTabs = createContext(false);

export type BottomTabsProps = ElementProps["view"] & {
	items: readonly BottomTabItem[];
	/** 省略すると Router の表示中のタブに従う。 */
	value?: string;
	onChange?: (value: string) => void;
	/** 選択中のタブをもう一度押したときだけ、その項目の値を渡す。 */
	onReselect?: (name: string) => void;
	/** 選んでいるタブの色。 */
	tint?: string;
	/** 選んでいないタブの色。 */
	inactiveTint?: string;
	/** `false` は見出しを隠して、アイコンだけにする。`selected` は選んだタブだけに出す (Ruvo が描く)。 */
	labels?: boolean | "selected";
	/** バーの上に浮かぶガラスの欄。縮小時には選択中のタブと検索タブの間に並ぶ。 */
	accessory?: TabContent;
	/** `role: "search"` のタブを選んでいる間に、OS の検索欄を出す。 */
	search?: BottomTabSearch;
	/** 検索時に出す欄を置き換える。search を省くと第1引数は空のオブジェクト。 */
	renderSearch?: (search: BottomTabSearch, state: BottomAccessoryState) => Child;
	/** `side` は左に縦のバーを置く。`adaptive` は幅が 600 以上のときだけ横に置く。省略すると下。 */
	layout?: "bottom" | "side" | "adaptive";
	/** 左のバーの項目の上と下に固定する内容。 */
	sidebarHeader?: TabContent;
	sidebarFooter?: TabContent;
	/**
	 * バーを縮小する向き。`onScrollDown` は下へのスクロールで縮小し、上へ戻すと展開する。
	 * `onScrollUp` はその逆。`automatic` (省略時) と `never` は縮小しない。
	 */
	minimizeBehavior?: "automatic" | "never" | "onScrollDown" | "onScrollUp";
	/**
	 * 縮小の形。`compact` (省略時) は SwiftUI と同じく、選択中のタブ、上の欄、検索タブを1行に残す。
	 * `hide` はバーを隠す。
	 */
	minimizeStyle?: "hide" | "compact";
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
} & Parts<"bar" | "tab" | "icon" | "badge" | "indicator" | "content" | "accessory" | "label"
	| "dock" | "compact" | "search" | "sidebar" | "sidebarHeader" | "sidebarFooter" | "section" | "customBar">;

const SystemBar = nativeView("tabBar", ["select", "accessory"]);

/** 欄の分だけ、OS のタブバーの面を上に広げる高さ。 */
const ACCESSORY_ROOM = 72;

/** OS が置いたアクセサリーの欄の枠。タブバーの面の左上が原点で、host は面の大きさ。 */
type AccessoryFrame = {
	x: number;
	y: number;
	width: number;
	height: number;
	hostWidth: number;
	hostHeight: number;
};

/** 選択時の絵柄。通常と同じ静止画や SF Symbols は OS 側で再利用する。 */
function activeIcon(item: BottomTabItem, system = false): TabIcon | undefined {
	const dynamic = typeof item.icon === "function" && !(system && item.systemIcon);

	return item.selectedIcon ?? item.activeIcon ?? (dynamic ? item.icon : undefined);
}

/** OS のタブバー。子は OS に渡す絵柄で、画面には出さない。 */
function systemBar(
	props: BottomTabsProps, selected: string | undefined, press: (next: string) => void, inset: boolean,
	onFrame?: (frame: AccessoryFrame) => void,
): VNode {
	const { items, tint, inactiveTint, labels = true, appearance = "standard" } = props;
	// 欄があるときは面を上に広げる。場所を取る大きさは変えない。
	const room = onFrame ? ACCESSORY_ROOM : 0;
	const height = inset ? `calc(${49 + room}px + env(safe-area-inset-bottom))` : `${49 + room}px`;
	// ガラスは中身の上に重ね、ほかは中身の下に場所を取る。
	const place = appearance === "glass"
		? { position: "absolute", left: 0, right: 0, bottom: 0, height }
		: { flexShrink: 0, height, marginTop: `${-room}px` };
	const slot = (item: BottomTabItem, chosen: boolean): VNode => {
		// ガラスが重なる前に、未選択の項目も両方の絵柄を用意する。
		const source = chosen ? activeIcon(item, true) : item.icon;
		const symbol = chosen ? item.selectedSystemIcon : item.systemIcon;

		return jsx("view", {
			// 色の指定がない絵柄を黒にそろえ、OS が色を付ける形として扱えるようにする。
			style: { position: "absolute", visibility: "hidden", color: "#000000" },
			children: source && !symbol ? iconView(source, chosen, "ruvo-bottom-icon") : null,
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
		accessory: onFrame !== undefined,
		onAccessory: onFrame,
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
function tab(
	item: BottomTabItem, state: BottomTabState, props: BottomTabsProps, compact = false, side = false,
): VNode {
	const { selected, press } = state;
	const { renderTab, tint, inactiveTint, labels = true } = props;
	const glass = compact || (!side && props.appearance === "glass");
	const color = selected ? tint : inactiveTint;
	const active = activeIcon(item);
	const source = (selected ? active : undefined) ?? item.icon
		?? (item.role === "search" ? jsx(SearchIcon, {}) : undefined);
	// Ruvo が描くガラスでは押下中だけ絵柄を切り替える。選択、見出し、読み上げは変えない。
	const preview = glass && !selected && !item.disabled && !renderTab && active
		? iconView(active, true, "ruvo-bottom-icon ruvo-bottom-preview") : null;
	const iconClass = preview ? "ruvo-bottom-icon ruvo-bottom-resting" : "ruvo-bottom-icon";
	const badge = badgeText(item.badge);
	const indicator = jsx("view", {
		class: "ruvo-bottom-indicator",
		style: preview && tint ? { "--ruvo-bottom-preview-tint": tint } : undefined,
		children: [
			source ? iconView(source, selected, iconClass) : null,
			preview,
			item.badge === true
				? jsx("view", { class: "ruvo-bottom-badge ruvo-bottom-dot" })
				: badge ? jsx("text", { class: "ruvo-bottom-badge", children: badge }) : null,
		],
	});
	// OS 専用の絵柄だけを指定したタブは、代替表示でも空のボタンにせず見出しで区別する。
	const missing = !source && !!(item.systemIcon || (selected && item.selectedSystemIcon));
	const shown = missing || (compact ? !source : labels === "selected" ? selected : labels);
	const label = shown ? jsx("text", {
		class: "ruvo-bottom-label", numberOfLines: compact ? 1 : undefined, children: item.label,
	}) : null;

	const name = selected ? "ruvo-bottom-tab ruvo-checked"
		: preview ? "ruvo-bottom-tab ruvo-bottom-previewable" : "ruvo-bottom-tab";

	return jsx("button", {
		class: compact ? name + " ruvo-glass" : name,
		"data-glass": compact ? "regular" : undefined,
		role: "tab",
		"aria-selected": selected,
		"aria-label": badge.trim() ? `${item.label} ${badge}` : item.label,
		disabled: item.disabled,
		style: color ? { color } : undefined,
		onPress: press,
		children: renderTab ? renderTab(item, state) : [
			(compact || missing) && !source && !badge ? null : indicator, label,
		],
	}, "tab:" + item.value);
}

/** 選んでいるタブと、押したときの処理を作る。`NativeBottomTabs` と共有する。 */
export function useBottomTabs(
	items: readonly BottomTabItem[],
	value: string | undefined, onChange: ((value: string) => void) | undefined,
): { selected: string | undefined; press: (next: string, reselect?: BottomTabsProps["onReselect"]) => void } {
	const routed = value === undefined ? tabRouters.get(Router) : undefined;

	useRouterTabs(routed, routed ? items.map((item) => item.value) : []);
	const selected = value ?? routed?.selected;

	/** 選び直したときは、そのタブの最初の画面に戻る。 */
	const press = (next: string, reselect?: BottomTabsProps["onReselect"]): void => {
		routed?.select(next);
		// 従来の BottomTabs は再押下も onChange に渡す。指定がある場合だけ通知を分ける。
		if (next === selected && reselect) {
			reselect(next);
		} else {
			onChange?.(next);
		}
	};

	return { selected, press };
}

/** 小さな揺れは除き、指定の向きへ8px進むと縮め、逆へ8px戻すか先頭に着くと広げる。 */
function useMinimize(
	behavior: "onScrollDown" | "onScrollUp" | undefined,
	selected: string | undefined, style: BottomTabsProps["minimizeStyle"],
) {
	const enabled = behavior !== undefined;
	const [minimized, setMinimized] = useState(false);
	// スクロールのたびに再描画せず、表示が変わったときだけ通知する。
	const tracker = useMemo(() => {
		let distance = 0;
		let previous = 0;
		let small = false;

		/** 向きが変わったら直前の端から数え直す。 */
		const change = (next: boolean): void => {
			distance = 0;

			if (small !== next) {
				small = next;
				setMinimized(next);
			}
		};

		/** 各一覧の直前の位置から移動量を受け取る。一覧の切り替えを移動に数えない。 */
		const move = (top: number, before: number): void => {
			if (top <= 0) {
				change(false);
				return;
			}

			// 先頭の引き伸ばしが戻る分を、次の下方向の移動に足さない。
			const moved = top - Math.max(0, before);
			const delta = behavior === "onScrollUp" ? -moved : moved;

			distance = Math.max(0, distance + (small ? -delta : delta));

			if (distance >= 8) {
				change(!small);
			}
		};

		/** 内容の枠そのものをスクロールする CSS にも対応する。 */
		const onScroll = (event: ScrollEvent): void => {
			if (event.left === 0) {
				move(event.top, previous);
				previous = event.top;
			}
		};

		return { move, onScroll, expand: () => change(false) };
	}, [behavior, selected, style]);

	useLayoutEffect(() => setMinimized(false), [tracker]);

	return {
		minimized: enabled && minimized,
		expand: tracker.expand,
		move: enabled ? tracker.move : undefined,
		onScroll: enabled ? tracker.onScroll : undefined,
	};
}

/** 状態を受け取る関数も、従来の子の指定も同じ枠に置く。 */
function slot(
	name: string, content: TabContent, state: BottomAccessoryState, glass = false,
	frame: AccessoryFrame | null = null,
): VNode | null {
	const children = typeof content === "function" ? content(state) : content;

	if (children == null || typeof children === "boolean") {
		return null;
	}

	// OS の欄に重ねるときは、ガラスを OS に任せる。要素の種類は変えず、中の状態を保つ。
	const over = frame ? {
		"data-over-native": "true",
		style: {
			height: `${frame.height}px`, minHeight: "0px", backgroundColor: "transparent",
			border: "none", boxShadow: "none", backdropFilter: "none",
		},
	} : {};

	return jsx(glass ? GlassView : "view", { class: name, children, ...over }, name);
}

/** 検索タブの欄。キーボードが出てもこの要素を残し、入力とフォーカスを保つ。 */
function searchField(props: BottomTabsProps, state: BottomAccessoryState, glass: boolean): VNode | null {
	const { search, renderSearch } = props;

	if (!state.searching || (!search && !renderSearch)) {
		return null;
	}

	const field = renderSearch ? renderSearch(search ?? {}, state) : jsx(SearchBar, {
		native: true,
		value: search?.value,
		placeholder: search?.placeholder,
		onChange: search?.onChange,
		onSearch: search?.onSubmit,
	});

	return slot("ruvo-bottom-search", field, state, glass);
}

/** 1件ごとの操作は、どの表示でも同じタブの選択処理を使う。 */
function tabState(item: BottomTabItem, state: BarState): BottomTabState {
	return { selected: item.value === state.selected, press: () => state.press(item.value) };
}

/** 通常のバーと縮小したバーの両方で、項目と状態を同じ順番で渡す。 */
function customBar(
	render: NonNullable<BottomTabsProps["renderBar"]>, items: BottomTabItem[], state: BarState,
): VNode {
	return jsx("view", {
		class: "ruvo-bottom-custom",
		children: render(items, items.map((item) => tabState(item, state))),
	}, "custom");
}

/** 左のバーの上下は固定し、項目だけを縦にスクロールできるようにする。 */
function sidebar(props: BottomTabsProps, state: BottomAccessoryState, items: Child): VNode {
	return jsx(props.appearance === "glass" ? GlassView : "view", {
		class: "ruvo-bottom-bar ruvo-bottom-sidebar",
		children: [
			slot("ruvo-bottom-sidebar-header", props.sidebarHeader, state),
			jsx("view", {
				class: "ruvo-bottom-sidebar-items",
				role: props.renderBar ? undefined : "tablist",
				children: items,
			}, "items"),
			slot("ruvo-bottom-sidebar-footer", props.sidebarFooter, state),
		],
	});
}

/** 展開時のタブ。検索やアクセサリーを指定しただけでは OS のバーを切り替えない。 */
function expandedBar(
	props: BottomTabsProps, visible: BottomTabItem[], state: BarState, system: boolean, inset: boolean,
	onFrame?: (frame: AccessoryFrame) => void,
): VNode {
	if (system) {
		return systemBar({ ...props, items: visible }, state.selected, state.press, inset, onFrame);
	}

	const side = state.layout === "side";
	const items = props.renderBar ? customBar(props.renderBar, visible, state)
		: visible.flatMap((item, index) => {
			const made = tab(item, tabState(item, state), props, false, side);

			if (side && item.section && item.section !== visible[index - 1]?.section) {
				const title = jsx("text", {
					class: "ruvo-bottom-section", children: item.section,
				}, "section:" + item.value);

				return [title, made];
			}

			return [made];
		});

	if (side) {
		return sidebar(props, state, items);
	}

	return Array.isArray(items) ? jsx("view", {
		class: props.labels === false ? "ruvo-bottom-bar" : "ruvo-bottom-bar ruvo-bottom-labels",
		role: "tablist",
		children: items,
	}) : items;
}

/** 縮小した行でもアクセサリーの親とキーを変えず、内部の状態を引き継ぐ。 */
function strip(
	props: BottomTabsProps, visible: BottomTabItem[], state: BarState, frame: AccessoryFrame | null,
): VNode | null {
	const accessory = slot("ruvo-bottom-accessory", props.accessory, state, true, frame);

	if (state.placement !== "inline") {
		return accessory ? jsx("view", { class: "ruvo-bottom-strip", children: accessory }, "strip") : null;
	}

	const current = visible.find((item) => item.value === state.selected)!;
	const search = !state.searching && visible.find((item) => item.role === "search");
	/** 数が少ないときにも、選択中の検索タブを二重に表示しない。 */
	const make = (item: BottomTabItem): VNode => tab(item, tabState(item, state), props, true);

	return jsx("view", {
		class: "ruvo-bottom-strip ruvo-bottom-bar ruvo-bottom-compact",
		role: props.renderBar ? undefined : "tablist",
		children: props.renderBar
			? [customBar(props.renderBar, search ? [current, search] : [current], state), accessory]
			: [make(current), accessory, search ? make(search) : null],
	}, "strip");
}

/** 中身に重ねる場合も、キーボードや安全領域と重ならないようにする。 */
function dock(
	props: BottomTabsProps, state: BottomAccessoryState,
	system: boolean, inset: boolean, typing: boolean, showBar: boolean,
	row: VNode | null, frame: AccessoryFrame | null,
): VNode | null {
	const glass = system || props.appearance === "glass";
	const field = searchField(props, state, glass);

	if (!row && !field) {
		return null;
	}

	let style: Record<string, string> = {};

	if (frame && row) {
		// OS が置いた欄の枠に合わせる。平らなバーでは、中身の下端がバーの上端になる。
		const above = frame.hostHeight - frame.y - frame.height;

		style = {
			position: "absolute", padding: "0px",
			left: `${frame.x}px`, right: `${frame.hostWidth - frame.x - frame.width}px`,
			bottom: props.appearance === "glass" ? `${above}px`
				: `calc(${above - 49}px - env(safe-area-inset-bottom))`,
		};
	} else if (props.appearance === "glass" && state.layout === "bottom") {
		const safe = inset ? "env(safe-area-inset-bottom)" : "0px";
		// 縮小した行は、下に浮かぶバーと同じ高さに置く。欄の下の余白 8px を引く。
		const resting = state.placement === "inline" ? `calc(max(${safe}, 12px) - 8px)` : safe;
		const below = !showBar ? resting : system ? `calc(49px + ${safe})`
			: `calc(max(${safe}, 12px) + 66px)`;

		style = { position: "absolute", left: "0px", right: "0px", bottom: typing ? "0px" : below };
	} else if (!showBar && !typing && inset) {
		style = { paddingBottom: "calc(env(safe-area-inset-bottom) + 8px)" };
	}

	return jsx("view", {
		class: "ruvo-bottom-dock", style,
		children: state.placement === "inline" || frame ? [field, row] : [row, field],
	}, "dock");
}

/** 子の下か左にタブバーを置き、内側のスクロールとキーボードに合わせて表示を変える。 */
export const BottomTabs: Component<BottomTabsProps> = (props) => {
	const {
		items, value, onChange, onReselect, appearance, renderTab, renderBar, renderSearch, children,
		tint, inactiveTint, labels, hidden, safeArea, class: given, className, native = true,
		accessory, search, sidebarHeader, sidebarFooter, layout = "bottom", minimizeBehavior,
		minimizeStyle = "compact", ...rest
	} = props;
	const viewport = useViewport();
	const nested = useContext(InsideBottomTabs);
	const { selected, press } = useBottomTabs(items, value, onChange);
	const visible = items.filter((item) => !item.hidden);
	const current = visible.find((item) => item.value === selected);
	const side = layout === "side" || (layout === "adaptive" && viewport.width >= 600);
	const typing = viewport.keyboardHeight > 0;
	const inset = safeArea ?? !nested;
	// 縮小したタブが押せない場合は、一覧に戻れるよう展開したままにする。
	const enabled = !side && !typing && !hidden
		&& (minimizeStyle === "hide" || (!!current && !current.disabled));
	const behavior = enabled && (minimizeBehavior === "onScrollDown" || minimizeBehavior === "onScrollUp")
		? minimizeBehavior : undefined;
	const { minimized, onScroll, move, expand } = useMinimize(behavior, selected, minimizeStyle);
	const compact = minimized && minimizeStyle === "compact";
	const showBar = (side || !typing) && !hidden && !minimized;
	const system = native && appearance !== "standard" && !renderTab && !renderBar
		&& !side && labels !== "selected" && nativeAvailable("tabBar");
	/** 縮小中の再押下はバーを展開し、Router の履歴を残す。 */
	const activate = (next: string, tapped: boolean): void => {
		if (!visible.some((item) => item.value === next && !item.disabled)) {
			return;
		}

		expand();

		if (compact && next === selected) {
			if (tapped) {
				onReselect?.(next);
			}
			return;
		}

		press(next, tapped ? onReselect : undefined);
	};
	const state: BarState = {
		selected, minimized, searching: current?.role === "search",
		layout: side ? "side" : "bottom", placement: compact ? "inline" : "expanded",
		select: (next) => activate(next, false),
		press: (next) => activate(next, true),
	};
	const names = [
		"ruvo-bottom-tabs",
		`ruvo-bottom-${Platform.name}`,
		system && !compact ? "ruvo-bottom-system" : appearance === "glass" && !side ? "ruvo-bottom-glass" : "",
		side ? "ruvo-bottom-side" : "",
		inset ? "" : "ruvo-bottom-inline",
		className ?? given,
	];
	const [frame, setFrame] = useState<AccessoryFrame | null>(null);
	// OS のバーに欄があるときは、SwiftUI の欄の場所に中身を重ねる。場所が届くまでは自分で置く。
	const hostable = system && inset && showBar && !typing && state.placement === "expanded";
	const hosted = hostable && frame !== null;
	const row = typing ? null : strip(props, visible, state, hosted ? frame : null);
	const content = jsx("view", {
		class: "ruvo-bottom-tabs-content", onScroll,
		children: jsx(TabScrollContext.Provider, { value: move, children: children as Child }),
	});
	const above = dock(props, state, system, inset, typing, showBar, row, hosted ? frame : null);
	const bar = showBar
		? expandedBar(props, visible, state, system, inset, hostable && row ? setFrame : undefined)
		: null;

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
	label: "ruvo-bottom-label",
	dock: "ruvo-bottom-dock",
	compact: "ruvo-bottom-compact",
	search: "ruvo-bottom-search",
	sidebar: "ruvo-bottom-sidebar",
	sidebarHeader: "ruvo-bottom-sidebar-header",
	sidebarFooter: "ruvo-bottom-sidebar-footer",
	section: "ruvo-bottom-section",
	customBar: "ruvo-bottom-custom",
}, true);
