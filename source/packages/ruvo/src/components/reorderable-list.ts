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
import type { ScrollRange, VirtualListProps } from "ruvo/list";
import { builtinLabel } from "ruvo/locale";
import { PanResponder } from "ruvo/pan-responder";
import type { PanResponderGestureState, PanResponderInstance } from "ruvo/pan-responder";
import { computed } from "ruvo/reactive";
import { runtime } from "ruvo/runtime";
import { publish, useContext, useEffect, useMemo, useRef, useState } from "ruvo/state";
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
	 * 省略しても、CSS の class や親で高さが決まれば同じように働く。高さが決まらなければ
	 * すべての行を作り、外側の `ScrollView` でスクロールする。
	 */
	height?: number;
};

/**
 * 動かしている行。`dy` は、指の移動とスクロールした量の和。
 * 引いている間も項目は増減するので、番号ではなく key で覚える。
 */
type Drag = { key: Key; dy: number };
type Move = { from: number; to: number };
/** つまみの押下または本文の長押し。古いホストでは長押しの通知に指の番号がない。 */
type LiftEvent = ClickEvent & { pointerId?: number };

/** 高さの指定がなくても、これより件数が多ければ仮想一覧で表示する。 */
const VIRTUAL_ROWS = 100;
/** 端の近くとみなす幅(px)。 */
const EDGE = 56;
/** 1回に進む量の最大(px)と、その間隔(ミリ秒)。 */
const SPEED = 12;
const TICK = 16;
/** 既定の .ruvo-reorder-row と同じ補間時間。 */
const DURATION = 150;

/** 上端と下端(画面の位置)。 */
type Span = { top: number; bottom: number };

/** 引いている間の、自動スクロールの状態。 */
type Auto = {
	scroller: Scroller | null;
	/** 指の番号がないときは、操作を受け持った後の解放を PanResponder から受け取る。 */
	responding: boolean;
	/** つまみに触れたとき、または本文の長押しが成立したときの指の高さ。 */
	originY: number;
	/** 行を持ち上げた指の番号。 */
	pointerId?: number;
	/** 持ち上げたときのスクロールの位置。 */
	start: number;
	/** まだ通知の届いていない scrollTo の移動元と移動先。 */
	scroll?: Move;
	/** 指の移動量と、端へ近いほど大きい速さ。 */
	dy: number;
	speed: number;
	/** 入れ物の見える範囲。高さには画面の外にある部分も含む。 */
	area: (Span & { height: number }) | null;
	/** 外の入れ物でスクロールするときの、持ち上げた時点の一覧の位置。 */
	list: Span | null;
	cancel?: () => void;
	last?: number;
	/** 端数は次の描画へ持ち越して、長く動かしても速度を保つ。 */
	carry?: number;
};

/** スクロールと行の移動を同じ描画で実行し、直前に指が離れたら両方とも取り消す。 */
function nextStep(state: Auto, tick: (scale: number) => void): void {
	if (runtime.engine?.beforeFrame) {
		state.cancel = runtime.engine.beforeFrame((time) => {
			// 高リフレッシュレートでも、1秒に進む距離は増やさない。
			const elapsed = state.last === undefined ? TICK : time - state.last;

			// 同じ時刻に入力処理などで描き直しても、スクロールは一度だけ進める。
			if (elapsed <= 0) {
				nextStep(state, tick);
				return;
			}

			state.last = time;
			tick(Math.min(1, elapsed / TICK));
		});
	} else {
		const timer = clock.setTimeout(() => tick(1), TICK);

		state.cancel = () => clock.clearTimeout(timer);
	}
}

/** 行を持ち上げた指が分かるときは、その指の位置だけを使う。 */
function travel(state: Auto, event: PointerEvent, gesture?: PanResponderGestureState): number {
	// 番号のないホストでも、最初に移動を受け持ったときにゼロに戻る分を加える。
	if (state.pointerId === undefined && gesture) {
		return gesture.dy + (gesture.y0 - state.originY);
	}

	return event.y - state.originY;
}

/** 通知が届く前でも、同じ描画で実行するスクロールを指の移動量に含める。 */
function dragged(state: Auto, dy = state.dy): number {
	const top = state.scroller?.top ?? 0;
	const at = state.scroll?.from === top ? state.scroll.to : top;

	return dy + at - state.start;
}

/** 指の高さから、1回に進む量を決める。端の外へ出ても最大の量にする。 */
export function edgeSpeed(y: number, area: Span): number {
	const edge = Math.min(EDGE, (area.bottom - area.top) / 3);
	const over = y < area.top + edge ? y - area.top - edge : y - area.bottom + edge;

	if (edge <= 0 || (y >= area.top + edge && y <= area.bottom - edge)) {
		return 0;
	}

	return Math.sign(over) * Math.ceil(Math.min(Math.abs(over) / edge, 1) * SPEED);
}

type Handlers = { row: PanResponderInstance; grip: PanResponderInstance };

/** 長押しに番号を付けないホストでは従来どおり受け付ける。 */
function owns(state: Auto | null, event: PointerEvent): boolean {
	return state?.pointerId === undefined || state.pointerId === event.pointerId;
}

type Actions = {
	disabled?: boolean;
	held: { current: Drag | null };
	auto: { current: Auto | null };
	lift(key: Key, event: PointerEvent): void;
	follow(event: PointerEvent, gesture: PanResponderGestureState): void;
	drop(event: PointerEvent, gesture?: PanResponderGestureState): void;
	show(next: Drag | null): void;
};

/** 行ごとの操作にはキーと一覧共通の参照だけを残し、行を作った時点の配列は保持しない。 */
function respond(key: Key, actions: { current: Actions }): Handlers {
	const shared = {
		onPanResponderMove: (event: PointerEvent, gesture: PanResponderGestureState) =>
			actions.current.follow(event, gesture),
		onPanResponderRelease: (event: PointerEvent, gesture: PanResponderGestureState) =>
			actions.current.drop(event, gesture),
		// 別の指の取り消しでも受け持ちが外れる。行を持った指が動けば再び受け持つ。
		onPanResponderTerminate: (event: PointerEvent) => {
			const state = actions.current.auto.current;

			if (state && (event.type !== "pointercancel" || owns(state, event))) {
				actions.current.show(null);
			}
		},
		onPanResponderTerminationRequest: () => false,
	};

	return {
		// 行は、長押しで持ち上げた後の動きだけを受け持ち、それまではスクロールに任せる。
		row: PanResponder.create({
			...shared,
			onMoveShouldSetPanResponderCapture: (event) =>
				actions.current.held.current?.key === key && owns(actions.current.auto.current, event),
		}),
		grip: PanResponder.create({
			...shared,
			onStartShouldSetPanResponder: () => !actions.current.disabled,
			onPanResponderGrant: (event) => actions.current.lift(key, event),
		}),
	};
}

/** 破棄時まで残る後片付けが、最初に描いた一覧を参照しないようにする。 */
function useStopScrolling(auto: { current: Auto | null }): () => void {
	/** 自動スクロールを止める。 */
	const stop = (): void => {
		auto.current?.cancel?.();
		auto.current = null;
	};

	useEffect(() => stop, []);

	return stop;
}

/**
 * 1 行。引いている間は一覧が何度も描き直るので、部品の props、番号、ずれが同じ行は作り直さない。
 */
type RowProps = {
	source: unknown;
	index: number;
	offset: number | undefined;
	lifted: boolean;
	connect: () => Handlers;
	build: (pan: Handlers) => VNode;
};

/** 行の操作は同じキーの行が残っている間だけ保持し、仮想一覧で画面外へ出たら手放す。 */
function renderRow(props: RowProps): VNode {
	const [pan] = useState(props.connect);

	return props.build(pan);
}

const Row: Component<RowProps> = memo(
	renderRow,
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
	return destination(heights.length, (index) => heights[index]!, from, dy);
}

/** 指が通り過ぎた行と次の1行の高さだけを読む。全行の高さの写しは作らない。 */
function destination(
	count: number, size: (index: number) => number, from: number, dy: number,
): number {
	let to = from;
	let passed = 0;
	const step = dy < 0 ? -1 : 1;

	for (let index = from + step; index >= 0 && index < count; index += step) {
		const height = size(index);

		if (Math.abs(dy) <= passed + height / 2) {
			break;
		}

		passed += height;
		to = index;
	}

	return to;
}

/** 通知した並べ替えと同じ結果か、全件の並べ替え用配列を作らずに調べる。 */
function matchesMove(before: Key[], after: Key[], { from, to }: Move): boolean {
	const first = Math.min(from, to);
	const last = Math.max(from, to);
	const step = from < to ? 1 : -1;

	return before.length === after.length && after.every((key, index) => {
		if (index === to) {
			return key === before[from];
		}

		const previous = index >= first && index <= last ? index + step : index;

		return key === before[previous];
	});
}

/** 全行を作る一覧が、CSS で決まった高さに収まらないことを調べる通知。 */
type FitEvent = { height: number; contentHeight?: number; stopPropagation(): void };

/** 行を並べ替えられる一覧。件数が多いか高さが決まっていれば、見える行だけを作る。 */
export function ReorderableList<T>(props: ReorderableListProps<T>): VNode {
	const {
		data, renderItem, keyExtractor, onMove, onDelete, itemLabel, ListEmptyComponent, disabled,
		height, class: given, className, ref, onScroll, ...rest
	} = props as ReorderableListProps<T> & { onScroll?: (event: ScrollEvent) => void };
	const [drag, setDrag] = useState<Drag | null>(null);
	const heights = useRef(new Map<Key, number>());
	// 親が新しい props を渡したら、その並びでキーを取り直す。指の移動だけなら使い回す。
	// キーの計算が state を読む場合は、その値が変わっても作り直す。
	const keys = useMemo(() => computed(() => data.map(keyExtractor)),
		[props, data, data.length, keyExtractor]).value;
	const byIndex = useMemo(() => (_: T, index: number) => keys[index]!, [keys]);
	const held = useRef<Drag | null>(null);
	const pending = useRef<(Move & { dy: number }) | null>(null);
	const [expired, expire] = useState<Move | null>(null);
	const viewport = useViewport();
	const outer = useContext(ScrollerContext);
	/** 描き直しても同じ受け持ちを使い、最新の値はここから読む。 */
	// 一度仮想一覧にしたら戻さない。件数が境目を行き来しても、行とスクロール位置を保つ。
	const [overflowed, setOverflowed] = useState(false);
	const virtual = height !== undefined || overflowed || data.length > VIRTUAL_ROWS;
	const latest = useRef({ keys, onMove, disabled, height, virtual, outer, screen: viewport.height });

	// 通知と同じ描画で反映する親も、後から反映する親もある。次に順番が変わるまでは待つ。
	const before = latest.current.keys;
	const request = pending.current;
	const changed = request && before !== keys && (before.length !== keys.length ||
		before.some((key, index) => key !== keys[index]));
	const accepted = changed && matchesMove(before, keys, request);
	// 親が次の描画で応じる場合も、先に元の位置へ戻さない。反映がなければ通常の補間で戻す。
	const waiting = !changed && !disabled && !viewport.reducedMotion && request !== expired
		? request : null;

	publish(() => {
		latest.current = { keys, onMove, disabled, height, virtual, outer, screen: viewport.height };
		pending.current = waiting;
	});

	useEffect(() => {
		if (virtual && !overflowed) {
			setOverflowed(true);
		}
	}, [virtual, overflowed]);

	useEffect(() => {
		if (!waiting) {
			return;
		}

		const timer = clock.setTimeout(() => expire(waiting), DURATION);

		return () => clock.clearTimeout(timer);
	}, [waiting]);

	// 消えた行の実測値も手放す。
	if (heights.current.size > keys.length) {
		const kept = new Set(keys);

		for (const key of heights.current.keys()) {
			if (!kept.has(key)) {
				heights.current.delete(key);
			}
		}
	}

	const own = useRef<Scroller & ScrollRange>({ element: null, top: 0 });
	const attach = useMemo(() => shareRef(own.current, ref), [ref]);
	const auto = useRef<Auto | null>(null);
	const stop = useStopScrolling(auto);

	/** 動かしている状態を変える。 */
	const show = (next: Drag | null): void => {
		held.current = next;
		setDrag(next);

		if (!next) {
			stop();
		}
	};

	/** 一覧の中でスクロールするかを返す。高さの指定がなければ、CSS で決まった高さを実測で知る。 */
	const scrollsInside = (): boolean =>
		latest.current.height !== undefined || (latest.current.virtual && own.current.grown === false);

	/** 持ち上げたときに、入れ物の見える範囲と一覧の位置を調べる。 */
	const watch = (press: LiftEvent): void => {
		const { outer: around, screen } = latest.current;
		const inside = scrollsInside();
		const scroller = inside ? own.current : around?.current ?? null;
		const state: Auto = {
			scroller, start: scroller?.top ?? 0, dy: 0, speed: 0, area: null, list: null,
			responding: press.type === "pointerdown", originY: press.y, pointerId: press.pointerId,
		};

		stop();
		auto.current = state;
		scroller?.element?.measureInWindow((_, y, __, size) => {
			state.area = { top: Math.max(y, 0), bottom: Math.min(y + size, screen), height: size };
		});

		// 外でスクロールする一覧は、入れ物の中での位置も必要。
		if (!inside) {
			own.current.element?.measureInWindow((_, y, __, size) => {
				state.list = { top: y, bottom: y + size };
			});
		}
	};

	/** 行を持ち上げる。 */
	const lift = (key: Key, press: LiftEvent): void => {
		// 引いている間は、別の指で触れた行を持ち上げない。
		if (!held.current && !latest.current.disabled && latest.current.keys.includes(key)) {
			pending.current = null;
			show({ key, dy: 0 });
			watch(press);
		}
	};

	/** 今の並びでの、動かしている行の番号と移り先。 */
	const place = ({ key, dy }: Drag, list = latest.current.keys, from = list.indexOf(key)): Move => {
		/** まだ実測していない行は仮想一覧と同じ高さとみなす。 */
		const size = (index: number) => heights.current.get(list[index]!) ?? 44;

		return { from, to: from < 0 ? -1 : destination(list.length, size, from, dy) };
	};

	/** 指を離したら、動いていれば知らせる。 */
	const drop = (event: PointerEvent, gesture?: PanResponderGestureState): void => {
		const now = held.current;
		const state = auto.current;

		if (now && owns(state, event)) {
			// 次の描画に予約しただけのスクロールを、指を離した後に進めない。
			if (!runtime.engine?.beforeFrame && state?.scroll && state.scroller?.top === state.scroll.from) {
				state.scroller.element?.scrollTo({ y: state.scroll.from });
				state.scroll = undefined;
			}

			const point = state ? { key: now.key, dy: dragged(state, travel(state, event, gesture)) } : now;
			const { from, to } = place(point);

			pending.current = from !== to ? { from, to, dy: point.dy } : null;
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

		const dy = dragged(state);

		if (dy !== now.dy) {
			show({ key: now.key, dy });
		}
	};

	/** 指が端の近くにある間、一覧の先が見えるまで入れ物を少しずつ進める。 */
	const tick = (scale: number): void => {
		const state = auto.current;

		if (!state) {
			return;
		}

		state.cancel = undefined;
		state.scroll = undefined;

		const { scroller, speed, area, list, start } = state;

		if (!scroller?.element || !area || speed === 0) {
			apply();
			return;
		}

		// ホストへ操作を返すときにスクロール位置が丸められ、行が一度だけずれるのを防ぐ。
		const distance = speed * scale + (state.carry ?? 0);
		const pixels = Math.round(distance);

		state.carry = distance - pixels;

		if (pixels === 0) {
			nextStep(state, tick);
			apply();
			return;
		}

		const moved = scroller.top - start;
		let delta = Math.max(-scroller.top, pixels);

		if (list) {
			delta = speed < 0
				? Math.min(0, Math.max(delta, list.top - moved - area.top))
				: Math.max(0, Math.min(delta, list.bottom - moved - area.bottom));
		} else if (speed > 0 && scroller === own.current && own.current.total !== undefined) {
			// 指の判定には画面内の範囲、末尾の判定には一覧自体の内側の高さを使う。
			const extent = own.current.extent ?? area.height;
			const left = own.current.total - extent - scroller.top;

			delta = Math.max(0, Math.min(delta, left));
		}

		if (delta !== 0) {
			const to = scroller.top + delta;

			state.scroll = { from: scroller.top, to };
			scroller.element.scrollTo({ y: to });
			nextStep(state, tick);
		}

		apply();
	};

	/** 持ち上げた行を指に合わせて動かす。端までの距離は画面上の指の位置から求める。 */
	const follow = (event: PointerEvent, gesture: PanResponderGestureState): void => {
		const state = auto.current;

		if (!held.current || !state || !owns(state, event)) {
			return;
		}

		const y = state.pointerId === undefined ? gesture.moveY : event.y;

		state.responding = true;
		state.dy = travel(state, event, gesture);
		state.speed = state.area ? edgeSpeed(y, state.area) : 0;
		apply();

		if (state.speed !== 0 && !state.cancel) {
			state.last = undefined;
			state.carry = 0;
			nextStep(state, tick);
		}
	};

	const handlers = { held, auto, disabled, lift, follow, drop, show };
	const actions = useRef(handlers);

	publish(() => {
		actions.current = handlers;
	});

	// 引いている行が消えるか、無効になったら、動かさずに終える。
	const from = useMemo(() => drag ? keys.indexOf(drag.key) : -1, [keys, drag?.key]);
	const lost = drag !== null && (disabled === true || from < 0);

	useEffect(() => {
		if (lost) {
			show(null);
		}
	}, [lost]);

	const moving = drag && !lost ? { ...place(drag, keys, from), dy: drag.dy } : null;
	const target = moving ?? waiting;

	/** 動かしている間の、行のずらし方。 */
	const shift = (index: number): number => {
		if (!target) {
			return 0;
		}

		const { from, to, dy } = target;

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
		if (!scrollsInside()) {
			return;
		}

		const size = heights.current.get(keys[from]!) ?? 44;
		let top = 0;

		for (let index = 0; index < to; index++) {
			const old = index < from ? index : index + 1;

			top += heights.current.get(keys[old]!) ?? 44;
		}

		const { element, top: at, extent = height ?? 0 } = own.current;

		if (top < at) {
			element?.scrollTo({ y: top });
		} else if (top + size > at + extent) {
			element?.scrollTo({ y: top + size - extent });
		}
	};

	/** 上下へ 1 つ動かす。 */
	const step = (index: number, by: -1 | 1): void => {
		const to = index + by;

		if (!disabled && to >= 0 && to < data.length) {
			pending.current = null;
			onMove(index, to);
			reveal(index, to);
		}
	};

	/** 1 行の中身を作る。 */
	const build = (item: T, index: number, pan: Handlers): VNode => {
		const key = keys[index]!;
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
			ruvoReorder: accepted && before[index] !== key ? true : undefined,
			class: moving?.from === index ? "ruvo-reorder-row ruvo-reorder-lifted" : "ruvo-reorder-row",
			style: target ? { transform: `translateY(${shift(index)}px)` } : undefined,
			onLayout: (event: LayoutEvent) => heights.current.set(key, event.height),
			onLongPress: (event: LiftEvent) => {
				event.preventDefault();
				lift(key, event);
			},
			// 移動の通知がなかったときも、ほかの指がまだ残っているときも、行を持った指で確定する。
			onPointerUp: (event: PointerEvent) => {
				const state = auto.current;

				if (held.current?.key === key && state && (!state.responding || state.pointerId !== undefined)) {
					drop(event);
				}
			},
			onPointerCancel: (event: PointerEvent) => {
				if (held.current?.key === key && owns(auto.current, event)) {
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
		offset: target ? shift(index) : undefined,
		lifted: moving?.from === index,
		connect: () => respond(keys[index]!, actions),
		build: (pan: Handlers) => build(item, index, pan),
	}, keys[index]!);

	const list = {
		role: "list" as const,
		...rest,
		disabled,
		// つまみと長押しのどちらでも、指を動かす前に縦のドラッグを受け取れるようにする。
		ruvoVerticalDrag: !disabled && data.length > 0 ? true : undefined,
		class: ["ruvo-reorder", className ?? given].filter(Boolean).join(" "),
	};

	if (virtual) {
		return jsx(VirtualList<T>, {
			...list,
			ref: attach,
			height,
			data,
			keyExtractor: byIndex,
			renderItem: row,
			ListEmptyComponent,
			ruvoKeep: target?.from,
			ruvoReordered: !!accepted,
			ruvoScrollRange: own.current,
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
		// CSS の class や親で高さが決まり、行が収まらないときは、仮想一覧に替える。
		"data-ruvo-measure": "content",
		onMeasure: (event: FitEvent) => {
			event.stopPropagation();

			if (event.contentHeight !== undefined && event.contentHeight > event.height + 0.5) {
				setOverflowed(true);
			}
		},
		children: data.length === 0 ? ListEmptyComponent : data.map(row),
	});
}

withParts(ReorderableList, {
	row: "ruvo-reorder-row",
	content: "ruvo-reorder-content",
	grip: "ruvo-reorder-grip",
	line: "ruvo-reorder-line",
});
