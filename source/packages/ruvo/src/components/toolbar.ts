// 画面の端の操作の並び(Toolbar)、ボタンをまとめる枠(ControlGroup)、
// 中身がないときの表示(EmptyState)。iOS の `Toolbar` の帯は、OS に渡せる中身なら OS の標準の部品
// (UINavigationBar と UIToolbar) にする。ほかは Ruvo が描く。
import { Fragment, withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { nativeAvailable, nativeView } from "ruvo/native";

type ViewProps = ElementProps["view"];

export type ToolbarProps = Omit<ViewProps, "title"> & {
	/** 上の左に置く。 */
	leading?: Child;
	/** 上の中央に置く。文字列は見出しになる。 */
	title?: Child;
	/** 上の右に置く。 */
	trailing?: Child;
	/** 下の帯に置く。 */
	bottom?: Child;
	/** `false` は、iOS でも OS の帯を使わず Ruvo が描く。CSS で帯の見た目を変えるときに使う。 */
	native?: boolean;
} & Parts<"top" | "heading" | "content" | "bottom">;

export type ControlGroupProps = ViewProps & {
	/** 縦に並べる。省略すると横。 */
	vertical?: boolean;
};

export type EmptyStateProps = Omit<ViewProps, "title"> & {
	/** 見出しの上に出す絵柄。文字列は絵文字などとして大きく出す。 */
	icon?: Child;
	title: string;
	description?: string;
	/** 下に並べるボタンなど。 */
	actions?: Child;
} & Parts<"icon" | "title" | "description" | "actions">;

/** 中身があるかを返す。 */
function present(child: Child): boolean {
	return child !== undefined && child !== null && typeof child !== "boolean";
}

/** OS の帯に渡すメニュー。 */
type BarMenu = {
	title: string | null;
	items: { label: string; disabled: boolean; destructive: boolean; checked: boolean }[];
};

/** OS の帯に渡すボタン一つ。`group` が同じボタンは、まとめて並べる。 */
type BarItem = {
	id: string;
	group: number;
	title: string;
	icon: string | null;
	disabled: boolean;
	destructive: boolean;
	prominent: boolean;
	tint: string | null;
	menu: BarMenu | null;
};

/** 押されたボタン。`menu` と `label` は、メニューの行を選んだときだけ付く。 */
type BarPress = { id: string; menu?: number; label?: string };

/** 帯のボタンと、押されたときの処理。 */
type Bar = { items: BarItem[]; actions: Map<string, (press: BarPress) => void>; groups: number };

const SystemBar = nativeView("toolbar", ["press"]);

/** OS の帯の高さ。 */
const TOP_HEIGHT = 44;
const BOTTOM_HEIGHT = 49;

/** 部品が OS の帯に置けると知らせる目印。 */
function kindOf(node: VNode): unknown {
	return node.type === "button" ? "button" : (node.type as unknown as { $$bar?: unknown }).$$bar;
}

/** 指定した属性のほかに、値があるものがないか。OS に渡せない指定があれば Ruvo が描く。 */
function only(props: VNode["props"], names: readonly string[]): boolean {
	return Object.keys(props).every((name) => names.includes(name) || props[name] === undefined);
}

/** 文字と SF Symbols の絵柄に分ける。ほかの中身があれば null。 */
function label(child: Child): { text: string; symbol: VNode["props"] | null } | null {
	if (Array.isArray(child)) {
		const parts = child.map(label);

		if (parts.some((part) => part === null) || parts.filter((part) => part!.symbol).length > 1) {
			return null;
		}

		return {
			text: parts.map((part) => part!.text).join(""),
			symbol: parts.find((part) => part!.symbol)?.symbol ?? null,
		};
	}

	if (child === null || child === undefined || typeof child === "boolean") {
		return { text: "", symbol: null };
	}

	if (typeof child !== "object") {
		return { text: String(child), symbol: null };
	}

	return kindOf(child) === "symbol"
		&& only(child.props, ["name", "label", "color", "size", "weight", "fallback"])
		? { text: "", symbol: child.props }
		: null;
}

/** OS が読める色か。 */
function hex(color: unknown): boolean {
	return color === undefined || (typeof color === "string" && /^#[0-9a-f]{6}$/i.test(color));
}

/** ボタンの押下。OS の帯からは位置が届かないので、止める操作だけを持つ値を渡す。 */
function pressed(handler: unknown): void {
	if (typeof handler === "function") {
		handler({ type: "press", stopPropagation() {}, preventDefault() {} });
	}
}

/** ボタン一つを帯に足す。OS で表せなければ false。 */
function addButton(bar: Bar, side: string, node: VNode, group: number): boolean {
	const kind = kindOf(node);
	const props = node.props;
	const menu = kind === "menu";
	const allowed = menu
		? ["items", "title", "children", "variant", "disabled", "placement", "aria-label"]
		: kind === "system"
			? ["title", "variant", "destructive", "onPress", "disabled", "aria-label"]
			: ["title", "children", "color", "onPress", "onClick", "disabled", "aria-label"];

	if (!only(props, allowed) || !hex(props.color)) {
		return false;
	}

	const content = label(menu || kind === "system"
		? (menu ? props.children : props.title)
		: props.children ?? props.title);

	if (!content || !hex(content.symbol?.color)) {
		return false;
	}

	const title: string = props["aria-label"] ?? content.symbol?.label ?? content.text;

	// 絵柄だけのボタンは、読み上げる名前が要る。
	if (!title || (!content.symbol && !content.text)) {
		return false;
	}

	const id = `${side}${bar.items.length}`;
	const rows: { label: string; onPress: () => void; disabled?: boolean }[] = menu ? props.items : [];

	bar.items.push({
		id,
		group,
		title: content.symbol ? title : content.text,
		icon: content.symbol?.name ?? null,
		disabled: props.disabled === true,
		destructive: props.destructive === true,
		prominent: props.variant === "prominent",
		tint: props.color ?? content.symbol?.color ?? null,
		menu: menu
			? {
				title: props.title ?? null,
				items: (props.items as VNode["props"][]).map((row) => ({
					label: row.label,
					disabled: row.disabled === true,
					destructive: row.destructive === true,
					checked: row.checked === true,
				})),
			}
			: null,
	});
	bar.actions.set(id, (press) => {
		if (props.disabled) {
			return;
		}

		if (!menu) {
			pressed(props.onPress);
			pressed(props.onClick);
			return;
		}

		// メニューを開いた後に項目が変わっていたら、同じ名前の項目を選ぶ。
		const shown = rows[press.menu!];
		const row = shown?.label === press.label ? shown : rows.find((item) => item.label === press.label);

		if (row && !row.disabled) {
			row.onPress();
		}
	});
	return true;
}

/** 帯の中身をボタンの並びにする。ボタンでないものがあれば false。 */
function collect(bar: Bar, side: string, child: Child, group: number | null): boolean {
	if (Array.isArray(child)) {
		return child.every((item) => collect(bar, side, item, group));
	}

	if (child === null || child === undefined || typeof child === "boolean") {
		return true;
	}

	if (typeof child !== "object") {
		return false;
	}

	if (child.type === Fragment) {
		return collect(bar, side, child.props.children, group);
	}

	if (child.type === ControlGroup) {
		return only(child.props, ["children", "aria-label"])
			&& collect(bar, side, child.props.children, group ?? ++bar.groups);
	}

	return kindOf(child) !== undefined && kindOf(child) !== "symbol"
		&& addButton(bar, side, child, group ?? ++bar.groups);
}

/** OS に渡せる帯。渡せなければ null。 */
function barOf(side: string, child: Child): Bar | null {
	const bar: Bar = { items: [], actions: new Map(), groups: 0 };

	return collect(bar, side, child, null) ? bar : null;
}

/** OS の帯。 */
function systemBar(
	slot: "top" | "bottom", title: string | null, leading: BarItem[], trailing: BarItem[],
	actions: Map<string, (press: BarPress) => void>,
): VNode {
	const height = slot === "top" ? TOP_HEIGHT : BOTTOM_HEIGHT;

	return jsx(SystemBar, {
		style: { alignSelf: "stretch", flexShrink: 0, height: `${height}px` },
		bar: slot,
		title,
		leading,
		trailing,
		onPress: (press: BarPress) => actions.get(press.id)?.(press),
	}, slot);
}

/** 上の帯を OS の部品にする。渡せない中身があれば null。 */
function systemTop(leading: Child, title: Child, trailing: Child): VNode | null {
	if (present(title) && typeof title !== "string") {
		return null;
	}

	const left = barOf("l", leading);
	const right = barOf("t", trailing);

	return left && right
		? systemBar(
			"top", (title as string | undefined) || null, left.items, right.items,
			new Map([...left.actions, ...right.actions]),
		)
		: null;
}

/** 下の帯を OS の部品にする。渡せない中身があれば null。 */
function systemBottom(child: Child): VNode | null {
	const bar = barOf("b", child);

	return bar && bar.items.length > 0
		? systemBar("bottom", null, bar.items, [], bar.actions)
		: null;
}

/** 上と下の帯の間に `children` を置く。帯は中身がある側だけを出す。 */
export const Toolbar: Component<ToolbarProps> = (props) => {
	const {
		leading, title, trailing, bottom, children, native = true, class: given, className, ...rest
	} = props;
	const name = typeof title === "string" ? title : props["aria-label"];
	const slot = (side: string, child: Child): VNode =>
		jsx("view", { class: `ruvo-toolbar-${side}`, children: child });
	// 片方の帯だけが OS に渡せるときは、その帯だけを OS の部品にする。
	const system = native && nativeAvailable("toolbar");
	const hasTop = present(leading) || present(title) || present(trailing);
	const top = hasTop
		? (system ? systemTop(leading, title, trailing) : null) ?? jsx("view", {
			class: "ruvo-toolbar-top",
			role: "toolbar",
			"aria-label": name,
			children: [
				slot("leading", leading),
				slot("title", typeof title === "string"
					? jsx("text", {
						class: "ruvo-toolbar-heading", role: "heading", "aria-level": 1,
						numberOfLines: 1, children: title,
					})
					: title),
				slot("trailing", trailing),
			],
		}, "top")
		: null;

	return jsx("view", {
		...rest,
		class: ["ruvo-toolbar", className ?? given].filter(Boolean).join(" "),
		children: [
			top,
			present(children)
				? jsx("view", { class: "ruvo-toolbar-content", children }, "content")
				: null,
			present(bottom)
				? (system ? systemBottom(bottom) : null) ?? jsx("view", {
					class: "ruvo-toolbar-bottom", role: "toolbar", "aria-label": name, children: bottom,
				}, "bottom")
				: null,
		],
	});
};

/** 関係するボタンを一つの枠にまとめる。`aria-label` を付けると、まとまりとして読み上げる。 */
export const ControlGroup: Component<ControlGroupProps> = (props) => {
	const { vertical, class: given, className, ...rest } = props;
	const name = vertical ? "ruvo-control-group ruvo-control-group-vertical" : "ruvo-control-group";

	return jsx("view", {
		role: "toolbar",
		...rest,
		class: [name, className ?? given].filter(Boolean).join(" "),
	});
};

/** 一覧や画面に出すものがないときの説明。 */
export const EmptyState: Component<EmptyStateProps> = (props) => {
	const { icon, title, description, actions, children, class: given, className, ...rest } = props;

	return jsx("view", {
		...rest,
		class: ["ruvo-empty", className ?? given].filter(Boolean).join(" "),
		children: [
			present(icon)
				? jsx("view", {
					class: "ruvo-empty-icon",
					"aria-hidden": true,
					children: typeof icon === "string" ? jsx("text", { children: icon }) : icon,
				})
				: null,
			jsx("text", {
				class: "ruvo-empty-title", role: "heading", "aria-level": 2, children: title,
			}),
			description === undefined
				? null
				: jsx("text", { class: "ruvo-empty-description", children: description }),
			children,
			present(actions)
				? jsx("view", { class: "ruvo-empty-actions", children: actions })
				: null,
		],
	});
};

withParts(Toolbar, {
	top: "ruvo-toolbar-top",
	heading: "ruvo-toolbar-heading",
	content: "ruvo-toolbar-content",
	bottom: "ruvo-toolbar-bottom",
}, true);
withParts(EmptyState, {
	icon: "ruvo-empty-icon",
	title: "ruvo-empty-title",
	description: "ruvo-empty-description",
	actions: "ruvo-empty-actions",
});
