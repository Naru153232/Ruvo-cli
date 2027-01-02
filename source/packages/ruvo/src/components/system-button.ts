// OS の標準のボタン。OS の部品がなければ Ruvo が描く。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import { styleText } from "ruvo/props";

type ButtonProps = Omit<ElementProps["button"], "children" | "title" | "onPress" | "onClick">;

export type SystemButtonProps = ButtonProps & NativeChoice & {
	title: string;
	/** 省略すると、面のない `plain`。 */
	variant?: "plain" | "bordered" | "prominent";
	/** 削除などの取り消せない操作。赤にする。 */
	destructive?: boolean;
	onPress?: () => void;
};

/** OS の見た目のボタン。 */
export const SystemButton: Component<SystemButtonProps> = (props) => {
	const {
		title, variant = "plain", destructive, onPress, disabled, native, class: given, className,
		style, ...rest
	} = props;
	const system = nativeControl(native, "button", {
		variant: variant === "plain" ? "" : variant,
		items: [title],
		tint: destructive ? "#dc2626" : undefined,
		disabled: disabled === true,
	}, (event) => {
		if (event.value !== undefined && !disabled) {
			onPress?.();
		}
	});

	return jsx("button", {
		...rest,
		...system?.props,
		class: [
			`ruvo-system-button ruvo-system-${variant}`,
			destructive && "ruvo-system-destructive",
			system && "ruvo-native-size",
			className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		disabled,
		onPress: () => onPress?.(),
		children: title,
	});
};

// iOS の `Toolbar` が、OS の帯に置けるボタンと見分ける。
Object.assign(SystemButton, { $$bar: "system" });
