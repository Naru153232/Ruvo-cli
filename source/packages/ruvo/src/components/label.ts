// 絵柄と文字の組(Label)と、URL を開く文字(Link)。どの OS でも Ruvo が描く。
import { withParts } from "ruvo/jsx-runtime";
import type { Parts } from "ruvo/jsx-runtime";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, ClickEvent, Component, ElementProps } from "ruvo/jsx-runtime";
import { Linking } from "ruvo/linking";

type ViewProps = ElementProps["view"];

export type LabelProps = Omit<ViewProps, "title"> & {
	/** 文字の前に出す絵柄。文字列は絵文字などの 1 文字として出す。 */
	icon?: Child;
	title: string;
} & Parts<"icon" | "title">;

export type LinkProps = ViewProps & {
	/** 開く URL。`Linking.openURL` が受け付ける形(https、mailto、tel など)。 */
	href: string;
	/** 文字。`children` がなければこれを出し、どちらもなければ `href` を出す。 */
	title?: string;
	/** 開けなかったときに呼ぶ。 */
	onError?: (error: unknown) => void;
};

/** 絵柄と文字を横に並べる。 */
export const Label: Component<LabelProps> = (props) => {
	const { icon, title, class: given, className, children, ...rest } = props;
	const mark = typeof icon === "string" || typeof icon === "number"
		? jsx("text", { children: String(icon) })
		: icon;

	return jsx("view", {
		...rest,
		class: ["ruvo-label", className ?? given].filter(Boolean).join(" "),
		children: [
			// 絵柄は飾りなので、読み上げは文字だけにする。
			mark === undefined || mark === null
				? null
				: jsx("view", { class: "ruvo-label-icon", "aria-hidden": true, children: mark }),
			jsx("text", { class: "ruvo-label-title", children: title }),
			children,
		],
	});
};

/** 押すと `href` を開く文字。`onPress` で `preventDefault` を呼ぶと開かない。 */
export const Link: Component<LinkProps> = (props) => {
	const {
		href, title, onError, onPress, onClick, disabled, children, class: given, className,
		...rest
	} = props;
	const content = children ?? title ?? href;

	/** 押した操作の中で開く。別の時点で呼ぶと、OS が拒む。 */
	const open = (event: ClickEvent): void => {
		let cancelled = false;

		(onPress ?? onClick)?.({
			...event,
			preventDefault: () => {
				cancelled = true;
				event.preventDefault();
			},
			stopPropagation: () => event.stopPropagation(),
		});

		if (!cancelled) {
			Linking.openURL(href).catch((error: unknown) => onError?.(error));
		}
	};

	return jsx("view", {
		role: "link",
		disabled,
		...rest,
		class: ["ruvo-link", className ?? given].filter(Boolean).join(" "),
		onPress: open,
		children: typeof content === "string" || typeof content === "number"
			? jsx("text", { children: String(content) })
			: content,
	});
};

withParts(Label, { icon: "ruvo-label-icon", title: "ruvo-label-title" });
