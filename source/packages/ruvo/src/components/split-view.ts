// 一覧、内容、詳細、調査の欄を並べる画面(NavigationSplitView)。広い画面では並べて境目を引き、
// 狭い画面では 1 つだけを出して前の欄へ戻れる。どの OS でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { useViewport } from "ruvo/app";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, Component, ElementProps, KeyEvent, LayoutEvent, VNode,
} from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { PanResponder } from "ruvo/pan-responder";
import { useRef, useState } from "ruvo/state";

export type SplitColumn = "sidebar" | "content" | "detail" | "inspector";

/** 幅を指定できる欄。残りの欄が、残った幅を使う。 */
export type SplitWidths = { sidebar: number; content: number; inspector: number };

export type SplitViewProps = ElementProps["view"] & {
	sidebar: Child;
	content: Child;
	detail?: Child;
	inspector?: Child;
	/** 広い画面で調査の欄を出すか。省略すると `true`。 */
	inspectorVisible?: boolean;
	/** 狭い画面で出す欄。 */
	column: SplitColumn;
	/** 戻る操作で呼ぶ。 */
	onColumnChange: (column: SplitColumn) => void;
	/** この幅(px)より狭いときは 1 つずつ出す。省略すると 700。 */
	breakpoint?: number;
	/** 境目を引くか、矢印キーで幅を変えられるようにする。 */
	resizable?: boolean;
	/** 欄の幅(px)。指定しない欄の幅は部品が持つ。 */
	widths?: Partial<SplitWidths>;
	onWidthsChange?: (widths: SplitWidths) => void;
} & Parts<"pane" | "handle" | "line" | "bar" | "back">;

const DEFAULTS: SplitWidths = { sidebar: 240, content: 300, inspector: 260 };
/** 欄の幅の下限と上限。 */
const NARROWEST = 160;
const WIDEST = 480;
/** 矢印キー 1 回で動かす幅。 */
const STEP = 16;
/** 幅を指定しない欄に残す幅。 */
const MAIN = 240;

/**
 * 指定した幅の欄の合計が大きすぎるときは、残りの欄の幅を残して同じ割合で縮める。
 * 下限まで縮めても収まらなければ `null`。
 */
export function fitWidths(
	widths: SplitWidths, keys: readonly (keyof SplitWidths)[], total: number,
): SplitWidths | null {
	const room = total - MAIN;
	const sum = keys.reduce((value, key) => value + widths[key], 0);

	if (sum <= room) {
		return widths;
	}

	if (keys.length * NARROWEST > room) {
		return null;
	}

	// 下限より上の分だけを、同じ割合で減らす。
	const rate = (room - keys.length * NARROWEST) / (sum - keys.length * NARROWEST);
	const next = { ...widths };

	for (const key of keys) {
		next[key] = Math.floor(NARROWEST + (widths[key] - NARROWEST) * rate);
	}

	return next;
}

/** 幅を範囲に収める。 */
export function clampWidth(width: number, room: number): number {
	return Math.round(Math.max(NARROWEST, Math.min(width, WIDEST, room)));
}

/** 境目。引くか左右の矢印キーで、隣の欄の幅を変える。 */
const Handle: Component<{
	width: number;
	/** 右へ引くと狭くなる側(調査の欄)は -1。 */
	sign: 1 | -1;
	resize: (width: number) => void;
}> = (props) => {
	const start = useRef(0);
	const latest = useRef(props);

	latest.current = props;

	const pan = useRef(PanResponder.create({
		onStartShouldSetPanResponder: () => true,
		onPanResponderGrant: () => {
			start.current = latest.current.width;
		},
		onPanResponderMove: (_, { dx }) => {
			latest.current.resize(start.current + dx * latest.current.sign);
		},
		onPanResponderTerminationRequest: () => false,
	})).current;

	return jsx("view", {
		...pan.panHandlers,
		class: "ruvo-split-handle",
		role: "slider",
		"aria-label": builtinLabel("resize"),
		"aria-valuemin": NARROWEST,
		"aria-valuemax": WIDEST,
		"aria-valuenow": props.width,
		focusable: true,
		onKeyDown: (event: KeyEvent) => {
			// 上下は支援技術の増減の操作。左右は見た目の向きに合わせる。
			const steps: Record<string, number> = {
				ArrowUp: STEP, ArrowDown: -STEP,
				ArrowRight: STEP * props.sign, ArrowLeft: -STEP * props.sign,
			};

			if (event.key in steps) {
				event.preventDefault();
				event.stopPropagation();
				props.resize(props.width + steps[event.key]!);
			}
		},
		children: jsx("view", { class: "ruvo-split-line" }),
	});
};

/** 欄を並べるか、1 つだけを出す。 */
export const SplitView: Component<SplitViewProps> = (props) => {
	const {
		sidebar, content, detail, inspector, inspectorVisible = true, column, onColumnChange,
		breakpoint = 700, resizable, widths: given, onWidthsChange, onLayout, class: name, className,
		...rest
	} = props;
	const viewport = useViewport();
	const [measured, setMeasured] = useState(0);
	const [own, setOwn] = useState<SplitWidths>(DEFAULTS);
	const widths = { ...own, ...given };
	const total = measured || viewport.width;
	const narrow = total < breakpoint;
	const has = (value: Child): boolean => value !== undefined && value !== null && value !== false;
	const order: SplitColumn[] = ["sidebar", "content"];

	if (has(detail)) {
		order.push("detail");
	}

	if (has(inspector)) {
		order.push("inspector");
	}

	const panes: Record<SplitColumn, Child> = { sidebar, content, detail, inspector };
	const shown = order.includes(column) ? column : "sidebar";
	const before = order[order.indexOf(shown) - 1];

	// 幅を指定する欄のうち、今の画面に出しているものと、その幅。
	const fixed: (keyof SplitWidths)[] = has(detail) ? ["sidebar", "content"] : ["sidebar"];
	// 調査の欄は、下限まで縮めても入らない幅では出さない。
	const all = has(inspector) && inspectorVisible
		? fitWidths(widths, [...fixed, "inspector"], total)
		: null;
	const fitted = all ?? fitWidths(widths, fixed, total) ?? widths;

	/** 欄の幅を変える。残りの欄が潰れない幅までにする。 */
	const resize = (key: keyof SplitWidths) => (width: number): void => {
		const shownKeys: (keyof SplitWidths)[] = all ? [...fixed, "inspector"] : fixed;
		// 出していない欄は数えない。ほかの欄は、縮めて並べている今の幅のままにする。
		const others = shownKeys
			.filter((item) => item !== key)
			.reduce((sum, item) => sum + fitted[item], 0);
		const next = { ...widths };

		for (const item of shownKeys) {
			next[item] = fitted[item];
		}

		next[key] = clampWidth(width, total - others - MAIN);

		if (next[key] !== fitted[key]) {
			setOwn(next);
			onWidthsChange?.(next);
		}
	};

	/** 欄を 1 つ作る。`width` がなければ残りの幅を使う。 */
	const pane = (key: SplitColumn, width?: number): VNode =>
		jsx("view", {
			class: `ruvo-split-pane ruvo-split-${key}`,
			style: width === undefined ? { flex: "1 1 0" } : { flex: `0 0 ${width}px` },
			children: panes[key],
		}, key);

	/** 欄の境目。引けないときは線だけ。 */
	const edge = (key: keyof SplitWidths, width: number, sign: 1 | -1): VNode =>
		resizable
			? jsx(Handle, { width, sign, resize: resize(key) }, `edge-${key}`)
			: jsx("view", { class: "ruvo-split-line" }, `edge-${key}`);

	let children: Child;

	if (narrow) {
		const back = before && jsx("view", {
			class: "ruvo-split-bar",
			children: jsx("button", {
				class: "ruvo-split-back",
				onPress: (event: ClickEvent) => {
					event.stopPropagation();
					onColumnChange(before);
				},
				children: `‹ ${builtinLabel("back")}`,
			}),
		}, "bar");

		children = [back || null, pane(shown)];
	} else {
		children = [
			pane("sidebar", fitted.sidebar),
			edge("sidebar", fitted.sidebar, 1),
			pane("content", has(detail) ? fitted.content : undefined),
			has(detail) ? [edge("content", fitted.content, 1), pane("detail")] : null,
			all ? [edge("inspector", fitted.inspector, -1), pane("inspector", fitted.inspector)] : null,
		];
	}

	const goBack = narrow && before !== undefined;

	return jsx("view", {
		...rest,
		class: [
			narrow ? "ruvo-split ruvo-split-narrow" : "ruvo-split", className ?? name,
		].filter(Boolean).join(" "),
		// 戻る操作と Escape で、前の欄へ戻る。
		ruvoBack: goBack,
		onKeyDown: (event: KeyEvent) => {
			props.onKeyDown?.(event);

			if (goBack && (event.key === "GoBack" || event.key === "Escape")) {
				event.preventDefault();
				event.stopPropagation();
				onColumnChange(before);
			}
		},
		onLayout: (event: LayoutEvent) => {
			setMeasured(event.width);
			onLayout?.(event);
		},
		children,
	});
};

withParts(SplitView, {
	pane: "ruvo-split-pane",
	handle: "ruvo-split-handle",
	line: "ruvo-split-line",
	bar: "ruvo-split-bar",
	back: "ruvo-split-back",
});
