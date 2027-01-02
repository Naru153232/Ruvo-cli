// `BottomTab.View` と `BottomTab.Item`。項目を子に並べるだけで、画面下のタブを作る。
// 表示は `BottomTabs` が受け持ち、ここでは項目の読み取りと内容の切り替えをする。
import { BottomTabs } from "ruvo/bottom-tabs";
import type { BottomTabItem, BottomTabsProps } from "ruvo/bottom-tabs";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component } from "ruvo/jsx-runtime";
import { collectTabs, useTabPanes, useTabSelection } from "ruvo/tab-items";
import type { TabAnimationProps, TabItemProps, TabSelectionProps } from "ruvo/tab-items";

export type BottomTabViewOptions =
	& Pick<BottomTabsProps, "appearance" | "tint" | "inactiveTint" | "labels" | "hidden"
		| "accessory" | "search" | "layout" | "minimizeBehavior" | "minimizeStyle"
		| "sidebarHeader" | "sidebarFooter" | "renderSearch" | "renderTab" | "renderBar"
		| "classNames" | "styles" | "safeArea" | "native">
	& TabAnimationProps;

export type BottomTabViewProps =
	& Omit<BottomTabsProps, "items" | "value" | "onChange">
	& TabSelectionProps
	& TabAnimationProps
	& { options?: BottomTabViewOptions };

/** タブ 1 つ。`BottomTab.View` の直下に置く。 */
const Item: Component<TabItemProps> = () => null;

/**
 * 子の `Item` から、バーの項目と表示する内容を作る。`NativeBottomTab` と共有する。
 *
 * 内容を持つ項目がなく、`name` がすべてパスで `value` もなければ、Router のタブになる。
 */
export function useBottomTabView(
	item: Component<TabItemProps>, props: TabSelectionProps & TabAnimationProps & { children?: Child },
) {
	const { entries, rest } = collectTabs(props.children, item);
	const withContent = entries.some((entry) => entry.component || entry.content !== undefined);
	const routed = !withContent && props.value === undefined
		&& entries.every((entry) => entry.name.startsWith("/"));
	const { selected, select } = useTabSelection(entries, props);
	const panes = useTabPanes(withContent ? entries : [], withContent ? selected : "", props);
	const items: BottomTabItem[] = entries.map((entry) => ({
		value: entry.name,
		label: entry.title ?? entry.name,
		icon: entry.icon,
		selectedIcon: entry.selectedIcon,
		activeIcon: entry.activeIcon,
		badge: entry.badge,
		role: entry.role,
		section: entry.section,
		hidden: entry.hidden,
		disabled: entry.disabled,
		systemIcon: entry.systemIcon,
		selectedSystemIcon: entry.selectedSystemIcon,
	}));

	return {
		items,
		value: routed ? undefined : selected,
		onChange: routed ? props.onChange : select,
		children: withContent ? [panes, ...rest] : rest,
	};
}

const View: Component<BottomTabViewProps> = (props) => {
	const { options, value, defaultValue, onChange, children, ...given } = props;
	const {
		animation = props.animation, animationDuration = props.animationDuration, ...bar
	} = options ?? {};
	const tabs = useBottomTabView(Item, {
		value, defaultValue, onChange, children, animation, animationDuration,
	});
	const { animation: _name, animationDuration: _time, ...rest } = given;

	return jsx(BottomTabs, { ...rest, ...bar, ...tabs });
};

/** 画面下のタブ。 */
export const BottomTab = { View, Item };
