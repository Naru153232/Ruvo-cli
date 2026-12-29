// 押すと OS かブラウザの共有画面を開くボタン。共有の機能を使うアプリだけに入るよう、
// `ruvo` の窓口からは公開せず、`ruvo/share-link` から読み込む。
import { jsx } from "ruvo/jsx-runtime";
import type { ClickEvent, Component, ElementProps } from "ruvo/jsx-runtime";
import { builtinLabel } from "ruvo/locale";
import { Share } from "ruvo/share";
import type { ShareContent } from "ruvo/share";

export type ShareLinkProps = ElementProps["button"] & ShareContent & {
	/** 共有画面を閉じた後に呼ぶ。共有先で送れたかは分からない。 */
	onShared?: () => void;
	/** 開けなかったときに呼ぶ。利用者が閉じただけのときは呼ばない。 */
	onError?: (error: unknown) => void;
};

/** 共有画面を開くボタン。使えない環境では押せない状態にする。 */
export const ShareLink: Component<ShareLinkProps> = (props) => {
	const {
		title, text, url, onShared, onError, onPress, onClick, disabled, children, class: given,
		className, ...rest
	} = props;

	return jsx("button", {
		...rest,
		class: ["ruvo-share-link", className ?? given].filter(Boolean).join(" "),
		disabled: disabled || !Share.isAvailable(),
		onPress: (event: ClickEvent) => {
			(onPress ?? onClick)?.(event);
			Share.open({ title, text, url }).then(
				() => onShared?.(),
				(error: unknown) => {
					if ((error as { code?: string }).code !== "cancelled") {
						onError?.(error);
					}
				},
			);
		},
		children: children ?? builtinLabel("share"),
	});
};
