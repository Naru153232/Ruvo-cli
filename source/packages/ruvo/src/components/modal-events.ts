// 手前の面だけで背景と戻る操作を受け止め、閉じ始めてからは通知を重ねない。
import type { ClickEvent, KeyEvent } from "ruvo/jsx-runtime";

type ModalEvents = {
	ruvoBack?: boolean;
	"data-ruvo-modal"?: boolean;
	pointerEvents?: "none";
	onPress(event: ClickEvent): void;
	onKeyDown(event: KeyEvent): void;
};

/** 背面の入力を止め、背景、Escape、端末の戻る操作を同じ閉じる処理に渡す。 */
export function modalEvents(
	closing: boolean, close: () => void,
	{ back = true, closeOnBackdrop = true }: { back?: boolean; closeOnBackdrop?: boolean } = {},
): ModalEvents {
	return {
		ruvoBack: !closing && back ? true : undefined,
		"data-ruvo-modal": closing ? undefined : true,
		pointerEvents: closing ? "none" : undefined,
		/** 背景を押したことは、外側の部品には伝えない。 */
		onPress(event) {
			event.stopPropagation();

			if (!closing && closeOnBackdrop) {
				close();
			}
		},
		/** 閉じられない面でも、後ろの画面が戻るのを防ぐ。 */
		onKeyDown(event) {
			if (event.key !== "Escape" && event.key !== "GoBack") {
				return;
			}

			event.preventDefault();
			event.stopPropagation();

			if (!closing) {
				close();
			}
		},
	};
}
