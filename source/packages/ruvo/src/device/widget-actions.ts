// ウィジェットのボタン (iOS 17 以降)。押した出来事は、completeAction を呼ぶまで端末に残る。
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps } from "ruvo/jsx-runtime";
import { callNative, onStoredEvent } from "ruvo/native";
import type { DeviceTask } from "ruvo/operation";

/** ボタンを押した出来事。 */
export type WidgetPress = {
	/** `completeAction` に渡す識別子。 */
	eventId: string;
	/** ウィジェットの名前。 */
	widget: string;
	actionId: string;
	/** 押した日時 (ミリ秒)。 */
	at: number;
};

export type WidgetButtonProps = ElementProps["view"] & { action: string; children?: Child };

/** ウィジェットの中のボタン。見た目は View と同じように指定する。 */
export const WidgetButton: Component<WidgetButtonProps> = ({ action, ...props }) =>
	jsx("view", { ...props, ruvoAction: action } as ElementProps["view"]);

export const WidgetActions = {
	/** 押した順に受け取る。アプリが動いていない間の分も届く。 */
	onAction: (listener: (event: WidgetPress) => void): (() => void) =>
		onStoredEvent("widgetActions", "action", listener),
	completeAction: (eventId: string): DeviceTask<boolean> =>
		callNative("widgetActions", "completeAction", { eventId }),
};
