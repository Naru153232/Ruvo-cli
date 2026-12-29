// ruvo/section-list。見出しで区切った長い一覧。行を1列に並べ直して `VirtualList` で表示する。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Key, VNode } from "ruvo/jsx-runtime";
import { listPart } from "ruvo/layout";
import type { ListPart } from "ruvo/layout";
import { VirtualList } from "ruvo/list";
import type { VirtualListHandle, VirtualListProps } from "ruvo/list";
import { useState } from "ruvo/state";

export type Section<T> = {
	data: readonly T[];
	/** 区画を見分ける値。省略すると位置で見分ける。 */
	key?: Key;
	title?: string;
	/** この区画だけの行の作り方。 */
	renderItem?: (item: T, index: number, section: Section<T>) => Child;
};

/** `ref` で受け取る一覧への操作。 */
export type SectionListHandle = VirtualListHandle & {
	/** 区画の中の行へ移る。`itemIndex` を省くと見出しへ移る。 */
	scrollToLocation(to: {
		sectionIndex: number;
		itemIndex?: number;
		animated?: boolean;
		viewPosition?: number;
		viewOffset?: number;
	}): void;
};

export type SectionListProps<T> =
	& Omit<
		VirtualListProps<unknown>,
		| "items"
		| "data"
		| "renderItem"
		| "keyOf"
		| "keyExtractor"
		| "numColumns"
		| "columnWrapperStyle"
		| "ItemSeparatorComponent"
		| "stickyHeaderIndices"
		| "onViewableItemsChanged"
		| "ref"
	>
	& {
		ref?: { current: SectionListHandle | null } | ((list: SectionListHandle | null) => void);
		sections: readonly Section<T>[];
		/** 表示する1行分を作る。`index` は区画の中の番号。 */
		renderItem?: (item: T, index: number, section: Section<T>) => Child;
		keyExtractor?: (item: T, index: number) => Key;
		renderSectionHeader?: (section: Section<T>) => Child;
		renderSectionFooter?: (section: Section<T>) => Child;
		/** 同じ区画の行と行の間に置く。 */
		ItemSeparatorComponent?: ListPart;
		/** 区画と区画の間に置く。 */
		SectionSeparatorComponent?: ListPart;
		/** 見出しを端に残す。省略すると `true`。 */
		stickySectionHeadersEnabled?: boolean;
	};

type Entry = { key: Key; render: () => Child };

/** 区画ごとに見出しを付けた長い一覧。 */
export function SectionList<T>(props: SectionListProps<T>): VNode {
	const {
		sections,
		renderItem,
		keyExtractor,
		renderSectionHeader,
		renderSectionFooter,
		ItemSeparatorComponent,
		SectionSeparatorComponent,
		stickySectionHeadersEnabled = true,
		ref,
		...rest
	} = props;
	const entries: Entry[] = [];
	const headers: number[] = [];
	// 区画ごとの、見出しと最初の行の番号。
	const starts: Array<{ head: number; first: number }> = [];

	sections.forEach((section, at) => {
		const name = section.key ?? section.title ?? at;
		const draw = section.renderItem ?? renderItem;
		const head = entries.length;

		if (at > 0 && SectionSeparatorComponent !== undefined) {
			entries.push({ key: `s:${name}`, render: () => listPart(SectionSeparatorComponent) });
		}

		if (renderSectionHeader) {
			headers.push(entries.length);
			entries.push({ key: `h:${name}`, render: () => renderSectionHeader(section) });
		}

		starts.push({ head, first: entries.length });
		section.data.forEach((item, index) => {
			const separated = ItemSeparatorComponent !== undefined && index < section.data.length - 1;

			entries.push({
				key: `i:${name}:${keyExtractor ? keyExtractor(item, index) : index}`,
				render: () => {
					const content = draw?.(item, index, section);

					return separated
						? [content, listPart(ItemSeparatorComponent, { leadingItem: item })]
						: content;
				},
			});
		});

		if (renderSectionFooter) {
			entries.push({ key: `f:${name}`, render: () => renderSectionFooter(section) });
		}
	});

	const [box] = useState(() => ({ ref, starts }));

	box.ref = ref;
	box.starts = starts;

	const [attach] = useState(() => (list: VirtualListHandle | null) => {
		const handle: SectionListHandle | null = list && {
			...list,
			scrollToLocation: ({ sectionIndex, itemIndex, ...to }) => {
				const start = box.starts[sectionIndex];

				if (start) {
					const index = itemIndex === undefined ? start.head : start.first + itemIndex;

					list.scrollToIndex({ index, ...to });
				}
			},
		};

		if (typeof box.ref === "function") {
			box.ref(handle);
		} else if (box.ref) {
			box.ref.current = handle;
		}
	});

	return jsx(VirtualList<Entry>, {
		...(rest as Omit<VirtualListProps<Entry>, "renderItem">),
		ref: ref ? attach : undefined,
		items: entries,
		keyOf: (entry: Entry) => entry.key,
		renderItem: (entry: Entry) => entry.render(),
		stickyHeaderIndices: stickySectionHeadersEnabled ? headers : undefined,
	});
}
