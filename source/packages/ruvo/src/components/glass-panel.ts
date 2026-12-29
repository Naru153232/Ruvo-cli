// 見出しと説明を持つガラスの板。GlassView で描くので、反応や見た目は GlassView と同じになる。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Component } from "ruvo/jsx-runtime";
import { GlassView } from "ruvo/layout";
import type { GlassViewProps } from "ruvo/layout";

export type GlassPanelProps = Omit<GlassViewProps, "variant" | "onPress"> & {
	title?: string;
	subtitle?: string;
	/** 背景がより透けるガラスにする。 */
	clear?: boolean;
	/** ガラスに付ける色。`#rrggbb` で指定する。 */
	tint?: string;
	/** 角の丸み。省略すると 24。 */
	radius?: number;
	/** 板を押したとき。 */
	onTap?: () => void;
} & Parts<"title" | "subtitle">;

/** `#rrggbb` を透ける色にする。ほかの形は指定なしにする。 */
function translucent(color: string | undefined): string | undefined {
	if (!color || !/^#[0-9a-fA-F]{6}$/.test(color)) {
		return undefined;
	}

	const value = Number.parseInt(color.slice(1), 16);

	return `rgba(${value >> 16}, ${(value >> 8) & 255}, ${value & 255}, 0.35)`;
}

/** 見出しと説明を持つガラスの板。大きさは CSS で変える。 */
export const GlassPanel: Component<GlassPanelProps> = (props) => {
	const {
		title, subtitle, clear, tint, radius = 24, onTap, children,
		class: given, className, ...rest
	} = props;

	return jsx(GlassView, {
		role: onTap ? "button" : undefined,
		borderRadius: radius,
		...rest,
		class: ["ruvo-glass-panel", className ?? given].filter(Boolean).join(" "),
		variant: clear ? "clear" : "regular",
		tint: translucent(tint),
		onPress: onTap,
		children: [
			title ? jsx("text", { class: "ruvo-glass-panel-title", children: title }) : null,
			subtitle ? jsx("text", { class: "ruvo-glass-panel-subtitle", children: subtitle }) : null,
			children,
		],
	});
};

withParts(GlassPanel, {
	title: "ruvo-glass-panel-title",
	subtitle: "ruvo-glass-panel-subtitle",
});
