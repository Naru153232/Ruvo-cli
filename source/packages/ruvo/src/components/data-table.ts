// 列と行の表。見出しで並べ替え、行を選ぶ。狭い画面では横へ、件数が多いときは縦に必要な行だけを
// 作る。どの OS でも Ruvo が描く。SQL の表の型 `Table` と重ならないように `DataTable` と呼ぶ。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type {
	Child, ClickEvent, ElementHandle, ElementProps, Key, KeyEvent, VNode,
} from "ruvo/jsx-runtime";
import { VirtualList } from "ruvo/list";
import type { VirtualListHandle } from "ruvo/list";
import { builtinLabel } from "ruvo/locale";
import { useRef, useState } from "ruvo/state";

export type TableColumn<T = any> = {
	/** 行の値の名前。`render` がなければ、この値を出す。 */
	key: string;
	title: string;
	/** 幅(px)。省略した列は、残りの幅を分ける(120px より狭くしない)。 */
	width?: number;
	align?: "start" | "center" | "end";
	sortable?: boolean;
	/** 2 行の順を返す。省略すると `key` の値を数か文字として比べる。 */
	compare?: (a: T, b: T) => number;
	render?: (row: T, index: number) => Child;
};

export type TableSort = { key: string; direction: "ascending" | "descending" };

export type DataTableProps<T = any> = ElementProps["view"] & {
	columns: readonly TableColumn<T>[] & Parts<"head" | "row" | "cell" | "mark" | "select">;
	data: readonly T[];
	keyExtractor: (row: T, index: number) => Key;
	/** 並べ替えの状態。省略すると部品が持つ。`null` は並べ替えない。 */
	sort?: TableSort | null;
	defaultSort?: TableSort;
	onSortChange?: (sort: TableSort) => void;
	/** `data` を並べ替え済みで渡すときに指定する。部品は見出しの印だけを出す。 */
	manualSort?: boolean;
	/** 選んでいる行の key。 */
	selected?: readonly Key[];
	/** 指定すると行を選べる。 */
	onSelectionChange?: (selected: Key[]) => void;
	/** `multiple` は押すたびに選ぶと外すを切り替える。省略すると `single`。 */
	selectionMode?: "single" | "multiple";
	/** 件数が多いときの、行を出す部分の高さ(px)。省略すると 400。 */
	height?: number;
};

/** この行数を超えたら、見えている行だけを作る。 */
const VIRTUAL_ROWS = 100;
/** 幅を指定しない列の最小の幅(px)。 */
const MIN_COLUMN = 120;

/** 行の値を名前で読む。 */
function read(row: unknown, key: string): unknown {
	return (row as Record<string, unknown> | null)?.[key];
}

/** 数は大小で、ほかは文字として比べる。値のないものは後ろにする。 */
export function compareValues(a: unknown, b: unknown): number {
	if (a === b) {
		return 0;
	}

	if (a === null || a === undefined) {
		return 1;
	}

	if (b === null || b === undefined) {
		return -1;
	}

	if (typeof a === "number" && typeof b === "number") {
		return a - b;
	}

	return String(a).localeCompare(String(b));
}

/** `sort` の順に並べた写しを返す。値のないものは、向きによらず後ろにする。 */
export function sortRows<T>(
	data: readonly T[], columns: readonly TableColumn<T>[], sort: TableSort | null | undefined,
): readonly T[] {
	const column = sort && columns.find((item) => item.key === sort.key);

	if (!column) {
		return data;
	}

	const sign = sort.direction === "ascending" ? 1 : -1;

	return [...data].sort((a, b) => {
		if (column.compare) {
			return sign * column.compare(a, b);
		}

		const [left, right] = [read(a, column.key), read(b, column.key)];
		const missing = left === null || left === undefined || right === null || right === undefined;

		return (missing ? 1 : sign) * compareValues(left, right);
	});
}

/** 列の幅と揃え方。どの行も同じ指定にして、列の位置をそろえる。 */
function cellStyle(column: TableColumn): Record<string, string> {
	const justify = { start: "flex-start", center: "center", end: "flex-end" };

	return {
		flex: column.width === undefined ? `1 0 ${MIN_COLUMN}px` : `0 0 ${column.width}px`,
		"justify-content": justify[column.align ?? "start"],
	};
}

/** セルの中身。 */
function cell(column: TableColumn, row: unknown, index: number): Child {
	const value = column.render ? column.render(row, index) : read(row, column.key);

	if (value === null || value === undefined) {
		return null;
	}

	return typeof value === "object"
		? (value as Child)
		: jsx("text", { numberOfLines: 1, children: String(value) });
}

/** 表。幅が足りないときは、見出しと行を一緒に横へ動かす。 */
export function DataTable<T>(props: DataTableProps<T>): VNode {
	const {
		columns, data, keyExtractor, sort: given, defaultSort, onSortChange, manualSort, selected = [],
		onSelectionChange, selectionMode = "single", height, disabled, class: name, className, ...rest
	} = props;
	const [own, setOwn] = useState<TableSort | null>(() => defaultSort ?? null);
	const sort = given !== undefined ? given : own;
	const rows = manualSort ? data : sortRows(data, columns, sort);
	const chosen = new Set(selected);
	const handles = useRef(new Map<Key, ElementHandle>());
	const list = useRef<VirtualListHandle<T> | null>(null);
	const pending = useRef<Key | null>(null);
	const total = columns.reduce((sum, column) => sum + (column.width ?? MIN_COLUMN), 0);

	/** 見出しを押すたびに、昇順と降順を切り替える。 */
	const toggle = (key: string): void => {
		const next: TableSort = {
			key,
			direction: sort?.key === key && sort.direction === "ascending" ? "descending" : "ascending",
		};

		setOwn(next);
		onSortChange?.(next);
	};

	/** 行を選ぶ。 */
	const select = (key: Key): void => {
		if (selectionMode === "single") {
			onSelectionChange?.([key]);
			return;
		}

		const next = new Set(chosen);

		if (!next.delete(key)) {
			next.add(key);
		}

		onSelectionChange?.([...next]);
	};

	/** 指定した番号の行へフォーカスを移す。 */
	const move = (index: number): void => {
		const at = Math.min(Math.max(index, 0), rows.length - 1);
		const key = keyExtractor(rows[at] as T, at);
		const handle = handles.current.get(key);

		if (handle) {
			handle.focus();
			return;
		}

		pending.current = key;
		list.current?.scrollToIndex({ index: at, viewPosition: 0.5 });
	};

	/** 見出しの 1 列。 */
	const head = (column: TableColumn<T>): VNode => {
		const direction = sort?.key === column.key ? sort.direction : null;
		const title = jsx("text", { numberOfLines: 1, children: column.title });

		if (!column.sortable) {
			return jsx("view", {
				class: "ruvo-table-cell", style: cellStyle(column), children: title,
			}, column.key);
		}

		return jsx("view", {
			class: "ruvo-table-cell ruvo-table-sortable",
			style: cellStyle(column),
			role: "button",
			"aria-label": direction ? `${column.title}, ${builtinLabel(direction)}` : column.title,
			disabled,
			onPress: () => toggle(column.key),
			children: [
				title,
				jsx("view", {
					class: direction
						? `ruvo-table-mark ruvo-table-${direction}`
						: "ruvo-table-mark",
					"aria-hidden": true,
				}),
			],
		}, column.key);
	};

	const selectable = onSelectionChange !== undefined;
	// 役割がボタンの行は中を読まないので、`render` の列がある表では、選ぶボタンを中に別に置く。
	const separate = selectable && columns.some((column) => column.render);

	/** 行の読み上げの名前。`render` の列しかなければ、最初の列の値を使う。 */
	const nameOf = (row: T, key: Key): string => {
		const plain = columns.filter((column) => !column.render);
		const spoken = plain
			.map((column) => `${column.title} ${read(row, column.key) ?? ""}`)
			.join(", ");
		const first = read(row, columns[0]?.key ?? "");

		return spoken || (typeof first === "object" || first === undefined
			? String(key)
			: `${columns[0]!.title} ${first}`);
	};

	/** 行を選ぶ操作。行か、行の中の選ぶボタンに付ける。 */
	const control = (row: T, index: number, key: Key): Record<string, unknown> => ({
		role: "button",
		"aria-label": nameOf(row, key),
		"aria-selected": chosen.has(key),
		disabled,
		onKeyDown: (event: KeyEvent) => {
			const step: Record<string, number> = {
				ArrowUp: index - 1, ArrowDown: index + 1, Home: 0, End: rows.length - 1,
			};

			if (event.key in step) {
				event.preventDefault();
				event.stopPropagation();
				move(step[event.key]!);
			}
		},
		ref: (element: ElementHandle | null) => {
			if (!element) {
				handles.current.delete(key);
				return;
			}

			handles.current.set(key, element);

			if (pending.current === key) {
				pending.current = null;
				element.focus();
			}
		},
	});

	/** データの 1 行。 */
	const line = (row: T, index: number): VNode => {
		const key = keyExtractor(row, index);
		const cells = columns.map((column) => jsx("view", {
			class: "ruvo-table-cell",
			style: cellStyle(column),
			// 選ぶボタンの名前に含めた値は、もう一度読まない。
			"aria-hidden": separate && !column.render ? true : undefined,
			children: cell(column, row, index),
		}, column.key));

		return jsx("view", {
			...(selectable && !separate ? control(row, index, key) : {}),
			onPress: selectable && !disabled ? () => select(key) : undefined,
			class: chosen.has(key) ? "ruvo-table-row ruvo-checked" : "ruvo-table-row",
			children: separate
				? [
					// 行全体の大きさで、後ろに置く。指とマウスは通して、行と中のボタンに届ける。
					jsx("view", {
						...control(row, index, key),
						class: "ruvo-table-select",
						pointerEvents: "none",
						onPress: (event: ClickEvent) => {
							event.stopPropagation();
							select(key);
						},
					}, "ruvo-select"),
					...cells,
				]
				: cells,
		}, key);
	};

	return jsx("view", {
		role: "table",
		...rest,
		disabled,
		class: ["ruvo-table", className ?? name].filter(Boolean).join(" "),
		children: jsx("view", {
			class: "ruvo-scroll-view ruvo-horizontal ruvo-table-scroll",
			children: jsx("view", {
				class: "ruvo-table-content",
				style: { "min-width": `${total}px` },
				children: [
					jsx("view", { class: "ruvo-table-head", children: columns.map(head) }),
					rows.length > VIRTUAL_ROWS
						? jsx(VirtualList<T>, {
							ref: list,
							data: rows,
							// 省略時の高さは Engine の default.css にあり、アプリの CSS で変えられる。
							height,
							estimatedItemSize: 41,
							keyExtractor,
							renderItem: line,
						})
						: rows.map(line),
				],
			}),
		}),
	});
}

withParts(DataTable, {
	head: "ruvo-table-head",
	row: "ruvo-table-row",
	cell: "ruvo-table-cell",
	mark: "ruvo-table-mark",
	select: "ruvo-table-select",
});
