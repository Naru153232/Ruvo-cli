// 設定画面の形の部品。見出しと説明の付いた面(FormSection)、名前と値の行(LabeledContent)、
// 見出しの付いた枠(GroupBox)。どの OS でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, Key, VNode } from "ruvo/jsx-runtime";

type ViewProps = ElementProps["view"];

export type FormSectionProps = Omit<ViewProps, "title"> & {
	/** 面の上に出す見出し。 */
	title?: string;
	/** 面の下に出す説明。 */
	footer?: Child;
} & Parts<"title" | "surface" | "row" | "footer">;

export type LabeledContentProps = ViewProps & {
	/** 左に出す名前。 */
	label: string;
	/** 右に出す値。部品を出すときは `children` に書く。 */
	value?: string | number;
} & Parts<"label" | "value">;

export type GroupBoxProps = Omit<ViewProps, "title"> & {
	title?: string;
} & Parts<"title">;

/** 入れ子の配列を一列にする。key は配列の位置を含めて重ならないようにする。 */
function flatten(children: Child, prefix: string): [Key, Child][] {
	if (Array.isArray(children)) {
		return children.flatMap((child, index) => flatten(child, `${prefix}.${index}`));
	}

	if (children === null || children === undefined || typeof children === "boolean") {
		return [];
	}

	const own = typeof children === "object" ? (children as VNode).key : null;

	// key のある子は、並びが変わっても同じ行として扱う。
	return [[own === null ? prefix : `${prefix.slice(0, prefix.lastIndexOf("."))}:${own}`, children]];
}

/** 子を角の丸い面に縦に並べ、間に線を引く。 */
export const FormSection: Component<FormSectionProps> = (props) => {
	const { title, footer, children, class: given, className, ...rest } = props;
	const rows = flatten(children, "0").map(([key, child]) => jsx("view", {
		class: "ruvo-section-row",
		children: typeof child === "string" || typeof child === "number"
			? jsx("text", { children: String(child) })
			: child,
	}, key));

	return jsx("view", {
		...rest,
		class: ["ruvo-section", className ?? given].filter(Boolean).join(" "),
		children: [
			title === undefined
				? null
				: jsx("text", {
					class: "ruvo-section-title", role: "heading", "aria-level": 3, children: title,
				}),
			jsx("view", { class: "ruvo-section-surface", children: rows }),
			footer === undefined || footer === null
				? null
				: jsx("view", {
					class: "ruvo-section-footer",
					children: typeof footer === "string" ? jsx("text", { children: footer }) : footer,
				}),
		],
	});
};

/** 左に名前、右に値か部品を置く。 */
export const LabeledContent: Component<LabeledContentProps> = (props) => {
	const { label, value, children, class: given, className, ...rest } = props;

	return jsx("view", {
		...rest,
		class: ["ruvo-labeled", className ?? given].filter(Boolean).join(" "),
		children: [
			jsx("text", { class: "ruvo-labeled-label", children: label }),
			jsx("view", {
				class: "ruvo-labeled-value",
				children: [
					value === undefined ? null : jsx("text", { children: String(value) }),
					children,
				],
			}),
		],
	});
};

/** 見出しと細い枠でまとめる。 */
export const GroupBox: Component<GroupBoxProps> = (props) => {
	const { title, children, class: given, className, ...rest } = props;

	return jsx("view", {
		...rest,
		class: ["ruvo-group-box", className ?? given].filter(Boolean).join(" "),
		children: [
			title === undefined
				? null
				: jsx("text", {
					class: "ruvo-group-box-title", role: "heading", "aria-level": 3, children: title,
				}),
			children,
		],
	});
};

withParts(FormSection, {
	title: "ruvo-section-title",
	surface: "ruvo-section-surface",
	row: "ruvo-section-row",
	footer: "ruvo-section-footer",
});
withParts(LabeledContent, { label: "ruvo-labeled-label", value: "ruvo-labeled-value" });
withParts(GroupBox, { title: "ruvo-group-box-title" });
