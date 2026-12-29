// 並べ替えと削除のできる一覧。つまみを引くか、行を長押しして動かす。キーボードと支援技術でも
// 同じ操作ができる。並びはアプリが持ち、部品は通知だけする。どの OS でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx, memo } from "ruvo/jsx-runtime";
import type {
	AccessibilityActionEvent, Child, ClickEvent, Component, ElementProps, Key, KeyEvent, LayoutEvent,
	PointerEvent, ScrollEvent, VNode,
} from "ruvo/jsx-runtime";
import { ScrollerContext, shareRef } from "ruvo/layout";
import type { Scroller } from "ruvo/layout";
import { VirtualList } from "ruvo/list";
import type { VirtualListProps } from "ruvo/list";
import { builtinLabel } from "ruvo/locale";
import { PanResponder } from "ruvo/pan-responder";
import type { PanResponderInstance } from "ruvo/pan-responder";
import { useContext, useEffect, useMemo, useRef, useState } from "ruvo/state";
import { SwipeActions } from "ruvo/swipe-actions";
import { clock } from "ruvo/timer";

export type ReorderableListProps<T = any> = Omit<ElementProps["view"], "children"> & {
	data: readonly T[] & Parts<"row" | "content" | "grip" | "line">;
	renderItem: (item: T, index: number) => Child;
	keyExtractor: (item: T, index: number) => Key;
	/** 行を動かしたら呼ぶ。`to` は動かした後の番号。 */
	onMove: (from: number, to: number) => void;
	/** 指定すると、横へ引くか Delete キーで削除できる。 */
	onDelete?: (index: number) => void;
	/** 行の名前。つまみの読み上げに使う。 */
	itemLabel?: (item: T, index: number) => string;
	ListEmptyComponent?: Child;
	/**
	 * 一覧の高さ(px)。指定すると一覧の中でスクロールし、見えている行だけを作る。
	 * 省略するとすべての行を作り、外側の `ScrollView` でスクロールする。
	 */
	height?: number;
};

/**
 * 動かしている行。`dy` は、指の移動とスクロールした量の和。
 * 引いている間も項目は増減するので、番号ではなく key で覚える。
 */
type Drag = { key: Key; dy: number };

/** 端の近くとみなす幅(px)。 */
const EDGE = 56;
/** 1回に進む量の最大(px)と、その間隔(ミリ秒)。 */
const SPEED = 12;
const TICK = 16;

/** 上端と下端(画面の位置)。 */
type Span = { top: number; bottom: number };

/** 引いている間の、自動スクロールの状態。 */
type Auto = {
	scroller: Scroller | null;
	/** 持ち上げたときのスクロールの位置。 */
	start: number;
	/** 指の移動量と、端へ近いほど大きい速さ。 */
	dy: number;
	speed: number;
	/** 入れ物の見える範囲と、持ち上げたときの一覧の位置。 */
	area: Span | null;
	list: Span | null;
	timer: number | undefined;
};

/** 指の高さから、1回に進む量を決める。端の外へ出ても最大の量にする。 */
export function edgeSpeed(y: number, area: Span): number {
	const edge = Math.min(EDGE, (area.bottom - area.top) / 3);
	const over = y < area.top + edge ? y - area.top - edge : y - area.bottom + edge;

	if (edge <= 0 || (y >= area.top + edge && y <= area.bottom - edge)) {
		return 0;
	}

	return Math.sign(over) * Math.ceil(Math.min(Math.abs(over) / edge, 1) * SPEED);
}

/**
 * 1 行。引いている間は一覧が何度も描き直るので、部品の props、番号、ずれが同じ行は作り直さない。
 */
type RowProps = {
	source: unknown;
	index: number;
	offset: number | undefined;
	lifted: boolean;
	build: () => VNode;
};

const Row: Component<RowProps> = memo(
	(props: RowProps) => props.build(),
	(before: RowProps, after: RowProps) => before.source === after.source
		&& before.index === after.index && before.offset === after.offset
		&& before.lifted === after.lifted,
);

/** `from` の行を `to` へ動かした写しを返す。`onMove` で配列を作り直すときに使える。 */
export function moveItem<T>(data: readonly T[], from: number, to: number): T[] {
	const next = [...data];
	const [item] = next.splice(from, 1);

	next.splice(to, 0, item as T);

	return next;
}

/** 引いた量と各行の高さから、移り先の番号を返す。隣の行の半分を越えたら入れ替わる。 */
export function dropIndex(heights: readonly number[], from: number, dy: number): number {
	let to = from;
	let passed = 0;
	const step = dy < 0 ? -1 : 1;

	for (let index = from + step; index >= 0 && index < heights.length; index += step) {
		if (Math.abs(dy) <= passed + heights[index]! / 2) {
			break;
		}

		passed += heights[index]!;
		to = index;
	}

	return to;
}

/** 行を並べ替えられる一覧。件数が多いときは `height` を指定して、見える行だけを作る。 */
export function ReorderableList<T>(props: ReorderableListProps<T>): VNode {
	const {
		data, renderItem, keyExtractor, onMove, onDelete, itemLabel, ListEmptyComponent, disabled,
		height, class: given, className, ref, onScroll, ...rest
	} = props as ReorderableListProps<T> & { onScroll?: (event: ScrollEvent) => void };
	const [drag, setDrag] = useState<Drag | null>(null);
	const heights = useRef(new Map<Key, number>());
	const keys = data.map(keyExtractor);
	const held = useRef<Drag | null>(null);
	const viewport = useViewport();
	const outer = useContext(ScrollerContext);
	/** 描き直しても同じ受け持ちを使い、最新の値はここから読む。 */
	const latest = useRef({ keys, onMove, disabled, height, outer, screen: viewport.height });
	const responders = useRef(new Map<Key, { row: PanResponderInstance; grip: PanResponderInstance }>());

	latest.current = { keys, onMove, disabled, height, outer, screen: viewport.height };

	// 消えた行の指の受け持ちと高さを手放す。
	if (responders.current.size > keys.length || heights.current.size > keys.length) {
		const kept = new Set(keys);

		for (const map of [responders.current, heights.current]) {
			for (const key of map.keys()) {
				if (!kept.has(key)) {
					map.delete(key);
				}
			}
		}
	}

	const own = useRef<Scroller>({ element: null, top: 0 });
	const attach = useMemo(() => shareRef(own.current, ref), [ref]);
	const auto = useRef<Auto | null>(null);

	/** 自動スクロールを止める。 */
	const stop = (): void => {
		if (auto.current?.timer !== undefined) {
			clock.clearTimeout(auto.current.timer);
		}

		auto.current = null;
	};

	useEffect(() => stop, []);

	/** 動かしている状態を変える。 */
	const show = (next: Drag | null): void => {
		held.current = next;
		setDrag(next);

		if (!next) {
			stop();
		}
	};

	/** 持ち上げたときに、入れ物の見える範囲と一覧の位置を調べる。 */
	const watch = (): void => {
		const { height: ownHeight, outer: around, screen } = latest.current;
		const scroller = ownHeight === undefined ? around?.current ?? null : own.current;
		const state: Auto = {
			scroller, start: scroller?.top ?? 0, dy: 0, speed: 0, area: null, list: null,
			timer: undefined,
		};

		stop();
		auto.current = state;
		scroller?.element?.measureInWindow((_, y, __, size) => {
			state.area = { top: Math.max(y, 0), bottom: Math.min(y + size, screen) };
		});

		// 中でスクロールする一覧は、Engine が端で止める。
		if (ownHeight === undefined) {
			own.current.element?.measureInWindow((_, y, __, size) => {
				state.list = { top: y, bottom: y + size };
			});
		}
	};

	/** 行を持ち上げる。 */
	const lift = (key: Key): void => {
		// 引いている間は、別の指で触れた行を持ち上げない。
		if (!held.current && !latest.current.disabled && latest.current.keys.includes(key)) {
			show({ key, dy: 0 });
			watch();
		}
	};

	/** 今の並びでの、動かしている行の番号と移り先。 */
	const place = ({ key, dy }: Drag): { from: number; to: number } => {
		const list = latest.current.keys;
		const from = list.indexOf(key);
		const sizes = list.map((item) => heights.current.get(item) ?? 44);

		return { from, to: from < 0 ? -1 : dropIndex(sizes, from, dy) };
	};

	/** 指を離したら、動いていれば知らせる。 */
	const drop = (): void => {
		const now = held.current;

		if (now) {
			const { from, to } = place(now);

			show(null);

			if (from !== to) {
				latest.current.onMove(from, to);
			}
		}
	};

	/** 指の移動とスクロールした量から、持ち上げた行の位置と移り先を決める。 */
	const apply = (): void => {
		const now = held.current;
		const state = auto.current;

		if (!now || !state) {
			return;
		}

		const dy = state.dy + (state.scroller?.top ?? 0) - state.start;

		if (dy !== now.dy) {
			show({ key: now.key, dy });
		}
	};

	/** 指が端の近くにある間、一覧の先が見えるまで入れ物を少しずつ進める。 */
	const tick = (): void => {
		const state = auto.current;

		if (!state) {
			return;
		}

		state.timer = undefined;
		apply();

		const { scroller, speed, area, list, start } = state;

		if (!scroller?.element || !area || speed === 0) {
			return;
		}

		const moved = scroller.top - start;
		const reached = speed < 0
			? scroller.top <= 0 || (list !== null && list.top - moved >= area.top)
			: list !== null && list.bottom - moved <= area.bottom;

		if (!reached) {
			scroller.element.scrollTo({ y: Math.max(scroller.top + speed, 0) });
			state.timer = clock.setTimeout(tick, TICK);
		}
	};

	/** 持ち上げた行を指に合わせて動かす。`y` は指の画面上の高さ。 */
	const follow = (dy: number, y: number): void => {
		const state = auto.current;

		if (!held.current || !state) {
			return;
		}

		state.dy = dy;
		state.speed = state.area ? edgeSpeed(y, state.area) : 0;
		apply();

		if (state.speed !== 0 && state.timer === undefined) {
			state.timer = clock.setTimeout(tick, TICK);
		}
	};

	/** 行と、そのつまみの指の操作。 */
	const respond = (key: Key) => {
		let found = responders.current.get(key);

		if (!found) {
			const shared = {
				onPanResponderMove: (_: unknown, { dy, moveY }: { dy: number; moveY: number }) =>
					follow(dy, moveY),
				onPanResponderRelease: drop,
				onPanResponderTerminate: () => show(null),
				onPanResponderTerminationRequest: () => false,
			};

			found = {
				// 行は、長押しで持ち上げた後の動きだけを受け持ち、それまではスクロールに任せる。
				row: PanResponder.create({
					...shared,
					onMoveShouldSetPanResponderCapture: () => held.current !== null,
				}),
				grip: PanResponder.create({
					...shared,
					onStartShouldSetPanResponder: () => !latest.current.disabled,
					onPanResponderGrant: () => lift(key),
				}),
			};
			responders.current.set(key, found);
		}

		return found;
	};

	// 引いている行が消えるか、無効になったら、動かさずに終える。
	const lost = drag !== null && (disabled === true || !keys.includes(drag.key));

	useEffect(() => {
		if (lost) {
			show(null);
		}
	}, [lost]);

	const moving = drag && !lost ? { ...place(drag), dy: drag.dy } : null;

	/** 動かしている間の、行のずらし方。 */
	const shift = (index: number): number => {
		if (!moving) {
			return 0;
		}

		const { from, to, dy } = moving;

		if (index === from) {
			return dy;
		}

		const height = heights.current.get(keys[from]!) ?? 44;

		if (index > from && index <= to) {
			return -height;
		}

		return index < from && index >= to ? height : 0;
	};

	/** 一覧の中でスクロールするときに、移り先の行が見えるようにする。 */
	const reveal = (from: number, to: number): void => {
		if (height === undefined) {
			return;
		}

		const sizes = keys.map((key) => heights.current.get(key) ?? 44);
		const size = sizes[from]!;
		const [moved] = sizes.splice(from, 1);

		sizes.splice(to, 0, moved!);

		const top = sizes.slice(0, to).reduce((sum, value) => sum + value, 0);
		const { element, top: at } = own.current;

		if (top < at) {
			element?.scrollTo({ y: top });
		} else if (top + size > at + height) {
			element?.scrollTo({ y: top + size - height });
		}
	};

	/** 上下へ 1 つ動かす。 */
	const step = (index: number, by: -1 | 1): void => {
		const to = index + by;

		if (!disabled && to >= 0 && to < data.length) {
			onMove(index, to);
			reveal(index, to);
		}
	};

	/** 1 行の中身を作る。 */
	const build = (item: T, index: number): VNode => {
		const key = keys[index]!;
		const pan = respond(key);
		const name = itemLabel?.(item, index);
		const actions = [
			{ name: "ruvo-up", label: builtinLabel("moveUp") },
			{ name: "ruvo-down", label: builtinLabel("moveDown") },
			...(onDelete ? [{ name: "ruvo-delete", label: builtinLabel("delete") }] : []),
		];
		const body = jsx("view", {
			class: "ruvo-reorder-body",
			children: [
				jsx("view", { class: "ruvo-reorder-content", children: renderItem(item, index) }),
				jsx("view", {
					...pan.grip.panHandlers,
					class: "ruvo-reorder-grip",
					role: "button",
					"aria-label": name ? `${builtinLabel("reorder")}: ${name}` : builtinLabel("reorder"),
					disabled,
					accessibilityActions: actions,
					onAccessibilityAction: (event: AccessibilityActionEvent) => {
						const action = event.nativeEvent.actionName;

						if (action === "ruvo-delete") {
							onDelete?.(index);
						} else {
							step(index, action === "ruvo-up" ? -1 : 1);
						}
					},
					onKeyDown: (event: KeyEvent) => {
						if (event.key === "ArrowUp" || event.key === "ArrowDown") {
							event.preventDefault();
							event.stopPropagation();
							step(index, event.key === "ArrowUp" ? -1 : 1);
						} else if (onDelete && (event.key === "Delete" || event.key === "Backspace")) {
							event.preventDefault();
							event.stopPropagation();
							onDelete(index);
						}
					},
					children: [0, 1, 2].map((line) => jsx("view", { class: "ruvo-reorder-line" }, line)),
				}),
			],
		});

		return jsx("view", {
			...pan.row.panHandlers,
			class: moving?.from === index ? "ruvo-reorder-row ruvo-reorder-lifted" : "ruvo-reorder-row",
			style: moving ? { transform: `translateY(${shift(index)}px)` } : undefined,
			onLayout: (event: LayoutEvent) => heights.current.set(key, event.height),
			onLongPress: (event: ClickEvent) => {
				event.preventDefault();
				lift(key);
			},
			// 長押しの後、動かさずに離したとき。別の指で触れたほかの行は数えない。
			onPointerUp: (_: PointerEvent) => {
				if (held.current?.key === key) {
					drop();
				}
			},
			onPointerCancel: (_: PointerEvent) => {
				if (held.current?.key === key) {
					show(null);
				}
			},
			children: onDelete
				? jsx(SwipeActions, {
					disabled,
					trailing: [{
						label: builtinLabel("delete"), destructive: true, onPress: () => onDelete(index),
					}],
					children: body,
				})
				: body,
		});
	};

	/** 1 行。引いている間は、動く行だけを作り直す。 */
	const row = (item: T, index: number): VNode => jsx(Row, {
		source: props,
		index,
		offset: moving ? shift(index) : undefined,
		lifted: moving?.from === index,
		build: () => build(item, index),
	}, keys[index]!);

	const list = {
		role: "list" as const,
		...rest,
		disabled,
		class: ["ruvo-reorder", className ?? given].filter(Boolean).join(" "),
	};

	if (height !== undefined) {
		return jsx(VirtualList<T>, {
			...list,
			ref: attach,
			height,
			data,
			keyExtractor,
			renderItem: row,
			ListEmptyComponent,
			ruvoKeep: moving?.from,
			onScroll: (event: ScrollEvent) => {
				// 行の通知は `VirtualList` が止めるので、届くのはこの一覧の位置だけ。
				own.current.top = event.top;
				onScroll?.(event);
			},
		} as VirtualListProps<T>);
	}

	return jsx("view", {
		...list,
		onScroll,
		ref: attach,
		children: data.length === 0 ? ListEmptyComponent : data.map(row),
	});
}

withParts(ReorderableList, {
	row: "ruvo-reorder-row",
	content: "ruvo-reorder-content",
	grip: "ruvo-reorder-grip",
	line: "ruvo-reorder-line",
});
