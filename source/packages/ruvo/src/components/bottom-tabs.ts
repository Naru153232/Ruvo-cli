// 画面下のタブ。iOS では OS のタブバー (SwiftUI の TabView) を使い、ほかは Ruvo が描く。Router のタブと連携する。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { Platform } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { nativeAvailable, nativeView } from "ruvo/native";
import { declareTabs, router } from "ruvo/router";
import { createContext, useContext, useLayoutEffect, useState } from "ruvo/state";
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
	/** 0 と空文字は表示しない。 */
	badge?: number | string;
	/** SF Symbols の名前。iOS の OS のタブバーで、`icon` より優先する。 */
	systemIcon?: string;
	/** 選んでいる間の SF Symbols の名前。省略すると `systemIcon` を使う。 */
	selectedSystemIcon?: string;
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
	/** `false` は見出しを隠して、アイコンだけにする。 */
	labels?: boolean;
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
} & Parts<"bar" | "tab" | "icon" | "badge" | "indicator" | "content">;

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
		const source = chosen ? item.selectedIcon : item.icon;

		return jsx("view", {
			style: { position: "absolute", visibility: "hidden" },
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
		})),
		selected: selected ?? null,
		tint: tint ?? null,
		inactiveTint: inactiveTint ?? null,
		labels,
		onSelect: (next: string) => press(next),
		// 項目ごとに、通常と選択中の 2 つを順に並べる。
		children: items.flatMap((item) => [slot(item, false), slot(item, true)]),
	});
}

/** タブを 1 つ作る。 */
function tab(item: BottomTabItem, state: BottomTabState, props: BottomTabsProps): VNode {
	const { selected, press } = state;
	const { renderTab, tint, inactiveTint, labels = true } = props;
	const color = selected ? tint : inactiveTint;
	const source = (selected ? item.selectedIcon : undefined) ?? item.icon;
	const badge = badgeText(item.badge);
	const indicator = jsx("view", {
		class: "ruvo-bottom-indicator",
		children: [
			source ? iconView(source, selected, "ruvo-bottom-icon") : null,
			badge ? jsx("text", { class: "ruvo-bottom-badge", children: badge }) : null,
		],
	});
	const label = labels ? jsx("text", { children: item.label }) : null;

	return jsx("button", {
		class: selected ? "ruvo-bottom-tab ruvo-checked" : "ruvo-bottom-tab",
		role: "tab",
		"aria-selected": selected,
		"aria-label": badge ? `${item.label} ${badge}` : item.label,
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

/** 子の下にタブバーを置く。キーボードの表示中はバーを隠す。 */
export const BottomTabs: Component<BottomTabsProps> = (props) => {
	const {
		items, value, onChange, appearance = "standard", renderTab, renderBar,
		children, tint, inactiveTint, labels, hidden, safeArea, class: given, className, native = true, ...rest
	} = props;
	const viewport = useViewport();
	const nested = useContext(InsideBottomTabs);
	const { selected, press } = useBottomTabs(items, value, onChange);
	const states = items.map((item) => ({
		selected: item.value === selected,
		press: () => press(item.value),
	}));
	// OS のタブバーは iOS 26 以降いつもガラスになる。`standard` と書いたときは、平らなバーを Ruvo が描く。
	const system = native && props.appearance !== "standard" && !renderTab && !renderBar
		&& nativeAvailable("tabBar");
	const inset = safeArea ?? !nested;
	const names = [
		"ruvo-bottom-tabs",
		`ruvo-bottom-${Platform.name}`,
		system ? "ruvo-bottom-system" : appearance === "glass" ? "ruvo-bottom-glass" : "",
		inset ? "" : "ruvo-bottom-inline",
		className ?? given,
	];
	const content = jsx("view", { class: "ruvo-bottom-tabs-content", children: children as Child });
	let bar: VNode | null = null;

	if (viewport.keyboardHeight <= 0 && !hidden) {
		bar = system ? systemBar(props, selected, press, inset) : renderBar
			? jsx("view", { class: "ruvo-bottom-custom", children: renderBar(items, states) })
			: jsx("view", {
				class: labels === false ? "ruvo-bottom-bar" : "ruvo-bottom-bar ruvo-bottom-labels",
				role: "tablist",
				children: items.map((item, index) => tab(item, states[index]!, props)),
			});
	}

	return jsx(InsideBottomTabs.Provider, {
		value: true,
		children: jsx("view", {
			...rest,
			class: names.filter(Boolean).join(" "),
			children: [content, bar],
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
}, true);
