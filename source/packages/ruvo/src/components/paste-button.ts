// 押すとクリップボードの文字を受け取るボタン。
// クリップボードの機能を使うので、使うアプリだけに入るように独立したモジュールにする。
import { Clipboard } from "ruvo/clipboard";
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { nativeControl } from "ruvo/native-control";
import type { NativeChoice } from "ruvo/native-control";
import type { DeviceError } from "ruvo/operation";
import { styleText } from "ruvo/props";

type ButtonProps = Omit<ElementProps["button"], "children" | "onPress" | "onClick" | "onPaste">;

export type PasteButtonProps = ButtonProps & NativeChoice & {
	/** 貼り付ける文字を受け取る。クリップボードに文字がなければ呼ばない。 */
	onPaste: (text: string) => void;
	/** 読み取りを拒否されたときなどに呼ぶ。 */
	onError?: (error: DeviceError) => void;
};

/** 貼り付けのボタン。 */
export const PasteButton: Component<PasteButtonProps> = (props) => {
	const {
		onPaste, onError, disabled, native, class: given, className, style, ...rest
	} = props;
	const system = nativeControl(native, "paste", { disabled: disabled === true }, (event) => {
		if (event.text && !disabled) {
			onPaste(event.text);
		}
	});

	// OS が許可を求める環境があるので、読み取りは押下の中で始める。
	const read = (): void => {
		Clipboard.readText().then((text) => {
			if (text !== null) {
				onPaste(text);
			}
		}, (error: DeviceError) => onError?.(error));
	};

	return jsx("button", {
		...rest,
		...system?.props,
		class: [
			"ruvo-paste-button", system && "ruvo-native-size", className ?? given,
		].filter(Boolean).join(" "),
		style: system ? [styleText(system.size), styleText(style)].filter(Boolean).join("; ") : style,
		disabled: disabled || (!system && !Clipboard.isReadable()),
		onPress: read,
		children: builtinLabel("paste"),
	});
};
