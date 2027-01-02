// 階層を開閉して選ぶ一覧。どの OS でも Ruvo が描く。件数が多いときは VirtualList で表示する。
import { useViewport } from "ruvo/app";
import { jsx, withParts } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, Component, ElementHandle, ElementProps, KeyEvent, MotionEndEvent, Parts, VNode,
} from "ruvo/jsx-runtime";
import { VirtualList } from "ruvo/list";
import type { ListRows, VirtualListHandle } from "ruvo/list";
import { host } from "ruvo/operation";
import { useRef, useState } from "ruvo/state";
import { useMotionEnd } from "ruvo/timer";

export type TreeNode = {
	/** 木の中で重ならない名前。 */
	id: string;
	label: string;
	icon?: Child;
	/** 指定すると開閉できる。空の配列は、中身のない開閉できる項目になる。 */
	children?: readonly TreeNode[];
};

export type TreeViewProps = ElementProps["view"] & {
	data: readonly TreeNode[];
	/** 開いている項目の `id`。省略すると部品が持つ。 */
	expanded?: readonly string[];
	/** 部品が開閉を持つときの、最初に開く項目。 */
	defaultExpanded?: readonly string[];
	onExpandedChange?: (expanded: string[]) => void;
	/** 選んでいる項目の `id`。 */
	selected?: string;
	/** 項目を押すと呼ぶ。省略すると、押すと開閉する。 */
	onSelect?: (id: string, node: TreeNode) => void;
	/** 一覧の高さ(px)。件数が多いときに使う。省略すると 400。 */
	height?: number;
} & Parts<"row" | "toggle" | "mark" | "icon" | "label">;

/** 画面に出る 1 行。 */
export type TreeRow = {
	node: TreeNode;
	depth: number;
	parent: string | null;
	open: boolean;
};

/** 表示用の行だけに、画面外の親への参照と余白の情報を持たせる。 */
type Row = TreeRow & {
	up?: Row;
	/** 残す行の前を空ける行の高さ(px)。項目の行にはない。 */
	gap?: number;
};

/** 表示している行の操作と、その行の内容、一覧の中の番号。 */
type Mounted = { element: ElementHandle; row: Row; index: number };

/** この行数を超えたら、見えている行だけを作る。 */
export const VIRTUAL_ROWS = 100;

/** 開いている項目だけをたどって、出す順に並べる。 */
export function visibleRows(data: readonly TreeNode[], expanded: ReadonlySet<string>): TreeRow[] {
	return collectRows(data, expanded, false);
}

/** 退場を使う場合だけ、親が表示範囲の外にいても閉じた枝をたどれるようにする。 */
function collectRows(data: readonly TreeNode[], expanded: ReadonlySet<string>, link: boolean): Row[] {
	const rows: Row[] = [];
	/** 開いた枝にある行を順番に加える。 */
	const walk = (nodes: readonly TreeNode[], depth: number, up?: Row): void => {
		for (const node of nodes) {
			const open = node.children !== undefined && expanded.has(node.id);
			const row: Row = { node, depth, parent: up?.node.id ?? null, open };

			if (link && up) {
				row.up = up;
			}

			rows.push(row);

			if (open) {
				walk(node.children!, depth + 1, row);
			}
		}
	};

	walk(data, 0);

	return rows;
}

/** 前に開いていた枝が閉じたかを、開いている項目の配列を複製せずに調べる。 */
function closedBranch(previous: ReadonlySet<string>, expanded: ReadonlySet<string>): boolean {
	for (const id of previous) {
		if (!expanded.has(id)) {
			return true;
		}
	}

	return false;
}

/** 閉じた枝の中にあった行を、閉じた項目の直後に残して並べる。データから消えただけの行は残さない。 */
function withLeaving(
	rows: readonly Row[], before: readonly Mounted[], offsetOf?: (index: number) => number,
): { display: readonly Row[]; leaving: Set<Row>; gap?: ListRows["gap"] } {
	const leaving = new Set<Row>();

	if (before.length === 0) {
		return { display: rows, leaving };
	}

	// 一覧全体の対応表を作らず、直前に表示した行とその祖先だけを照合する。
	const visible = new Map<string, Row | undefined>();

	for (const { row } of before) {
		let up: Row | undefined = row;

		while (up && !visible.has(up.node.id)) {
			visible.set(up.node.id, undefined);
			up = up.up;
		}
	}

	for (const row of rows) {
		if (visible.has(row.node.id)) {
			visible.set(row.node.id, row);
		}
	}

	/** 閉じた項目の `id` ごとの、残す行。 */
	const closed = new Map<string, Row[]>();

	for (const { row } of before) {
		if (visible.get(row.node.id)) {
			continue;
		}

		let above = row.up;

		while (above && !visible.get(above.node.id)) {
			above = above.up;
		}

		const branch = above && visible.get(above.node.id);

		if (branch && !branch.open && branch.node.children !== undefined) {
			const kept = closed.get(branch.node.id) ?? [];

			kept.push(row);
			closed.set(branch.node.id, kept);
			leaving.add(row);
		}
	}

	if (!leaving.size) {
		return { display: rows, leaving };
	}

	const display: Row[] = [];
	const first = before[0]!;
	let gap: ListRows["gap"];

	for (const row of rows) {
		display.push(row);
		const kept = closed.get(row.node.id);

		if (!kept) {
			continue;
		}

		// 表示範囲が枝の途中から始まるときだけ、それより前の行をひとつの余白にまとめる。
		// 複数の枝を同時に閉じても、同じ余白を後の枝に足さない。
		if (offsetOf && kept[0] === first.row && first.index > display.length) {
			const height = offsetOf(first.index) - offsetOf(display.length);

			if (height > 0) {
				gap = { index: display.length, height };
				display.push({ ...row, gap: height });
			}
		}

		display.push(...kept);
	}

	return { display, leaving, gap };
}

/** 階層のある一覧。上下の矢印で移り、右で開く、左で閉じるか親へ移る。 */
export const TreeView: Component<TreeViewProps> = (props) => {
	const {
		data, expanded: given, defaultExpanded = [], onExpandedChange, selected, onSelect, height,
		disabled, class: name, className, ...rest
	} = props;
	const [own, setOwn] = useState<readonly string[]>(() => defaultExpanded);
	const expanded = new Set(given ?? own);
	const { reducedMotion } = useViewport();
	// 終了を通知できないホストと動きの軽減では、閉じた行をすぐに取り除く。
	const animated = !reducedMotion && host()?.hostInfo?.motionEnd === true;
	const rows = collectRows(data, expanded, animated);
	/** 表示している行だけを持つ。仮想化した一覧では、閉じるときに残す行もここから選ぶ。 */
	const handles = useRef(new Map<string, Mounted>());
	const list = useRef<VirtualListHandle<Row> | null>(null);
	/** まだ作っていない行へ移るときの、移り先。 */
	const pending = useRef<string | null>(null);
	const long = rows.length > VIRTUAL_ROWS;
	/** 直前の描画。仮想化していたか、行を残していたか、開いていた項目。 */
	const last = useRef({ virtual: long, holding: false, expanded });
	/** 仮想化した一覧と受け渡す、空白の行の高さと行の位置。 */
	const layout = useRef<ListRows>({});
	/** 一度でも仮想化したか。戻るときに行を作り直すので、その後は行を動かさない。 */
	const virtualized = useRef(long);
	/** 最初の仮想化した一覧が残っている間だけ、全体を動かす。作り直した一覧は動かさない。 */
	const appearing = useRef(long);
	const [, setSettled] = useState(0);
	let before: readonly Mounted[] = [];

	// 閉じたときだけ直前に作った行を調べる。表示していない子の配列を別に保存しない。
	if (animated && (last.current.holding || closedBranch(last.current.expanded, expanded))) {
		before = [...handles.current.values()].sort((a, b) => a.index - b.index);
	}

	const { display, leaving, gap } = withLeaving(rows, before, layout.current.offsetOf);
	// 仮想化した一覧は、行を残す間は作り直さない。100 行以下に戻る場合も、動きの後に戻す。
	const holding = leaving.size > 0;
	const virtual = long || (last.current.virtual && holding);

	layout.current = { gap };
	last.current = { virtual, holding, expanded };
	virtualized.current ||= virtual;
	appearing.current &&= virtual;

	// 作る前に閉じた行へは、開き直してもフォーカスを移さない。
	if (pending.current !== null && !rows.some((row) => row.node.id === pending.current)) {
		pending.current = null;
	}

	/** 残した行を取り除く。 */
	const finish = (): void => {
		if (!last.current.holding) {
			return;
		}

		last.current.holding = false;
		setSettled((count) => count + 1);
	};

	const motion = useMotionEnd(
		holding ? JSON.stringify([...leaving].map((row) => row.node.id)) : null,
		0,
		finish,
	);
	const token = motion["data-ruvo-motion-end"];
	/** 今の依頼で、動きが終わった行。 */
	const ended = useRef({ token, ids: new Set<string>() });

	if (ended.current.token !== token) {
		ended.current = { token, ids: new Set() };
	}

	/** 表示している残りの行がすべて終わったら取り除く。画面外へ出た行は待たない。 */
	const settle = (): void => {
		for (const { node } of leaving) {
			if (!ended.current.ids.has(node.id) && handles.current.has(node.id)) {
				return;
			}
		}

		finish();
	};

	if (virtual && holding) {
		layout.current.afterRender = settle;
	}

	/** 行の終了の通知を覚える。親の山形の動きは待たない。 */
	const end = (id: string) => (event: MotionEndEvent): void => {
		if (event.token !== ended.current.token) {
			return;
		}

		ended.current.ids.add(id);
		settle();
	};

	/** 開閉を切り替えて知らせる。 */
	const toggle = (id: string): void => {
		const next = new Set(expanded);

		if (!next.delete(id)) {
			next.add(id);
		}

		setOwn([...next]);
		onExpandedChange?.([...next]);
	};

	/** 指定した番号の行へフォーカスを移す。 */
	const move = (index: number): void => {
		const target = Math.min(Math.max(index, 0), rows.length - 1);
		const row = rows[target];

		if (!row) {
			return;
		}

		const handle = handles.current.get(row.node.id)?.element;

		if (handle) {
			handle.focus();
			return;
		}

		pending.current = row.node.id;
		list.current?.scrollToIndex({ index: holding ? display.indexOf(row) : target, viewPosition: 0.5 });
	};

	/** 矢印キーの操作。 */
	const onKey = (row: Row, position: number) => (event: KeyEvent): void => {
		const { node, open } = row;
		// 残している行を数えない番号。
		const index = holding ? rows.indexOf(row) : position;
		const branch = node.children !== undefined;
		const actions: Record<string, () => void> = {
			ArrowUp: () => move(index - 1),
			ArrowDown: () => move(index + 1),
			Home: () => move(0),
			End: () => move(rows.length - 1),
			ArrowRight: () => {
				if (branch && !open) {
					toggle(node.id);
				} else if (open && node.children!.length > 0) {
					move(index + 1);
				}
			},
			ArrowLeft: () => {
				if (open) {
					toggle(node.id);
				} else if (row.parent !== null) {
					move(rows.findIndex((other) => other.node.id === row.parent));
				}
			},
		};
		const action = actions[event.key];

		if (action) {
			event.preventDefault();
			event.stopPropagation();
			action();
		}
	};

	/** 行を作る。`closing` は閉じた枝に残している行で、操作も読み上げも受けない。 */
	const item = (row: Row, index: number, closing = false): VNode => {
		const { node, depth, open } = row;
		const branch = node.children !== undefined;
		const checked = selected === node.id;

		if (row.gap !== undefined) {
			return jsx("view", { "aria-hidden": true, style: { height: row.gap } }, index);
		}

		return jsx("view", {
			class: [
				"ruvo-tree-row",
				!virtualized.current && !closing && "ruvo-tree-enter",
				checked && "ruvo-checked",
				closing && "ruvo-leaving",
			].filter(Boolean).join(" "),
			style: { "padding-left": `${8 + depth * 20}px` },
			role: "treeitem",
			"aria-label": node.label,
			"aria-level": depth + 1,
			"aria-expanded": branch ? open : undefined,
			"aria-selected": selected === undefined ? undefined : checked,
			disabled,
			...(closing && {
				"aria-hidden": true,
				pointerEvents: "none" as const,
				tabIndex: -1,
				"data-ruvo-motion-end": token,
				onMotionEnd: token === undefined ? undefined : end(node.id),
			}),
			ref: (element: ElementHandle | null) => {
				if (!element) {
					handles.current.delete(node.id);
					return;
				}

				handles.current.set(node.id, { element, row, index });

				if (!closing && pending.current === node.id) {
					pending.current = null;
					element.focus();
				}
			},
			onKeyDown: closing ? undefined : onKey(row, index),
			onPress: closing
				? undefined
				: () => {
					if (onSelect) {
						onSelect(node.id, node);
					} else if (branch) {
						toggle(node.id);
					}
				},
			children: [
				jsx("view", {
					class: "ruvo-tree-toggle",
					"aria-hidden": true,
					onPress: branch && !closing
						? (event: ClickEvent) => {
							event.stopPropagation();
							toggle(node.id);
						}
						: undefined,
					children: branch
						? jsx("view", {
							class: open ? "ruvo-tree-mark ruvo-checked" : "ruvo-tree-mark",
						})
						: null,
				}),
				node.icon === undefined
					? null
					: jsx("view", {
						class: "ruvo-tree-icon",
						children: typeof node.icon === "string"
							? jsx("text", { children: node.icon })
							: node.icon,
					}),
				jsx("text", { class: "ruvo-tree-label", numberOfLines: 1, children: node.label }),
			],
		}, node.id);
	};

	return jsx("view", {
		role: "tree",
		...rest,
		disabled,
		class: ["ruvo-tree", appearing.current && "ruvo-tree-appear", className ?? name]
			.filter(Boolean)
			.join(" "),
		children: virtual
			? jsx(VirtualList<Row>, {
				ref: list,
				data: display,
				ruvoRows: layout.current,
				// 省略時の高さは Engine の default.css にあり、アプリの CSS で変えられる。
				height,
				estimatedItemSize: 36,
				// 余白だけを数値キーにし、アプリの文字列の id と区別する。
				keyExtractor: (row: Row, index: number) => row.gap === undefined ? row.node.id : index,
				renderItem: (row: Row, index: number) => item(row, index, leaving.has(row)),
			})
			: display.map((row, index) => item(row, index, leaving.has(row))),
	});
};

withParts(TreeView, {
	row: "ruvo-tree-row",
	toggle: "ruvo-tree-toggle",
	mark: "ruvo-tree-mark",
	icon: "ruvo-tree-icon",
	label: "ruvo-tree-label",
});
