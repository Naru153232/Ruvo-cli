// ruvo/feedback。短い通知、確認の画面、操作の一覧を、イベントの処理から呼び出して表示する。
// OS の警告や一覧がある環境ではそれを開く。ないときと短い通知のために、画面の root に
// `<FeedbackHost />` を一つ置く。
import { Platform } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import { GlassView } from "ruvo/layout";
import { builtinLabel } from "ruvo/locale";
import { untracked } from "ruvo/reactive";
import type { Component, Style, VNode } from "ruvo/jsx-runtime";
import { hasDialog, openDialog } from "ruvo/native-dialog";
import type { DialogAnswer, DialogButton, DialogInput } from "ruvo/native-dialog";
import { Dialog, Sheet } from "ruvo/overlay";
import { state, useEffect, useRef, useState } from "ruvo/state";
import { useExitValue } from "ruvo/timer";
import type { MotionEndProps } from "ruvo/timer";

export type ToastOptions = {
	/** 表示する時間(ミリ秒)。省略すると 3000。 */
	duration?: number;
	/** 表示する所。省略すると `"bottom"`。 */
	position?: "top" | "center" | "bottom";
	/** iOS は既定でガラスの背景を使う。`true` は `"regular"`、`false` は通常の背景。 */
	glass?: boolean | "regular" | "clear";
	/** 通知の見た目に足すスタイル。 */
	style?: Style;
};

export type AlertOptions = {
	title: string;
	message?: string;
	/** 進むボタンの文字。省略すると `OK`。 */
	okLabel?: string;
	/** `false` で、背景、Escape、戻る操作では閉じない。省略すると `true`。 */
	cancelable?: boolean;
	/** 進むボタンを、元に戻せない操作の色にする。 */
	destructive?: boolean;
	/** `false` で、OS の表示があっても Ruvo が描く。 */
	native?: boolean;
};

export type ConfirmOptions = AlertOptions & {
	/** やめるボタンの文字。省略すると `キャンセル`。 */
	cancelLabel?: string;
};

export type PromptOptions = ConfirmOptions & {
	/** 入力欄に最初から入れる文字。 */
	defaultValue?: string;
	placeholder?: string;
	/** 入力した文字を隠す。 */
	secure?: boolean;
};

export type AlertButton = {
	/** 文字。省略すると `OK`。 */
	text?: string;
	/** 押したときに呼ぶ。`Alert.prompt` では、入力した文字を受け取る。 */
	onPress?: (value?: string) => void;
	/** `cancel` はやめるボタン、`destructive` は元に戻せない操作の見た目になる。 */
	style?: "default" | "cancel" | "destructive";
};

export type AlertButtonOptions = {
	/** 外側を押すか戻る操作で閉じられるか。省略すると `true`。 */
	cancelable?: boolean;
	/** ボタンを押さずに閉じたときに呼ぶ。 */
	onDismiss?: () => void;
	native?: boolean;
};

export type ActionSheetAction = {
	label: string;
	onPress?: () => void;
	/** 削除など、元に戻せない操作。赤い文字で表示する。 */
	destructive?: boolean;
	disabled?: boolean;
};

export type ActionSheetOptions = {
	title?: string;
	message?: string;
	actions: readonly ActionSheetAction[];
	/** やめるボタンの文字。省略すると `キャンセル`。 */
	cancelLabel?: string;
	/** iPad と macOS で、一覧が指す位置。押したイベントの `x` と `y` を渡す。 */
	anchor?: { x: number; y: number };
	/** 選ばずに閉じたときに呼ぶ。 */
	onCancel?: () => void;
	native?: boolean;
};

/** 通知が閉じる動きの長さ(ミリ秒)。default.css の動きと合わせる。 */
const TOAST_CLOSING = 200;

type Toast = ToastOptions & { id: number; message: string; duration: number };

type Question = {
	id: number;
	kind: "alert" | "sheet";
	title?: string;
	message?: string;
	buttons: readonly DialogButton[];
	cancelable: boolean;
	input?: DialogInput;
	at?: readonly [number, number];
	native: boolean;
	answer(answer: DialogAnswer): void;
};

const toasts = state<readonly Toast[]>([]);
const questions = state<readonly Question[]>([]);
/** OS の表示を待つ依頼。先頭の一件だけを開いている。 */
const waiting: Question[] = [];
let nextId = 1;

/** 短い通知を出す。順番に一つずつ表示する。返す関数を呼ぶと、時間の前に消す。 */
export function showToast(message: string, options: ToastOptions = {}): () => void {
	const toast = { ...options, id: nextId++, message, duration: options.duration ?? 3000 };

	untracked(() => { toasts.value = [...toasts.value, toast]; });

	return () => untracked(() => removeToast(toast.id));
}

/** 表示中か順番待ちの通知を取り除く。 */
function removeToast(id: number): void {
	toasts.value = toasts.value.filter((item) => item.id !== id);
}

/** 待っている依頼の先頭を、OS の表示で開く。閉じたら次に進む。 */
function openNext(): void {
	const question = waiting[0];

	if (!question) {
		return;
	}

	const { kind, title, message, buttons, cancelable, input, at } = question;

	openDialog({ kind, title, message, buttons, cancelable, input, at }, (answer) => {
		try {
			question.answer(answer);
		} finally {
			// 応答処理から次を頼んだ場合も、ここだけで先頭を進める。
			waiting.shift();
			openNext();
		}
	});
}

/** 確認の画面か操作の一覧を順番待ちに加える。OS の表示があれば、それを使う。 */
function ask(question: Omit<Question, "id" | "native"> & { native?: boolean }): void {
	const native = question.native !== false && hasDialog(question.kind);
	const item = { ...question, id: nextId++, native };

	if (!native) {
		untracked(() => { questions.value = [...questions.value, item]; });
		return;
	}

	waiting.push(item);

	if (waiting.length === 1) {
		openNext();
	}
}

/** やめるボタンと進むボタン。 */
function choices(options: ConfirmOptions, cancel: boolean): DialogButton[] {
	const ok: DialogButton = {
		label: options.okLabel ?? "OK",
		role: options.destructive ? "destructive" : undefined,
	};

	return cancel
		? [{ label: options.cancelLabel ?? builtinLabel("cancel"), role: "cancel" }, ok]
		: [ok];
}

/** 題名と本文を伝え、答えを待つ。 */
function askOptions(
	options: ConfirmOptions, cancel: boolean, input?: DialogInput,
): Promise<DialogAnswer> {
	return new Promise((answer) => ask({
		kind: "alert",
		title: options.title,
		message: options.message,
		buttons: choices(options, cancel),
		cancelable: options.cancelable !== false,
		input,
		native: options.native,
		answer,
	}));
}

/** 伝えるだけの画面を出し、閉じられるまで待つ。 */
export async function alertDialog(options: AlertOptions): Promise<void> {
	await askOptions(options, false);
}

/** 進むかやめるかを尋ねる。背景、Escape、戻る操作は false。 */
export async function confirmDialog(options: ConfirmOptions): Promise<boolean> {
	return (await askOptions(options, true)).button === 1;
}

/** 1行の文字を尋ねる。やめたら null。 */
export async function promptDialog(options: PromptOptions): Promise<string | null> {
	const { button, text } = await askOptions(options, true, {
		value: options.defaultValue,
		placeholder: options.placeholder,
		secure: options.secure,
	});

	return button === 1 ? text : null;
}

/** ボタンごとの処理を持つ警告を出す。 */
function alertWith(
	title: string,
	message: string | undefined,
	buttons: readonly AlertButton[],
	options: AlertButtonOptions,
	input?: DialogInput,
): void {
	const shown: readonly AlertButton[] = buttons.length > 0 ? buttons : [{}];
	const handlers = shown.map((button) => button.onPress?.bind(button));

	ask({
		kind: "alert",
		title,
		message,
		buttons: shown.map(({ text = "OK", style }) => ({
			label: text,
			role: style === "default" ? undefined : style,
		})),
		cancelable: options.cancelable !== false,
		input,
		native: options.native,
		answer: ({ button, text }) => {
			if (button === null) {
				options.onDismiss?.();
			} else {
				handlers[button]?.(input ? text : undefined);
			}
		},
	});
}

/** 画面の中央に出す警告。React Native の `Alert` と同じ形で呼べる。 */
export const Alert = {
	/** 題名、本文、ボタンを出す。ボタンを省略すると `OK` だけにする。 */
	alert(
		title: string,
		message?: string,
		buttons: readonly AlertButton[] = [],
		options: AlertButtonOptions = {},
	): void {
		alertWith(title, message, buttons, options);
	},
	/** 1行の入力欄も出す。`buttons` の代わりに関数を渡すと、入力した文字を受け取る。 */
	prompt(
		title: string,
		message?: string,
		buttons?: ((value: string) => void) | readonly AlertButton[],
		type: "plain-text" | "secure-text" = "plain-text",
		defaultValue?: string,
		options: AlertButtonOptions & { placeholder?: string } = {},
	): void {
		const listener = typeof buttons === "function" ? buttons : undefined;
		const shown: readonly AlertButton[] = typeof buttons === "object"
			? buttons
			: [
				{ text: builtinLabel("cancel"), style: "cancel" },
				{ text: "OK", onPress: (value) => listener?.(value ?? "") },
			];

		alertWith(title, message, shown, options, {
			value: defaultValue,
			placeholder: options.placeholder,
			secure: type === "secure-text",
		});
	},
};

/** 画面の下から出る、操作の一覧。 */
export const ActionSheet = {
	/** 一覧を開き、選んだ操作の番号を返す。選ばずに閉じたら null。 */
	show(options: ActionSheetOptions): Promise<number | null> {
		const { anchor } = options;
		// 項目がクラスのインスタンスでも、表示した処理を元の項目に対して呼ぶ。
		const actions = options.actions.map((action) => ({
			label: action.label,
			destructive: action.destructive,
			disabled: action.disabled,
			onPress: action.onPress?.bind(action),
		}));

		return new Promise((resolve, reject) => ask({
			kind: "sheet",
			title: options.title,
			message: options.message,
			buttons: [
				...actions.map(({ label, destructive, disabled }): DialogButton => ({
					label, disabled, role: destructive ? "destructive" : undefined,
				})),
				{ label: options.cancelLabel ?? builtinLabel("cancel"), role: "cancel" },
			],
			cancelable: true,
			at: anchor && [anchor.x, anchor.y],
			native: options.native,
			answer: ({ button }) => {
				const chosen = button === null ? undefined : actions[button];

				try {
					if (chosen && !chosen.disabled) {
						chosen.onPress?.();
						resolve(button);
					} else {
						options.onCancel?.();
						resolve(null);
					}
				} catch (error) {
					reject(error);
				}
			},
		}));
	},
};

// DOM の型がないアプリの型検査でも使えるように、必要な関数だけを宣言する。
const clock = globalThis as unknown as {
	setTimeout(callback: () => void, delay: number): number;
	clearTimeout(id: number): void;
};

/** 表示中の画面に答えて、次の画面に進む。 */
function answer(question: Question, button: number | null, text = ""): void {
	if (questions.value[0] !== question) {
		return;
	}

	questions.value = questions.value.slice(1);
	question.answer({ button, text });
}

/** 明示した背景色は、通常の塗りを描かない OS のガラスにも色として渡す。 */
function toastTint(style: Style | undefined): string | undefined {
	if (typeof style === "string") {
		return /(?:^|;)\s*background(?:-color)?\s*:\s*([^;]+)/i.exec(style)?.[1]?.trim();
	}

	const color = style?.backgroundColor ?? style?.["background-color"] ?? style?.background;

	return typeof color === "string" ? color : undefined;
}

/** 通知を一つ表示し、時間が来たら消す。 */
const ToastView: Component<{ toast: Toast; leaving: boolean; exit: MotionEndProps }> = (
	{ toast, leaving, exit },
) => {
	useEffect(() => {
		const timer = clock.setTimeout(() => removeToast(toast.id), toast.duration);

		return () => clock.clearTimeout(timer);
	}, [toast.id]);

	const glass = toast.glass ?? (Platform.os === "ios");
	const props = {
		class: `ruvo-toast ruvo-toast-${toast.position ?? "bottom"}${leaving ? " ruvo-leaving" : ""}`,
		style: toast.style,
		role: "status",
		"aria-live": "polite",
		...exit,
		children: jsx("text", { children: toast.message }),
	};

	if (!glass) {
		return jsx("view", props);
	}

	return jsx(GlassView, {
		...props,
		variant: glass === true ? "regular" : glass,
		tint: toastTint(toast.style),
		pointerEvents: "none",
	});
};

/** 確認の画面か操作の一覧を、Ruvo の部品で作る。 */
const QuestionView: Component<{
	question: Question;
	visible: boolean;
	onDismiss(): void;
}> = ({ question, visible, onDismiss }) => {
	const { kind, title, message, buttons, input } = question;
	const [text, setText] = useState(input?.value ?? "");
	const isSheet = kind === "sheet";
	const last = buttons.length - 1;
	/** 閉じるときの答え。やめるボタンがあれば、それを押したことにする。 */
	const dismiss = (): void => answer(question, null, text);

	/** ボタンの1つ。 */
	const button = (item: DialogButton, index: number): VNode =>
		jsx("button", {
			class: [
				isSheet ? "ruvo-action" : undefined,
				isSheet && item.role === "cancel" ? "ruvo-action-cancel" : undefined,
				item.role === "destructive" ? "ruvo-menu-destructive" : undefined,
			].filter(Boolean).join(" ") || undefined,
			disabled: item.disabled,
			onPress: () => answer(question, index, text),
			children: item.label,
		}, index);

	return jsx(isSheet ? Sheet : Dialog, {
		visible,
		onDismiss,
		animationType: isSheet ? "slide" : "fade",
		// 閉じない場合も、戻る操作は受け取って後ろの画面へ渡さない。
		onClose: () => {
			if (question.cancelable) {
				dismiss();
			}
		},
		"aria-label": title,
		children: [
			title
				? jsx("text", {
					role: "heading",
					weight: "bold",
					class: isSheet ? "ruvo-action-title" : undefined,
					children: title,
				})
				: null,
			message
				? jsx("text", { class: isSheet ? "ruvo-action-title" : undefined, children: message })
				: null,
			input
				? jsx("input", {
					class: "ruvo-dialog-input",
					"aria-label": message ?? title,
					autoFocus: true,
					value: text,
					placeholder: input.placeholder,
					type: input.secure ? "password" : "text",
					onChangeText: setText,
					onSubmitEditing: () => answer(question, last, text),
				})
				: null,
			jsx("view", {
				class: isSheet
					? "ruvo-actions"
					: buttons.length > 2 ? "ruvo-dialog-actions ruvo-dialog-stack" : "ruvo-dialog-actions",
				children: buttons.map(button),
			}),
		],
	});
};

/** 通知、確認の画面、操作の一覧を表示する。画面の外枠の中に一つだけ置く。 */
export const FeedbackHost: Component = () => {
	const current = toasts.value[0];
	const asked = questions.value[0];
	// 次がなければ、閉じる動きの間だけ直前のものを残す。
	const [toast, exit] = useExitValue(current ?? null, TOAST_CLOSING);
	// 確認の画面は、閉じる動きを知っている Dialog と Sheet が終わりを知らせるまで残す。
	const kept = useRef<Question | undefined>(undefined);
	const [, setDismissed] = useState(0);

	if (asked) {
		kept.current = asked;
	}

	const question = kept.current;
	/** 次の画面に差し替わったときの通知では、新しい画面を消さない。 */
	const dismissed = (): void => {
		if (kept.current === question && questions.value[0] !== question) {
			kept.current = undefined;
			setDismissed((count) => count + 1);
		}
	};

	return jsx("view", {
		class: "ruvo-feedback",
		children: [
			toast ? jsx(ToastView, { toast, leaving: !current, exit }, toast.id) : null,
			question
				? jsx(QuestionView, {
					question, visible: asked !== undefined, onDismiss: dismissed,
				}, question.id)
				: null,
		],
	});
};
