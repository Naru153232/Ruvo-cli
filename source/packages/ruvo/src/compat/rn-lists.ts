// ruvo/rn-lists。React Native の FlatList と SectionList を、Ruvo の長い一覧にする。
import { Platform } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Key, VNode } from "ruvo/jsx-runtime";
import { VirtualList } from "ruvo/list";
import { flattenStyle, toStyle } from "ruvo/rn-style";
import { SectionList as RuvoSectionList } from "ruvo/section-list";

type Props = Record<string, any>;

/** React Native の一覧は、残りの空間まで伸びる。 */
const GROW = { position: "relative", flexGrow: 1 };

const SEPARATORS = { highlight() {}, unhighlight() {}, updateProps() {} };

type ItemInfo<T> = { item: T; index: number; separators: typeof SEPARATORS };

type CommonProps = Props & {
	onEndReached?: (info: { distanceFromEnd: number }) => void;
	onScroll?: (event: any) => void;
};

export type FlatListProps<T = any> = CommonProps & {
	data?: ArrayLike<T> | null;
	renderItem?: (info: ItemInfo<T>) => Child;
	keyExtractor?: (item: T, index: number) => Key;
};

export type SectionListProps<T = any> = CommonProps & {
	sections?: readonly (Props & { data: readonly T[] })[];
	renderItem?: (info: ItemInfo<T> & { section: any }) => Child;
	renderSectionHeader?: (info: { section: any }) => Child;
	renderSectionFooter?: (info: { section: any }) => Child;
	keyExtractor?: (item: T, index: number) => Key;
};

/**
 * 二つの一覧に共通の属性を直す。`contentContainerStyle` は余白だけを一覧に移す。
 */
function listProps(props: Props): Props {
	const {
		style, contentContainerStyle, refreshControl, onEndReached,
		onEndReachedThreshold = 0.5, ...rest
	} = props;
	const content = Object.entries(flattenStyle(contentContainerStyle) ?? {})
		.filter(([name]) => name.startsWith("padding"));
	const refresh = refreshControl?.props;

	return {
		...rest,
		style: toStyle([GROW, style, Object.fromEntries(content)]),
		onEndReachedThreshold,
		onEndReached: onEndReached && (() => onEndReached({ distanceFromEnd: 0 })),
		...(refresh && { onRefresh: refresh.onRefresh, refreshing: refresh.refreshing }),
	};
}

export function FlatList<T>(props: FlatListProps<T>): VNode {
	const { data, renderItem, keyExtractor, ...rest } = listProps(props);

	return jsx(VirtualList, {
		...rest,
		items: data ? Array.from(data as ArrayLike<unknown>) : [],
		keyOf: keyExtractor ?? ((item: any, index: number) => item?.key ?? item?.id ?? index),
		renderItem: (item: unknown, index: number) =>
			renderItem({ item, index, separators: SEPARATORS }),
	} as any);
}

export function SectionList<T>(props: SectionListProps<T>): VNode {
	const {
		sections,
		renderItem,
		renderSectionHeader,
		renderSectionFooter,
		stickySectionHeadersEnabled = Platform.os === "ios",
		...rest
	} = listProps(props);
	/** 区画の行の作り方を、Ruvo の引数の順にする。 */
	const row = (draw: any) =>
		draw && ((item: unknown, index: number, section: any) =>
			draw({ item, index, section: section.source, separators: SEPARATORS }));

	return jsx(RuvoSectionList, {
		...rest,
		stickySectionHeadersEnabled,
		sections: (sections ?? []).map((section: any) => ({
			source: section,
			key: section.key,
			title: section.title,
			data: section.data,
			renderItem: row(section.renderItem),
		})),
		renderItem: row(renderItem),
		renderSectionHeader: renderSectionHeader &&
			((section: any) => renderSectionHeader({ section: section.source })),
		renderSectionFooter: renderSectionFooter &&
			((section: any) => renderSectionFooter({ section: section.source })),
	} as any);
}
