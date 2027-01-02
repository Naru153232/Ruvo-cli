// `Tab.View` と `Tab.Item`。画面の上 (または下) に置く、普通のタブ。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { jsx, withParts } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, Parts, VNode } from "ruvo/jsx-runtime";
import { tabRouters } from "ruvo/routes";
import {
	badgeText, collectTabs, iconView, useRouterTabs, useTabPanes, useTabSelection,
} from "ruvo/tab-items";
import type { TabAnimationProps, TabEntry, TabItemProps, TabSelectionProps } from "ruvo/tab-items";

export type TabViewOptions = {
	/** タブを置く側。省略すると `top`。 */
	position?: "top" | "bottom";
	/** `pill` は、選んだ見出しを丸く塗る。省略すると下線の `underline`。 */
	appearance?: "underline" | "pill";
	/** 見出しが多いとき、横にスクロールする。 */
	scrollable?: boolean;
	/** 選んでいる見出しの色。 */
	tint?: string;
} & TabAnimationProps;

export type TabViewProps =
	& Omit<ElementProps["view"], "children">
	& TabSelectionProps
	& TabViewOptions
	& Parts<"bar" | "tab" | "icon" | "badge" | "content">
	& { options?: TabViewOptions; children?: Child };

/** タブ 1 つ。`Tab.View` の直下に置く。 */
const Item: Component<TabItemProps> = () => null;

/** 見出しを 1 つ作る。 */
function heading(entry: TabEntry, selected: boolean, press: () => void, options: TabViewOptions): VNode {
	const label = entry.title ?? entry.name;
	const badge = badgeText(entry.badge);
	const source = (selected ? entry.selectedIcon : undefined) ?? entry.icon;
	const { tint, appearance } = options;
	let style: Record<string, string> | undefined;

	if (selected && tint) {
		style = appearance === "pill"
			? { backgroundColor: tint }
			: { color: tint, borderBottomColor: tint };
	}

	return jsx("button", {
		class: selected ? "ruvo-top-tab ruvo-checked" : "ruvo-top-tab",
		role: "tab",
		"aria-selected": selected,
		"aria-label": badge ? `${label} ${badge}` : label,
		disabled: entry.disabled,
		style,
		onPress: press,
		children: [
			source ? iconView(source, selected, "ruvo-top-icon") : null,
			jsx("text", { children: label }),
			badge ? jsx("text", { class: "ruvo-top-badge", children: badge }) : null,
		],
	}, entry.name);
}

/** 項目と並べた Router を探す。子の画面の中にある Router は対象にしない。 */
function directRouter(children: Child[]) {
	for (const child of children) {
		if (!child || typeof child !== "object" || Array.isArray(child) || typeof child.type !== "function") {
			continue;
		}

		const target = tabRouters.get(child.type);

		if (target) {
			return target;
		}
	}

	return undefined;
}

/** 見出しと、選択中の内容または Router を並べる。 */
const View: Component<TabViewProps> = (props) => {
	const {
		options, position, appearance, scrollable, tint, value, defaultValue, onChange,
		animation, animationDuration, children, class: given, className, ...rest
	} = props;
	const settings: TabViewOptions = {
		position, appearance, scrollable, tint, animation, animationDuration, ...options,
	};
	const { entries, rest: others } = collectTabs(children, Item);
	// 開始パスだけを並べて Router を直下に置く場合は、空の内容を作らず画面を切り替える。
	const outlet = entries.length > 0
		&& entries.every((entry) => !entry.component && entry.content === undefined
			&& entry.name.startsWith("/"))
		? directRouter(others) : undefined;
	const routed = value === undefined ? outlet : undefined;

	useRouterTabs(routed, routed ? entries.map((entry) => entry.name) : []);
	const local = useTabSelection(entries, { value, defaultValue, onChange });
	const selected = routed?.selected ?? local.selected;
	const panes = useTabPanes(outlet ? [] : entries, outlet ? "" : local.selected, settings);

	/** 選んでいる見出しを押したときは、履歴だけを戻して変更を通知しない。 */
	const select = (next: string): void => {
		if (!routed) {
			local.select(next);
			return;
		}

		routed.select(next);

		if (next !== selected) {
			onChange?.(next);
		}
	};

	const bar = jsx("view", {
		class: settings.scrollable ? "ruvo-top-bar ruvo-top-scrollable" : "ruvo-top-bar",
		role: "tablist",
		children: entries.map((entry) =>
			heading(entry, entry.name === selected, () => select(entry.name), settings),
		),
	});
	const content = jsx("view", { class: "ruvo-top-content", children: [panes, ...others] });
	const bottom = settings.position === "bottom";
	const names = [
		"ruvo-top-tabs",
		bottom ? "ruvo-top-at-bottom" : "",
		settings.appearance === "pill" ? "ruvo-top-pill" : "",
		className ?? given,
	];

	return jsx("view", {
		...rest,
		class: names.filter(Boolean).join(" "),
		children: bottom ? [content, bar] : [bar, content],
	});
};

withParts(View, {
	bar: "ruvo-top-bar",
	tab: "ruvo-top-tab",
	icon: "ruvo-top-icon",
	badge: "ruvo-top-badge",
	content: "ruvo-top-content",
});

/** 上部にも置けるタブ。 */
export const Tab = { View, Item };
