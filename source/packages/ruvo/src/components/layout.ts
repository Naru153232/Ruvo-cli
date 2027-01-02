// 仕様書12章のレイアウト部品。View にクラスを付けて組み合わせるだけにする。
// 見た目の既定値は Engine の default.css にあり、アプリの CSS はいつも優先する。
import { useViewport } from "ruvo/app";
import { message } from "ruvo/messages";
import { createContext, useContext, useMemo, useRef } from "ruvo/state";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child,
	Component,
	ElementHandle,
	ElementProps,
	ElementRef,
	Key,
	ScrollEvent,
	Style,
	VNode,
} from "ruvo/jsx-runtime";

type ViewProps = ElementProps["view"];

/** 既定のクラスをアプリのクラスの前に付けて View を作る。 */
function view(name: string, props: ViewProps): VNode {
	const { class: given, className, ...rest } = props;
	const names = [name, className ?? given].filter(Boolean).join(" ");

	return jsx("view", { ...rest, class: names });
}

export type FlexProps = ViewProps & {
	/** 並びと直角の向きの揃え方(`align-items`)。 */
	align?: "start" | "center" | "end" | "stretch" | "baseline";
	/** 並びの向きの揃え方(`justify-content`)。 */
	justify?: "start" | "center" | "end" | "between" | "around" | "evenly";
	/** 収まらないときに折り返す。 */
	wrap?: boolean;
	/** 逆向きに並べる。 */
	reverse?: boolean;
};

const PLACE: Record<string, string> = {
	start: "flex-start",
	end: "flex-end",
	between: "space-between",
	around: "space-around",
	evenly: "space-evenly",
};

/** 属性で指定した宣言を `style` の前に足す。後に書いた `style` の指定が勝つ。 */
function withStyle(
	declarations: Record<string, string | undefined>,
	style: Style | undefined,
): Style | undefined {
	const given = Object.entries(declarations).filter(([, value]) => value !== undefined);

	if (given.length === 0) {
		return style;
	}

	if (typeof style === "string") {
		return `${given.map(([name, value]) => `${name}: ${value}`).join("; ")}; ${style}`;
	}

	return { ...Object.fromEntries(given), ...style } as Style;
}

/** `Row` と `Column` を作る。 */
function flex(name: string, direction: "row" | "column", props: FlexProps): VNode {
	const { align, justify, wrap, reverse, style, ...rest } = props;

	return view(name, {
		...rest,
		style: withStyle(
			{
				"align-items": align && (PLACE[align] ?? align),
				"justify-content": justify && (PLACE[justify] ?? justify),
				"flex-wrap": wrap ? "wrap" : undefined,
				"flex-direction": reverse ? `${direction}-reverse` : undefined,
			},
			style,
		),
	});
}

/** 子を横に並べる。 */
export const Row: Component<FlexProps> = (props) => flex("ruvo-row", "row", props);

/** 子を縦に並べる。 */
export const Column: Component<FlexProps> = (props) => flex("ruvo-column", "column", props);

/** スクロールする部品(`ScrollView`、`VirtualList`、`RefreshView`)に共通の属性。 */
export type ScrollProps = {
	/** 指やホイールで動かせるようにする。省略すると `true`。`ref` の操作はいつでも動く。 */
	scrollEnabled?: boolean;
	/** スクロールバーを出す。省略すると `true`。 */
	showsHorizontalScrollIndicator?: boolean;
	showsVerticalScrollIndicator?: boolean;
	/** スクロールバーを出したままにする。 */
	persistentScrollbar?: boolean;
	/** スクロールバーの色。 */
	indicatorStyle?: "default" | "black" | "white";
	/** 端より先へ引けるようにする。省略すると `true`。引けるのは iOS、macOS、Android。 */
	bounces?: boolean;
	/** 中身が収まる向きにも引けるようにする。iOS、macOS、Android。 */
	alwaysBounceHorizontal?: boolean;
	alwaysBounceVertical?: boolean;
	/** `never` は引けなくする。`always` は中身が収まっても縦に引ける。iOS、macOS、Android。 */
	overScrollMode?: "auto" | "always" | "never";
	/** 慣性の弱まり方。数値は 1 ミリ秒ごとに残る速さの割合(0 より大きく 1 より小さい)。 */
	decelerationRate?: "normal" | "fast" | number;
	/** 枠の大きさごとに止める。 */
	pagingEnabled?: boolean;
	/** この間隔ごとに止める(px)。`pagingEnabled` より勝つ。 */
	snapToInterval?: number;
	/** これらの位置で止める(px)。`snapToInterval` より勝つ。 */
	snapToOffsets?: readonly number[];
	/** `snapToInterval` の位置を、枠のどこに合わせるか。 */
	snapToAlignment?: "start" | "center" | "end";
	/** `false` にすると、最初の位置より前では自由に止まる。 */
	snapToStart?: boolean;
	/** `false` にすると、最後の位置より後では自由に止まる。 */
	snapToEnd?: boolean;
	/** 1 回の操作で、隣の止まる位置までしか進まない。 */
	disableIntervalMomentum?: boolean;
	/** 指で動かし始めたら、キーボードを閉じる。 */
	keyboardDismissMode?: "none" | "on-drag";
	/** 指で動かし始めた。 */
	onScrollBeginDrag?: (event: ScrollEvent) => void;
	/** 指を離した。 */
	onScrollEndDrag?: (event: ScrollEvent) => void;
	/** 指を離した後の慣性が始まった。 */
	onMomentumScrollBegin?: (event: ScrollEvent) => void;
	/** 慣性が止まった。 */
	onMomentumScrollEnd?: (event: ScrollEvent) => void;
	/** 中身の大きさが決まったときと変わったときに呼ぶ。 */
	onContentSizeChange?: (width: number, height: number) => void;
	/** 中身の位置(px)。値を変えるたびに、その位置へ移る。 */
	contentOffset?: { x?: number; y?: number };
};

export type ScrollViewProps = ViewProps & ScrollProps & {
	/** 横に並べて横へスクロールする。 */
	horizontal?: boolean;
	/** 子をまとめる内側の枠の指定。 */
	contentContainerStyle?: Style;
	/** 中身が枠より小さいときに、中央に置く。 */
	centerContent?: boolean;
	/** この番号の子を、次の見出しに重ねられるまで上端に残す。 */
	stickyHeaderIndices?: readonly number[];
};

type ContentSizeEvent = { width: number; height: number; stopPropagation(): void };

/** `onContentSizeChange` と `contentOffset` を、Engine が読む属性に変える。 */
export function scrollAttributes(props: Record<string, any>): Record<string, any> {
	const { onContentSizeChange, contentOffset, ...rest } = props;

	if (onContentSizeChange) {
		rest["data-ruvo-content-size"] = true;
		rest.onContentSizeChange = (event: ContentSizeEvent) => {
			event.stopPropagation();
			onContentSizeChange(event.width, event.height);
		};
	}

	if (contentOffset) {
		rest.contentOffset = `${contentOffset.x ?? ""},${contentOffset.y ?? ""}`;
	}

	return rest;
}

/** 指定した番号の子を、上端に残る枠で包む。 */
function withSticky(children: Child, indices: readonly number[]): Child[] {
	const list = [children]
		.flat(Infinity as 1)
		.filter((child) => child !== null && child !== undefined && typeof child !== "boolean");

	return list.map((child, index) => {
		if (!indices.includes(index)) {
			return child;
		}

		const key = typeof child === "object" ? (child as VNode).key : null;

		return jsx("view", { class: "ruvo-sticky-header", children: child }, key ?? undefined);
	});
}

/** 開いている候補にだけ、欄が画面上で動いた距離を伝える。 */
export type ScrollPosition = {
	top: number;
	left?: number;
	listeners?: Set<(dx: number, dy: number) => void>;
};

/** 指で引いている間に自動でスクロールする縦の入れ物。 */
export type Scroller = ScrollPosition & { element: ElementHandle | null };
type ScrollSource = {
	current: Scroller | null;
	position: ScrollPosition;
	parent: ScrollSource | null;
};

/** 並べ替えには一番近い縦の ScrollView を渡し、開いた候補には途中の一覧の移動も伝える。 */
export const ScrollerContext = createContext<ScrollSource | null>(null);

/** スクロールのたびにコンテキストを作り直したり、行を描き直したりしない。 */
export function useScrollSource(position: ScrollPosition, vertical?: Scroller): ScrollSource {
	const parent = useContext(ScrollerContext);

	return useMemo(() => ({
		current: vertical ?? parent?.current ?? null, position, parent,
	}), [vertical, position, parent]);
}

/** 下タブの内容にある縦の入れ物が、移動前後の位置を知らせる。横の入れ物は除く。 */
export const TabScrollContext = createContext<((top: number, before: number) => void) | undefined>(undefined);

/** 選択欄や手前の面でのスクロールは、背後のタブを縮めたり戻したりしない。 */
export function withoutTabScroll(children: Child): VNode {
	return jsx(TabScrollContext.Provider, { value: undefined, children });
}

/** 通知は動いた要素だけに届く。移動前の位置との差を、購読中の欄に伝える。 */
export function trackScroll(scroller: ScrollPosition, event: ScrollEvent): void {
	const left = event.left ?? 0;
	const top = event.top ?? 0;
	const dx = (scroller.left ?? 0) - left;
	const dy = scroller.top - top;

	scroller.left = left;
	scroller.top = top;

	if (scroller.listeners && (dx || dy)) {
		for (const update of scroller.listeners) {
			update(dx, dy);
		}
	}
}

/** 要素を、入れ物とアプリの `ref` の両方に渡す。 */
export function shareRef(own: { element: ElementHandle | null }, given?: ElementRef): ElementRef {
	return (element) => {
		own.element = element;

		if (typeof given === "function") {
			given(element);
		} else if (given) {
			given.current = element;
		}
	};
}

/** 中身が収まらないときにスクロールする。`horizontal` で横向きにする。 */
export const ScrollView: Component<ScrollViewProps> = (props) => {
	const { horizontal, contentContainerStyle, centerContent, stickyHeaderIndices, ...given } =
		props;
	const rest = scrollAttributes(given);
	const own = useRef<Scroller>({
		element: null, top: given.contentOffset?.y ?? 0, left: given.contentOffset?.x ?? 0,
	});
	const source = useScrollSource(own.current, horizontal ? undefined : own.current);
	const tabScroll = useContext(TabScrollContext);
	const attach = useMemo(() => shareRef(own.current, given.ref), [given.ref]);
	const onScroll = rest.onScroll;

	if (!horizontal) {
		rest.ref = attach;
	}

	rest.onScroll = (event: ScrollEvent) => {
		if (!horizontal) {
			tabScroll?.(event.top, own.current.top);
		}

		trackScroll(own.current, event);
		onScroll?.(event);
	};

	if (stickyHeaderIndices?.length) {
		rest.children = withSticky(rest.children, stickyHeaderIndices);
	}

	// 内側の枠は、使うときだけ作る。
	if (contentContainerStyle !== undefined || centerContent) {
		rest.children = jsx("view", {
			class: centerContent ? "ruvo-scroll-content ruvo-center-content" : "ruvo-scroll-content",
			style: contentContainerStyle,
			children: rest.children,
		});
	}

	return jsx(ScrollerContext.Provider, {
		value: source,
		children: view(horizontal ? "ruvo-scroll-view ruvo-horizontal" : "ruvo-scroll-view", rest),
	});
};

export type Edge = "top" | "right" | "bottom" | "left";

export type SafeAreaViewProps = ViewProps & {
	/** 避ける辺。省略すると4辺すべて。 */
	edges?: readonly Edge[];
};

/**
 * 切り欠き、ステータスバー、ホームバー、キーボードを自動で避けて中身を置く。
 * 幅は Engine が画面の状態から決めるので、回転や大きさの変化にも追従する。
 */
export const SafeAreaView: Component<SafeAreaViewProps> = (props) => {
	const { edges = ["top", "right", "bottom", "left"], ...rest } = props;
	const sides = edges.map((edge) => `ruvo-safe-${edge}`);

	return view(["ruvo-safe-area", ...sides].join(" "), rest);
};

export type KeyboardAvoidingViewProps = ViewProps & {
	/**
	 * 避け方。省略すると `padding`(下を空ける)。`position` は中身ごと上へ動かす。
	 * `height` は Ruvo では `padding` と同じ結果になる。
	 */
	behavior?: "padding" | "height" | "position";
	/** `false` は避けない。 */
	enabled?: boolean;
	/** キーボードの高さに足す長さ。画面の上端とこの枠の間にヘッダーがあるときに使う。 */
	keyboardVerticalOffset?: number;
};

/**
 * キーボードの高さだけ下を空けて、入力欄が隠れないようにする。画面の下まで届く枠に使う。
 * 切り欠きも避けるときは `SafeAreaView` を使う。そちらもキーボードを避ける。
 */
export const KeyboardAvoidingView: Component<KeyboardAvoidingViewProps> = (props) => {
	const { behavior = "padding", enabled = true, keyboardVerticalOffset, style, ...rest } = props;
	// 足す長さがある枠だけが、画面の状態の変化で描き直される。
	const height = keyboardVerticalOffset ? useViewport().keyboardHeight : 0;
	const shown = height > 0
		? withStyle({ "--ruvo-keyboard-space": `${height + keyboardVerticalOffset!}px` }, style)
		: style;
	const name = behavior === "position" ? "ruvo-keyboard-lifting" : "ruvo-keyboard-avoiding";

	return view(enabled ? name : "", { ...rest, style: shown });
};

export type GlassViewProps = ViewProps & {
	/** `clear` は背景がより透ける。省略すると `regular`。 */
	variant?: "regular" | "clear";
	/** ガラスに重ねる色。透ける色を指定する。 */
	tint?: string;
	/**
	 * 触れている間にガラスを反応させる。省略すると `false`。
	 * iOS 26 以降は OS の反応になり、iOS 以外は少し大きくする。
	 */
	interactive?: boolean;
};

/**
 * 後ろをぼかす半透明の面。どの OS でも子に部品を置ける。
 * iOS 26 以降は OS の Liquid Glass になり、ほかは Ruvo がぼかして描く。
 */
export const GlassView: Component<GlassViewProps> = (props) => {
	const { variant = "regular", tint, interactive, style, ...rest } = props;
	const frost = variant === "clear" ? "ruvo-glass ruvo-glass-clear" : "ruvo-glass";
	const name = interactive ? `${frost} ruvo-glass-interactive` : frost;
	let shown = style;

	// 後に書いた `style` の指定が勝つ。
	if (tint !== undefined) {
		shown = typeof style === "string"
			? `background-color: ${tint}; ${style}`
			: { backgroundColor: tint, ...style };
	}

	// data-glass を持つ要素は、iOS 26 以降で Engine が OS のガラスにする。
	return view(name, {
		...rest,
		style: shown,
		"data-glass": variant,
		"data-tint": tint,
		"data-glass-interactive": interactive ? "true" : undefined,
	} as ViewProps);
};

export type GlassContainerProps = ViewProps & {
	/** この距離(px)より近い `GlassView` が、つながって見える。省略すると 16。 */
	spacing?: number;
};

/**
 * 中の `GlassView` を一まとまりにして、近いものを 1 つの形につなげる。
 * iOS 26 と macOS 26 以降は OS の Liquid Glass がつなげ、ほかは Ruvo が輪郭をつないで描く。
 */
export const GlassContainer: Component<GlassContainerProps> = (props) => {
	const { spacing = 16, ...rest } = props;

	return view("ruvo-glass-container", {
		...rest,
		"data-glass-container": String(spacing),
	} as ViewProps);
};

/** 広い画面で中身の幅を抑えて中央に置く。 */
export const Container: Component<ViewProps & { maxWidth?: number | string }> = (props) => {
	const { maxWidth, style, ...rest } = props;
	const width = typeof maxWidth === "number" ? `${maxWidth}px` : maxWidth;

	return view("ruvo-container", { ...rest, style: withStyle({ "max-width": width }, style) });
};

/** 並びの残りの空間を埋める。`size` を指定すると、その長さ(px)だけ空ける。 */
export const Spacer: Component<ViewProps & { size?: number }> = (props) => {
	const { size, style, ...rest } = props;
	const fixed = size === undefined ? undefined : `0 0 ${size}px`;

	return view("ruvo-spacer", {
		"aria-hidden": true,
		...rest,
		style: withStyle({ flex: fixed }, style),
	});
};

export type DividerProps = ViewProps & {
	/** 線の太さ(px)。省略すると 1。 */
	thickness?: number;
	color?: string;
	/** 線の両端を空ける長さ(px)。 */
	inset?: number;
	/** 線の向き。省略すると `Row` の中では縦、ほかは横。 */
	orientation?: "horizontal" | "vertical";
};

/** 区切りの線。Row の中では縦線になる。 */
export const Divider: Component<DividerProps> = (props) => {
	const { thickness, color, inset, orientation, style, ...rest } = props;
	const names = orientation ? `ruvo-divider ruvo-divider-${orientation}` : "ruvo-divider";

	return view(names, {
		"aria-hidden": true,
		...rest,
		style: withStyle(
			{
				"--ruvo-divider-thickness": thickness === undefined ? undefined : `${thickness}px`,
				"--ruvo-divider-inset": inset === undefined ? undefined : `${inset}px`,
				"background-color": color,
			},
			style,
		),
	});
};

/** 子を同じ場所に重ねる。大きさは中身から決まらないので、CSS か親で指定する。 */
export const Stack: Component<ViewProps> = (props) => view("ruvo-stack", props);

export type GridProps = ViewProps & {
	/** 列の数か、`grid-template-columns` の値。数は同じ幅の列になる。 */
	columns?: number | string;
	/** 行の数か、`grid-template-rows` の値。数は同じ高さの行になる。 */
	rows?: number | string;
	columnGap?: number;
	rowGap?: number;
};

/** 列か行の数を、同じ大きさの並びにする。 */
function tracks(value: number | string | undefined, name: string): string | undefined {
	if (typeof value !== "number") {
		return value;
	}

	if (!(Number.isInteger(value) && value > 0)) {
		throw new Error(message("layout.tracks", name));
	}

	return `repeat(${value}, minmax(0, 1fr))`;
}

/** 子を格子に並べる。 */
export const Grid: Component<GridProps> = (props) => {
	const { columns, rows, columnGap, rowGap, style, ...rest } = props;
	const px = (value: number | undefined) => (value === undefined ? undefined : `${value}px`);

	return view("ruvo-grid", {
		...rest,
		style: withStyle(
			{
				"grid-template-columns": tracks(columns, "columns"),
				"grid-template-rows": tracks(rows, "rows"),
				"column-gap": px(columnGap),
				"row-gap": px(rowGap),
			},
			style,
		),
	});
};

/** 要素か、要素を作るコンポーネント。 */
export type ListPart = Child | Component<any>;

/** `List` と `VirtualList` に共通の属性。 */
export type ListItemsProps<T> = {
	/** 一覧の値。`data` でも指定できる。 */
	items?: readonly T[];
	/** `items` の別名。 */
	data?: readonly T[];
	/** 表示する1件分を作る。 */
	renderItem: (item: T, index: number) => Child;
	/** 行を見分ける値。省略すると位置で見分ける。 */
	keyOf?: (item: T, index: number) => Key;
	/** `keyOf` の別名。 */
	keyExtractor?: (item: T, index: number) => Key;
	/** 一覧の先頭に置く。 */
	ListHeaderComponent?: ListPart;
	/** 一覧の末尾に置く。 */
	ListFooterComponent?: ListPart;
	/** 件数が 0 のときに表示する。 */
	ListEmptyComponent?: ListPart;
	/** `ListEmptyComponent` の別名。 */
	empty?: Child;
	/** 行と行の間に置く。コンポーネントには直前の値が `leadingItem` で渡る。 */
	ItemSeparatorComponent?: ListPart;
	/** 1行に並べる件数。省略すると 1。 */
	numColumns?: number;
	/** `numColumns` が 2 以上のときの、行の指定。 */
	columnWrapperStyle?: Style;
};

export type ListProps<T> = Omit<ElementProps["view"], "children"> & ListItemsProps<T>;

/** 関数はコンポーネントとして呼び、ほかはそのまま使う。 */
export function listPart(part: ListPart, props: Record<string, unknown> = {}): Child {
	return typeof part === "function" ? jsx(part, props) : part;
}

/** 1行の中身を作る。`first` はこの行の最初の値の番号。 */
export function listRow<T>(
	props: ListItemsProps<T>,
	items: readonly T[],
	first: number,
	columns: number,
): Child {
	const { renderItem, columnWrapperStyle, ItemSeparatorComponent } = props;
	const keyOf = props.keyOf ?? props.keyExtractor;
	let content: Child;

	if (columns === 1) {
		content = renderItem(items[first] as T, first);
	} else {
		const cells: VNode[] = [];

		// 足りない分は空の枠にして、幅をそろえる。
		for (let index = first; index < first + columns; index++) {
			const shown = index < items.length;
			const key = shown && keyOf ? keyOf(items[index] as T, index) : index;

			cells.push(jsx(
				"view",
				{ class: "ruvo-list-cell", children: shown ? renderItem(items[index] as T, index) : null },
				key,
			));
		}

		content = jsx("view", { class: "ruvo-list-columns", style: columnWrapperStyle, children: cells });
	}

	const last = first + columns - 1;

	if (ItemSeparatorComponent === undefined || last >= items.length - 1) {
		return content;
	}

	return [content, listPart(ItemSeparatorComponent, { leadingItem: items[last] })];
}

/** 1行に並べる件数を確かめる。 */
export function listColumns(numColumns = 1): number {
	if (!Number.isInteger(numColumns) || numColumns < 1) {
		throw new Error(message("list.columns"));
	}

	return numColumns;
}

/** 項目を縦に並べる。すべての行を作るので、件数が多いときは `VirtualList` を使う。 */
export function List<T>(props: ListProps<T>): VNode {
	const {
		items: given,
		data,
		renderItem,
		keyOf,
		keyExtractor,
		ListHeaderComponent,
		ListFooterComponent,
		ListEmptyComponent,
		empty,
		ItemSeparatorComponent,
		numColumns,
		columnWrapperStyle,
		...rest
	} = props;
	const items = given ?? data ?? [];
	const columns = listColumns(numColumns);
	const rows: Child[] = [];

	for (let first = 0; first < items.length; first += columns) {
		const key = (keyOf ?? keyExtractor)?.(items[first] as T, first) ?? first;

		rows.push(jsx(
			"view",
			{ class: "ruvo-list-row", children: listRow(props, items, first, columns) },
			key,
		));
	}

	return view("ruvo-list", {
		...rest,
		children: [
			listPart(ListHeaderComponent),
			rows,
			items.length === 0 ? listPart(ListEmptyComponent ?? empty) : null,
			listPart(ListFooterComponent),
		],
	});
}
