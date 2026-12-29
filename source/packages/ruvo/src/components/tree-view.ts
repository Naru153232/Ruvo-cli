// 階層を開閉して選ぶ一覧。どの OS でも Ruvo が描く。件数が多いときは VirtualList で表示する。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, Component, ElementHandle, ElementProps, KeyEvent, VNode,
} from "ruvo/jsx-runtime";
import { VirtualList } from "ruvo/list";
import type { VirtualListHandle } from "ruvo/list";
import { useRef, useState } from "ruvo/state";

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

/** この行数を超えたら、見えている行だけを作る。 */
export const VIRTUAL_ROWS = 100;

/** 開いている項目だけをたどって、出す順に並べる。 */
export function visibleRows(data: readonly TreeNode[], expanded: ReadonlySet<string>): TreeRow[] {
	const rows: TreeRow[] = [];
	const walk = (nodes: readonly TreeNode[], depth: number, parent: string | null): void => {
		for (const node of nodes) {
			const open = node.children !== undefined && expanded.has(node.id);

			rows.push({ node, depth, parent, open });

			if (open) {
				walk(node.children!, depth + 1, node.id);
			}
		}
	};

	walk(data, 0, null);

	return rows;
}

/** 階層のある一覧。上下の矢印で移り、右で開く、左で閉じるか親へ移る。 */
export const TreeView: Component<TreeViewProps> = (props) => {
	const {
		data, expanded: given, defaultExpanded = [], onExpandedChange, selected, onSelect, height,
		disabled, class: name, className, ...rest
	} = props;
	const [own, setOwn] = useState<readonly string[]>(() => defaultExpanded);
	const expanded = new Set(given ?? own);
	const rows = visibleRows(data, expanded);
	const handles = useRef(new Map<string, ElementHandle>());
	const list = useRef<VirtualListHandle<TreeRow> | null>(null);
	/** まだ作っていない行へ移るときの、移り先。 */
	const pending = useRef<string | null>(null);
	const virtual = rows.length > VIRTUAL_ROWS;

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
		const row = rows[Math.min(Math.max(index, 0), rows.length - 1)];

		if (!row) {
			return;
		}

		const handle = handles.current.get(row.node.id);

		if (handle) {
			handle.focus();
			return;
		}

		pending.current = row.node.id;
		list.current?.scrollToIndex({ index: rows.indexOf(row), viewPosition: 0.5 });
	};

	/** 矢印キーの操作。 */
	const onKey = (row: TreeRow, index: number) => (event: KeyEvent): void => {
		const { node, open } = row;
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

	/** 行を作る。 */
	const item = (row: TreeRow, index: number): VNode => {
		const { node, depth, open } = row;
		const branch = node.children !== undefined;
		const checked = selected === node.id;

		return jsx("view", {
			class: checked ? "ruvo-tree-row ruvo-checked" : "ruvo-tree-row",
			style: { "padding-left": `${8 + depth * 20}px` },
			role: "treeitem",
			"aria-label": node.label,
			"aria-level": depth + 1,
			"aria-expanded": branch ? open : undefined,
			"aria-selected": selected === undefined ? undefined : checked,
			disabled,
			ref: (element: ElementHandle | null) => {
				if (!element) {
					handles.current.delete(node.id);
					return;
				}

				handles.current.set(node.id, element);

				if (pending.current === node.id) {
					pending.current = null;
					element.focus();
				}
			},
			onKeyDown: onKey(row, index),
			onPress: () => {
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
					onPress: branch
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
		class: ["ruvo-tree", className ?? name].filter(Boolean).join(" "),
		children: virtual
			? jsx(VirtualList<TreeRow>, {
				ref: list,
				data: rows,
				height: height ?? 400,
				estimatedItemSize: 36,
				keyExtractor: (row: TreeRow) => row.node.id,
				renderItem: item,
			})
			: rows.map(item),
	});
};

withParts(TreeView, {
	row: "ruvo-tree-row",
	toggle: "ruvo-tree-toggle",
	mark: "ruvo-tree-mark",
	icon: "ruvo-tree-icon",
	label: "ruvo-tree-label",
});
