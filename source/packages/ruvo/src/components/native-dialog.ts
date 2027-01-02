// OS の警告、操作の一覧、メニュー、日付と時刻の選択を開く、部品どうしで共通の処理。アプリは直接使わない。
import type { PopoverWheelColumn } from "ruvo/popover";
import { onAppEvent } from "ruvo/app";
import { byteLength, host } from "ruvo/operation";
import { runtime, trace, tracing } from "ruvo/runtime";

export type DialogKind = "alert" | "sheet" | "menu" | "date" | "time" | "month" | "color" | "popover";

export type DialogButton = {
	label: string;
	role?: "cancel" | "destructive";
	disabled?: boolean;
	checked?: boolean;
	icon?: string;
	separatorBefore?: boolean;
};

export type DialogInput = { value?: string; placeholder?: string; secure?: boolean };

export type DialogRequest = {
	kind: DialogKind;
	title?: string;
	message?: string;
	buttons: readonly DialogButton[];
	cancelable?: boolean;
	/** 警告の入力欄。`"color"` では、`value` が最初の色 (`#rrggbbaa`)。 */
	input?: DialogInput;
	/** メニューを出す位置。 */
	at?: readonly [number, number];
	/** メニューを出すもとの要素の枠 `[x, y, 幅, 高さ]`。iOS と Android は、OS がこれを避けて位置を決める。 */
	anchor?: readonly [number, number, number, number];
	/** OS の吹き出しの寸法と、列ごとの数値の範囲。 */
	popover?: {
		width: number; padding: number; rowHeight: number; arrow: boolean;
		placement?: string; columns: readonly PopoverWheelColumn[];
	};
	/** 日付(`YYYY-MM-DD`)、時刻(`HH:MM`)、年月(`YYYY-MM`)の最初の値と範囲、分の刻み。 */
	moment?: { value: string; min?: string; max?: string; step?: number };
};

/** 押したボタンの番号と、入力した文字か、選んだ日付、時刻、色。選ばずに閉じたら `button` は null。 */
export type DialogAnswer = {
	button: number | null;
	text: string;
	/** OS のメニューで項目を選んだときの、計測の番号。 */
	operation?: number;
};

type Pending = { sent: boolean; menu: boolean; answer: (answer: DialogAnswer) => void };
const answers = new Map<number, Pending>();

/** 送信前に Engine と同じ単位で上限を確かめる。上限を知らせない旧ホストには従来の値を使う。 */
function fits(request: DialogRequest): boolean {
	const limits = host()?.hostInfo?.dialogs;
	const bytes = limits?.maxTextBytes ?? 16 * 1024;
	const count = limits?.maxButtons ?? 256;
	const { title, message, input, moment, buttons } = request;

	if (!Array.isArray(buttons) || (buttons.length === 0) !== (request.kind === "popover") || buttons.length > count) {
		return false;
	}

	/** 不正なサロゲートを含む文字も、JSON へ変換する前に退ける。 */
	function valid(text?: string): boolean {
		try {
			return text === undefined || (typeof text === "string" && byteLength(text, bytes) <= bytes);
		} catch {
			return false;
		}
	}

	return [title, message, input?.value, input?.placeholder, moment?.value, moment?.min, moment?.max]
		.every(valid) && buttons.every((button) => button && valid(button.label));
}

/** 応答待ちから先に取り除き、再入や遅れて届いた同じ番号の結果を無視する。 */
function finish(id: number, button: number | null, text: string): void {
	const pending = answers.get(id);

	answers.delete(id);

	// 取り消しと配布版は計測しない。番号は、この通知を配る同期の batch の終わりに片付く。
	if (!pending?.menu || button === null || !runtime.busy || !tracing()) {
		pending?.answer({ button, text });
		return;
	}

	runtime.traced = id;
	trace(id, "dialog received");
	pending.answer({ button, text, operation: id });
}

/** この種類を OS が表示できるか。 */
export function hasDialog(kind: DialogKind): boolean {
	return host()?.hostInfo?.dialogs?.[kind] === true;
}

/** OS の時刻の選択で、分の刻みを指定できるか。 */
export function hasTimeSteps(): boolean {
	return host()?.hostInfo?.dialogs?.steps === true;
}

/** OS の表示を開き、答えずに閉じる関数を返す。`answer` は一度だけ、押下と同じ扱いで呼ぶ。 */
export function openDialog(
	request: DialogRequest, answer: (answer: DialogAnswer) => void,
): () => void {
	const engine = host();

	if (!engine) {
		return () => {};
	}

	const id = engine.dialogId = (engine.dialogId ?? 0) + 1;
	const sent = fits(request);

	answers.set(id, { sent, menu: request.kind === "menu", answer });

	if (sent) {
		engine.commit([["dialog", id, request]]);
	} else {
		// 呼び出し元が閉じる関数を受け取ってから、中止したことを一度だけ伝える。
		queueMicrotask(() => finish(id, null, ""));
	}

	return () => {
		if (answers.delete(id) && sent) {
			engine.commit([["dialog", id, null]]);
		}
	};
}

onAppEvent("dialog", ({ id, button, text }: DialogAnswer & { id: number }) => {
	finish(id, button ?? null, text ?? "");
});

/** 開発時の再読み込みで前のコードが捨てられるとき、開いた表示も閉じる。 */
function cleanup(): void {
	for (const [id, { sent }] of answers) {
		if (sent) {
			host()?.commit([["dialog", id, null]]);
		}
	}

	answers.clear();
}
host()?.onDispose?.(cleanup);
