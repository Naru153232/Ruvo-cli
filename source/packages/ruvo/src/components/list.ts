// 仕様書12章の VirtualList。見えている行だけを作り、スクロールに合わせて入れ替える。
// 行の大きさは固定するか、表示した行から順に Engine の通知で確定する。
import { message } from "ruvo/messages";
import { useViewport } from "ruvo/app";
import { Spinner } from "ruvo/controls";
import { builtinLabel } from "ruvo/locale";
import {
	listColumns, listPart, listRow, scrollAttributes, ScrollerContext, TabScrollContext,
	trackScroll, useScrollSource,
} from "ruvo/layout";
import type { ListItemsProps, ScrollPosition, ScrollProps } from "ruvo/layout";
import { jsx } from "ruvo/jsx-runtime";
import type {
	ElementHandle,
	ElementProps,
	Key,
	ScrollEvent,
	VNode,
} from "ruvo/jsx-runtime";
import { useForwardedHandle } from "ruvo/references";
import { useContext, useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";

export type ViewToken<T> = {
	item: T;
	index: number;
	key: Key;
	isViewable: boolean;
};

export type ViewableItemsChanged<T> = { viewableItems: ViewToken<T>[]; changed: ViewToken<T>[] };

/** `ref` で受け取る一覧への操作。 */
export type VirtualListHandle<T = unknown> = ElementHandle & {
	/** 番号の行へ移る。`viewPosition` は 0 が上端、0.5 が中央、1 が下端。 */
	scrollToIndex(to: {
		index: number;
		animated?: boolean;
		viewPosition?: number;
		viewOffset?: number;
	}): void;
	/** 値の行へ移る。 */
	scrollToItem(to: { item: T; animated?: boolean; viewPosition?: number }): void;
	/** 一覧の始まりからの位置(px)へ移る。 */
	scrollToOffset(to: { offset: number; animated?: boolean }): void;
};

export type VirtualListProps<T> =
	& Omit<ElementProps["view"], "children" | "ref">
	& ScrollProps
	& ListItemsProps<T>
	& {
		ref?: { current: VirtualListHandle<T> | null } | ((list: VirtualListHandle<T> | null) => void);
		/**
		 * すべての行で同じ大きさ(px)。縦は高さ、横は幅。区切りも含む。
		 * 省略すると行ごとの大きさを中身に合わせる。
		 */
		itemSize?: number;
		/** キーを保った行の配置変更にかける時間 (ms)。省略時は動かさない。 */
		itemLayoutDuration?: number;
		/** `itemSize` を省略したときの、まだ表示していない行の見積もり(px)。省略すると 44。 */
		estimatedItemSize?: number;
		/** 横に並べて横へスクロールする。 */
		horizontal?: boolean;
		/** 始まりを下(横向きは右)にして、逆向きに並べる。 */
		inverted?: boolean;
		/** 一覧の高さと幅(px)。省略すると CSS か親で決め、画面に収まる分の行を作る。 */
		height?: number;
		width?: number;
		/** 見える範囲の前後に余分に作る行の数。省略すると 4。 */
		overscan?: number;
		/** 最初に見せる値の番号。 */
		initialScrollIndex?: number;
		/** この番号の値の行を、次の見出しに重ねられるまで始まりの端に残す。 */
		stickyHeaderIndices?: readonly number[];
		/** 末尾が近づいたら呼ぶ。続きの読み込みに使う。件数が変わるまで、二度は呼ばない。 */
		onEndReached?: () => void;
		/** `onEndReached` を呼ぶ、末尾までの残りの行の数。省略すると 0 で、末尾の行を作ったとき。 */
		endReachedThreshold?: number;
		/** 残りを、見える範囲の長さの倍数で指定する。`endReachedThreshold` より勝つ。 */
		onEndReachedThreshold?: number;
		/** 始まりが近づいたら呼ぶ。 */
		onStartReached?: () => void;
		/** `onStartReached` を呼ぶ、始まりまでの距離。見える範囲の長さの倍数。省略すると 0。 */
		onStartReachedThreshold?: number;
		/** 見えている値が変わったら呼ぶ。 */
		onViewableItemsChanged?: (info: ViewableItemsChanged<T>) => void;
		/** 行のこの割合(%)が見えたら、見えているとみなす。省略すると 0 で、少しでも見えたとき。 */
		viewabilityConfig?: { itemVisiblePercentThreshold?: number };
		/** 引いて更新する。iOS、macOS、Android だけで届く。 */
		onRefresh?: () => void;
		/** 更新中。先頭に進行中の表示を出し、次の依頼は受け付けない。 */
		refreshing?: boolean;
	};

/** TreeView が閉じた枝の行を残すときに、一覧と受け渡す値。 */
export type ListRows = {
	/** 画面外の行をまとめた余白。各行の実測値とは分け、閉じ終えたら破棄する。 */
	gap?: { index: number; height: number };
	/** 直前に描いた一覧での、行の先頭の位置。一覧が入れる。 */
	offsetOf?: (index: number) => number;
	/** スクロールで行が入れ替わり、参照が付け直された後に呼ぶ。 */
	afterRender?: () => void;
};

/** 大きさが確定した行の位置と、それより前の見積もりとの差の累計。`extra` は1つ多い。 */
type Measured = { indices: number[]; extra: number[] };

type MeasureEvent = {
	width: number;
	height: number;
	/** 一覧の内側の計測だけに付く、子が占める大きさ。 */
	contentWidth?: number;
	contentHeight?: number;
	stopPropagation(): void;
};

/**
 * 一覧の内側の長さ。`grown` は中身に合わせた長さで、CSS や親が長さを決めていないことを表す。
 */
export type ScrollRange = { total?: number; extent?: number; grown?: boolean };

type ListLayout<T> = {
	items: readonly T[];
	horizontal: boolean;
	inverted: boolean;
	rowOffset(index: number, viewPosition: number): number;
};

/** 外に渡す操作から最初の描画の配列を保持せず、最後に確定した配置だけを参照する。 */
function useListHandle<T>(
	ref: VirtualListProps<T>["ref"], box: { current: ListLayout<T> },
): { current: ElementHandle | null } {
	return useForwardedHandle<ElementHandle, VirtualListHandle<T>>(ref, (element) => {
		/** 現在の方向と反転の指定をスクロール先に反映する。 */
		function move(offset: number, animated?: boolean): void {
			const { horizontal, inverted } = box.current;
			const to = inverted ? -offset : offset;

			element.scrollTo(horizontal ? { x: to, animated } : { y: to, animated });
		}

		return {
			...element,
			scrollToOffset: ({ offset, animated }) => move(offset, animated),
			scrollToIndex: ({ index, animated, viewPosition = 0, viewOffset = 0 }) =>
				move(box.current.rowOffset(index, viewPosition) - viewOffset, animated),
			scrollToItem: ({ item, animated, viewPosition = 0 }) => {
				const index = box.current.items.indexOf(item);

				if (index >= 0) {
					move(box.current.rowOffset(index, viewPosition), animated);
				}
			},
		};
	});
}

/** 行数と距離のどちらで判定しても、同じ件数の末尾は一度だけ知らせる。 */
function useEndReached(length: number, near: boolean, notify?: () => void): void {
	const notified = useRef<number | null>(null);

	useEffect(() => {
		if (notified.current === length) {
			return;
		}

		if (near && notify) {
			notified.current = length;
			notify();
		} else {
			// 途中で空になる、または件数が変わって端から離れた場合も、次の通知を許す。
			notified.current = null;
		}
	}, [near, length, !!notify]);
}

/**
 * 長い一覧を表示する。画面の外へ出た行は破棄するので、残したい値は行の外の state に持つ。
 * 行の間隔は `gap` ではなく行の中身に含める。
 */
export function VirtualList<T>(props: VirtualListProps<T>): VNode {
	const {
		items: givenItems,
		data,
		renderItem,
		keyOf: givenKeyOf,
		keyExtractor,
		ListHeaderComponent,
		ListFooterComponent,
		ListEmptyComponent,
		empty,
		ItemSeparatorComponent,
		numColumns,
		columnWrapperStyle,
		itemSize,
		itemLayoutDuration = 0,
		estimatedItemSize = 44,
		horizontal = false,
		inverted = false,
		height,
		width,
		overscan = 4,
		initialScrollIndex,
		stickyHeaderIndices,
		onEndReached,
		endReachedThreshold = 0,
		onEndReachedThreshold,
		onStartReached,
		onStartReachedThreshold = 0,
		onViewableItemsChanged,
		viewabilityConfig,
		onRefresh,
		refreshing = false,
		class: given,
		className,
		style,
		onScroll,
		ref,
		...others
	} = props;
	// 並べ替え中の行と確定の通知は SDK 内で使い、表示要素には渡さない。
	const { ruvoKeep: keep, ruvoReordered, ruvoScrollRange, ruvoRows, ...passed } =
		others as typeof others & {
			ruvoKeep?: number;
			ruvoReordered?: boolean;
			ruvoScrollRange?: ScrollRange;
			ruvoRows?: ListRows;
		};
	const rest = scrollAttributes(passed);
	const items = givenItems ?? data ?? [];
	const keyOf = givenKeyOf ?? keyExtractor;
	const columns = listColumns(numColumns);
	const estimate = itemSize ?? estimatedItemSize;

	if (!Number.isFinite(estimate) || estimate <= 0) {
		throw new Error(message("list.size"));
	}

	if (horizontal && columns > 1) {
		throw new Error(message("list.horizontal_columns"));
	}

	const viewport = useViewport();
	const tabScroll = useContext(TabScrollContext);
	const initial = Math.max(Math.floor((initialScrollIndex ?? 0) / columns), 0);
	const [scrolled, setScrolled] = useState(initial);
	// 端の判定に使う座標は常に更新し、描画が必要なときだけ版を進める。
	// 高さの変更を挟んで同じ座標に戻ったときも、前回の版とは異なる。
	const [live] = useState(() => ({ at: initial * estimate }));
	const [, redrawPosition] = useState(0);
	const offset = live.at;

	/** 位置の変化を覚え、表示範囲や端の判定に影響するときに描き直す。 */
	const setPosition = (value: number, redraw: boolean): void => {
		if (live.at !== value) {
			live.at = value;

			if (redraw) {
				redrawPosition((version) => version + 1);
			}
		}
	};
	const [headerSize, setHeaderSize] = useState(0);
	// 確定した大きさは行の key ごとに覚える。変わったら描き直す。
	const [sizes] = useState(() => new Map<Key, number>());
	const [, setMeasured] = useState(0);

	// 以降の番号は行の番号。1行の値は `columns` 件。
	const count = Math.ceil(items.length / columns);
	// CSS の class や親の伸縮で決まった実際の長さで、表示範囲を覆うだけの行を作る。中身に
	// 合わせて伸びた長さは全件の長さなので使わず、指定の値か画面の大きさで仮想化する。
	const [room] = useState(() => ({ inner: undefined as number | undefined, grown: false }));
	const fixed = horizontal ? width : height;
	const extent = room.inner === undefined || room.grown
		? fixed ?? (horizontal ? viewport.width : viewport.height)
		: room.inner;
	// 並べ替え一覧は、長さの指定がなければ外側の入れ物でスクロールするので、全行を作る。
	const all = ruvoScrollRange !== undefined && fixed === undefined && room.grown;

	/** 行を見分ける値。 */
	const keyAt = (index: number): Key =>
		keyOf ? keyOf(items[index * columns] as T, index * columns) : index;

	const gap = ruvoRows?.gap;
	/** 余白は他の行の実測値を使わず、大きさを固定する。 */
	const fixedAt = (index: number) => gap?.index === index ? gap.height : itemSize;
	/** 確定した大きさ。まだなければ見積もり。 */
	const sizeAt = (index: number): number => fixedAt(index) ?? sizes.get(keyAt(index)) ?? estimate;

	/** 行の key から位置を引く表。行を作るたびに全件を見ないよう、items が変わったときだけ作る。 */
	const [cache] = useState(() => ({
		items: null as readonly T[] | null,
		positions: null as Map<Key, number> | null,
		estimate: 0,
		count: 0,
		columns,
		keyOf,
		measured: null as Measured | null,
	}));

	if (cache.items !== items || cache.estimate !== estimate || cache.count !== count ||
		cache.columns !== columns || cache.keyOf !== keyOf) {
		cache.items = items;
		cache.count = count;
		cache.columns = columns;
		cache.keyOf = keyOf;
		cache.estimate = estimate;
		cache.positions = null;
		cache.measured = null;
	}

	/** key の行の位置。今の items にない key は -1。 */
	const positionOf = (key: Key): number => {
		if (!keyOf) {
			return typeof key === "number" && key < count ? key : -1;
		}

		if (!cache.positions) {
			const positions = new Map<Key, number>();

			for (let index = 0; index < count; index++) {
				positions.set(keyAt(index), index);
			}

			cache.positions = positions;
		}

		return cache.positions.get(key) ?? -1;
	};

	// 位置をキーにする一覧も同じ条件で整理する。短い絞り込みには余裕を残す。
	if (sizes.size && (count === 0 || itemSize !== undefined)) {
		sizes.clear();
		cache.measured = null;
	} else if (sizes.size > count * 2 + 200) {
		for (const known of sizes.keys()) {
			if (positionOf(known) < 0) {
				sizes.delete(known);
			}
		}

		cache.measured = null;
	}

	/** 大きさが確定した行を位置の順に並べ、見積もりとの差の累計を持つ。 */
	const measured = (): Measured => {
		if (cache.measured) {
			return cache.measured;
		}

		const rows: Array<[number, number]> = gap ? [[gap.index, gap.height]] : [];

		for (const [key, size] of sizes) {
			const index = positionOf(key);

			if (index >= 0) {
				rows.push([index, size]);
			}
		}

		rows.sort((a, b) => a[0] - b[0]);

		const indices = rows.map(([index]) => index);
		const extra = [0];

		for (const [, size] of rows) {
			extra.push(extra.at(-1)! + size - estimate);
		}

		cache.measured = { indices, extra };

		return cache.measured;
	};

	/** `index` より前の確定した行の、見積もりとの差の合計。 */
	const extraBefore = (index: number): number => {
		const { indices, extra } = measured();
		let low = 0;
		let high = indices.length;

		while (low < high) {
			const middle = (low + high) >>> 1;

			if (indices[middle]! < index) {
				low = middle + 1;
			} else {
				high = middle;
			}
		}

		return extra[low]!;
	};

	/** 行の先頭の位置。 */
	const offsetOf = (index: number): number => {
		if (itemSize !== undefined) {
			return index * itemSize;
		}

		return index * estimate + extraBefore(index);
	};

	/** `from` 以上 `to` 未満の行の大きさの合計。 */
	const span = (from: number, to: number): number => offsetOf(to) - offsetOf(from);

	/** `from` から `step` の向きに、見える範囲を覆う行の数。端で1行はみ出す分を足す。 */
	const covering = (from: number, step: 1 | -1): number => {
		let rows = 0;
		let covered = 0;

		for (let index = from; index >= 0 && index < count && covered < extent; index += step) {
			covered += sizeAt(index);
			rows++;
		}

		return rows + 1;
	};

	/** スクロール位置にある行の番号。 */
	const indexAt = (offset: number): number => {
		if (itemSize !== undefined) {
			return Math.max(Math.floor(offset / itemSize), 0);
		}

		// 行の先頭の位置は番号の順に増えるので、二分探索で探す。
		let low = 0;
		let high = Math.max(count - 1, 0);

		while (low < high) {
			const middle = (low + high + 1) >>> 1;

			if (offsetOf(middle) <= offset) {
				low = middle;
			} else {
				high = middle - 1;
			}
		}

		return low;
	};

	// 階層の一覧は途中の行が増減するので、覚えた番号ではなくスクロール位置から求める。
	const current = ruvoRows ? indexAt(live.at) : scrolled;
	// 件数が減ると Engine はスクロールを戻すが通知しないので、ここでも範囲に収める。
	const first = Math.min(current, Math.max(count - covering(count - 1, -1), 0));
	const extra = Math.max(Math.floor(overscan), 0);
	const start = all ? 0 : Math.max(first - extra, 0);
	// 先頭の行は大部分が画面の外にあり得るので、次の行から数える。
	const end = all ? count : Math.min(first + 1 + covering(first + 1, 1) + extra, count);

	// 行が減っても表示範囲の通知に古い位置を使わない。件数が戻っても同じ位置を保つ。
	const hasHeader = ListHeaderComponent !== undefined || refreshing;
	const headerLength = hasHeader ? headerSize : 0;
	const total = offsetOf(count) + headerLength;
	const [last] = useState(() => ({ count, total, extent }));
	// フッターまで進める一覧は、縮小したときだけ行の範囲に戻す。
	const limit = Math.max(total - extent, 0);
	const shrunk = count < last.count || total < last.total || extent > last.extent;
	const position = ListFooterComponent === undefined || shrunk ? Math.min(offset, limit) : offset;

	useEffect(() => {
		const fewer = count < last.count;

		last.count = count;
		last.total = total;
		last.extent = extent;

		if ((fewer || ruvoRows) && first !== scrolled) {
			setScrolled(first);
		}

		if (offset !== position) {
			setPosition(position, true);
		}
	}, [count, total, extent, position, offset, first]);

	// 余分に作る行は数えず、見える範囲の末尾で判定する。
	const visibleEnd = Math.min(first + covering(first, 1), count);
	const endLength = extent * Math.max(onEndReachedThreshold ?? 0, 0);
	const nearEnd = count > 0 && (onEndReachedThreshold === undefined
		? visibleEnd >= count - Math.max(endReachedThreshold, 0)
		: total - position - extent <= endLength);

	// 複数列では末尾の行数が変わらなくても、件数が増えることがある。
	useEndReached(items.length, nearEnd, onEndReached);

	/** 主な向きの大きさを style にする。 */
	const along = (size: number) => (horizontal ? { width: size } : { height: size });

	/** 大きさを Engine に知らせてもらう属性。 */
	const measuring = (set: (size: number) => void) => ({
		"data-ruvo-measure": true,
		onMeasure: (event: MeasureEvent) => {
			event.stopPropagation();
			set(horizontal ? event.width : event.height);
		},
	});

	const sticky = new Set((stickyHeaderIndices ?? []).map((index) => Math.floor(index / columns)));

	// 行の番号はデータ内の絶対位置。スクロールによる表示範囲の変化では変わらない。
	const transition = keyOf && !viewport.reducedMotion && columns === 1
		&& Number.isFinite(itemLayoutDuration) && itemLayoutDuration > 0
		? `transform ${itemLayoutDuration}ms ease-out` : undefined;

	/** 行を1つ作る。 */
	const rowAt = (index: number): VNode => {
		const key = keyAt(index);
		// 固定の大きさでは中身を切り取り、そうでなければ Engine に大きさを知らせてもらう。
		const fixedSize = fixedAt(index);
		const animate = transition && !sticky.has(index);
		const sizeStyle = fixedSize === undefined ? undefined : { ...along(fixedSize), overflow: "hidden" };
		const sizing = fixedSize === undefined
			? measuring((size) => {
				if (sizes.get(key) !== size) {
					sizes.set(key, size);
					cache.measured = null;
					setMeasured((version) => version + 1);
				}
			})
			: undefined;

		return jsx(
			"view",
			{
				class: sticky.has(index)
					? "ruvo-virtual-list-row ruvo-sticky-header"
					: "ruvo-virtual-list-row",
				...sizing,
				style: animate ? { ...sizeStyle, transition } : sizeStyle,
				ruvoLayoutIndex: animate ? index : undefined,
				// 行の中のスクロールは、一覧の位置として扱わない。
				onScroll: (event: ScrollEvent) => event.stopPropagation(),
				children: listRow(props, items, index * columns, columns),
			},
			key,
		);
	};

	const rows: VNode[] = [];
	// 始まりより前の見出しは、一番近いものだけを残して端に表示し続ける。
	const pinned = Math.max(-1, ...[...sticky].filter((index) => index < start));

	/** 作る範囲の外の行と、範囲との間の余白。 */
	const blank = (from: number, to: number): VNode =>
		jsx("view", { "aria-hidden": true, style: along(span(from, to)) }, `ruvo-gap-${from < start ? "above" : "below"}`);
	// 引いている行などは、上下どちらの外にあっても残す。
	const above = keep !== undefined && keep < start ? keep : pinned >= 0 ? pinned : undefined;
	const below = keep !== undefined && keep >= end && keep < count ? keep : undefined;

	if (above !== undefined) {
		rows.push(rowAt(above), blank(above + 1, start));
	}

	for (let index = start; index < end; index++) {
		rows.push(rowAt(index));
	}

	if (below !== undefined) {
		rows.push(blank(end, below), rowAt(below));
	}

	// 作らない行の分を前後の余白にして、スクロールできる量を全件分に保つ。
	const before = jsx("view", {
		"aria-hidden": true,
		style: along(span(0, above ?? start)),
	});
	const after = jsx("view", {
		"aria-hidden": true,
		style: along(span(below === undefined ? end : below + 1, count)),
	});

	/** 先頭と末尾の部品。 */
	const header = hasHeader
		? jsx("view", {
			class: "ruvo-list-header",
			...measuring(setHeaderSize),
			onScroll: (event: ScrollEvent) => event.stopPropagation(),
			children: [
				refreshing ? jsx(Spinner, { "aria-label": builtinLabel("refreshing") }) : null,
				listPart(ListHeaderComponent),
			],
		})
		: null;

	/** 列ごとに、表示行の中の値を見分ける。 */
	const itemKey = (index: number): Key => (keyOf ? keyOf(items[index] as T, index) : index);

	/** 見えている値を調べる。 */
	const viewable = (): number[] => {
		const need = (viewabilityConfig?.itemVisiblePercentThreshold ?? 0) / 100;
		const top = position - headerLength;
		const found: number[] = [];

		for (let row = start; row < end; row++) {
			const from = offsetOf(row);
			const size = sizeAt(row);
			const shown = Math.min(from + size, top + extent) - Math.max(from, top);

			if (shown > 0 && shown >= size * need) {
				for (let index = row * columns; index < (row + 1) * columns; index++) {
					if (index < items.length) {
						found.push(index);
					}
				}
			}
		}

		return found;
	};

	// 位置とキーを別々に比べ、同じ位置の差し替えやキーの型の違いも拾う。
	const visible = onViewableItemsChanged
		? viewable().map((index) => ({ index, key: itemKey(index) })) : [];
	const [seen] = useState(() => ({ tokens: new Map<Key, ViewToken<T>>() }));

	useEffect(() => {
		if (!onViewableItemsChanged) {
			seen.tokens.clear();
			return;
		}

		const next = new Map<Key, ViewToken<T>>();

		for (const { index, key } of visible) {
			next.set(key, { item: items[index] as T, index, key, isViewable: true });
		}

		const changed = [...next.values()].filter((token) =>
			seen.tokens.get(token.key)?.index !== token.index);

		for (const [key, token] of seen.tokens) {
			if (!next.has(key)) {
				changed.push({ ...token, isViewable: false });
			}
		}

		seen.tokens = next;

		if (changed.length > 0) {
			onViewableItemsChanged({ viewableItems: [...next.values()], changed });
		}
	}, [!!onViewableItemsChanged, ...visible.flatMap(({ index, key }) => [index, key])]);

	// 始まりに戻るたびに一度だけ呼ぶ。
	const startLength = extent * Math.max(onStartReachedThreshold, 0);
	const nearStart = count > 0 && position <= startLength;

	useEffect(() => {
		if (nearStart) {
			onStartReached?.();
		}
	}, [nearStart, !!onStartReached]);

	/** 指定した行の表示位置を求める。 */
	const rowOffset = (index: number, viewPosition: number): number => {
		const row = Math.min(Math.max(Math.floor(index / columns), 0), Math.max(count - 1, 0));
		const space = viewPosition * Math.max(extent - sizeAt(row), 0);

		return Math.max(headerLength + offsetOf(row) - space, 0);
	};
	const layout = { rowOffset, items, horizontal, inverted };
	const box = useRef(layout);

	// 参照を付け直さなくても、最後に表示できた行と向きで移動する。
	useLayoutEffect(() => {
		box.current = layout;

		if (ruvoRows) {
			ruvoRows.offsetOf = offsetOf;
			ruvoRows.afterRender?.();
		}

		// 持ち上げた行のはみ出しを含まない長さを、表示範囲の実測値と組み合わせる。
		if (ruvoScrollRange) {
			ruvoScrollRange.total = total;
		}
	}, [layout]);

	const attach = useListHandle(ref, box);

	// 最初の位置は一度だけ指定する。
	const [startAt] = useState(() => {
		if (!initialScrollIndex) {
			return undefined;
		}

		const to = (inverted ? -1 : 1) * offsetOf(Math.min(initial, Math.max(count - 1, 0)));

		return horizontal ? `${to},` : `,${to}`;
	});
	const startOffset = (inverted ? -1 : 1) * position;
	const scroll = useRef<ScrollPosition>({
		left: startAt && horizontal ? startOffset : passed.contentOffset?.x ?? 0,
		top: startAt && !horizontal ? startOffset : passed.contentOffset?.y ?? 0,
	});
	const source = useScrollSource(scroll.current);

	const names = [
		"ruvo-scroll-view ruvo-virtual-list",
		horizontal ? "ruvo-horizontal" : undefined,
		className ?? given,
	]
		.filter(Boolean)
		.join(" ");
	let sized = style;

	if (inverted) {
		const reverse = horizontal ? "row-reverse" : "column-reverse";

		sized = typeof style === "string"
			? `flex-direction: ${reverse}; ${style}`
			: { flexDirection: reverse, ...style };
	}

	if (height !== undefined || width !== undefined) {
		const size = {
			...(height === undefined ? {} : { height }),
			...(width === undefined ? {} : { width }),
		};
		const text = Object.entries(size)
			.map(([name, value]) => `${name}: ${value}px;`)
			.join(" ");

		sized = typeof sized === "string" ? `${text} ${sized}` : { ...size, ...sized };
	}

	const list = jsx("view", {
		// 中身が収まっていても、引いて更新できるようにする。
		...(onRefresh ? { alwaysBounceVertical: !horizontal } : {}),
		...rest,
		// 枠線や余白を除いた内側の大きさと、子が占める大きさを受け取る。
		"data-ruvo-measure": "content",
		onMeasure: (event: MeasureEvent) => {
			event.stopPropagation();

			const inner = horizontal ? event.width : event.height;
			const content = horizontal ? event.contentWidth : event.contentHeight;
			const grown = content !== undefined && Math.abs(content - inner) < 0.5;

			if (ruvoScrollRange) {
				ruvoScrollRange.extent = inner;
				ruvoScrollRange.grown = grown;
			}

			if (room.inner !== inner || room.grown !== grown) {
				// 中身に合わせた長さは行を作るほど変わる。使わないので、描き直さない。
				const redraw = room.grown !== grown || !grown;

				room.inner = inner;
				room.grown = grown;

				if (redraw) {
					setMeasured((version) => version + 1);
				}
			}
		},
		ref: ref ? attach : undefined,
		class: names,
		style: sized,
		contentOffset: startAt ?? rest.contentOffset,
		onRefresh: onRefresh && (() => {
			if (!refreshing) {
				onRefresh();
			}
		}),
		// 行の大きさが確定して位置がずれないように、Engine に基準の行を保たせる。
		"data-ruvo-anchor": itemSize === undefined ? (horizontal ? "x" : "y") : null,
		// 今回の配置だけ行を追わない。次の実測が JS の再描画より先でも補正を再開できる。
		ruvoReorder: ruvoReordered || undefined,
		onScroll: (event: ScrollEvent) => {
			// 同じ行が見えていても、行の中で開いた候補の位置は更新する。
			trackScroll(scroll.current, event);

			// 逆向きに並べた一覧では、始まりから負の向きに動く。
			const at = Math.abs(horizontal ? event.left : event.top);

			if (tabScroll && !horizontal) {
				tabScroll(inverted ? -event.top : event.top, live.at);
			}

			// 行が変わらない間は同じ値になり、描き直さない。
			setScrolled(indexAt(Math.max(at - headerLength, 0)));

			// 端までの距離だけを知らせるときは、近いかどうかが変わった場合だけ描き直す。
			const changed = !!onViewableItemsChanged ||
				(!!onStartReached && count > 0 && (at <= startLength) !== nearStart) ||
				(!!onEndReached && onEndReachedThreshold !== undefined && count > 0 &&
					(total - at - extent <= endLength) !== nearEnd);

			setPosition(at, changed);

			onScroll?.(event);
		},
		children: [
			header,
			before,
			rows,
			after,
			items.length === 0 ? listPart(ListEmptyComponent ?? empty) : null,
			ListFooterComponent === undefined ? null : listPart(ListFooterComponent),
		],
	});

	return jsx(ScrollerContext.Provider, { value: source, children: list });
}
