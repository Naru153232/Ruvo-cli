// 画面の端の操作の並び(Toolbar)、ボタンをまとめる枠(ControlGroup)、
// 中身がないときの表示(EmptyState)。どの OS でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";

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

/** 上と下の帯の間に `children` を置く。帯は中身がある側だけを出す。 */
export const Toolbar: Component<ToolbarProps> = (props) => {
	const { leading, title, trailing, bottom, children, class: given, className, ...rest } = props;
	const name = typeof title === "string" ? title : props["aria-label"];
	const slot = (side: string, child: Child): VNode =>
		jsx("view", { class: `ruvo-toolbar-${side}`, children: child });
	const top = present(leading) || present(title) || present(trailing)
		? jsx("view", {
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
				? jsx("view", {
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
});
withParts(EmptyState, {
	icon: "ruvo-empty-icon",
	title: "ruvo-empty-title",
	description: "ruvo-empty-description",
	actions: "ruvo-empty-actions",
});
