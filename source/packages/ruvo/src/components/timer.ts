// 閉じる動きが終わるまで待つための、部品どうしで共通の時計。アプリは直接使わない。
import type { Child, MotionEndEvent } from "ruvo/jsx-runtime";
import { host } from "ruvo/operation";
import { useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";

/** OS が面を閉じ終えるまで、中身を残す時間(ミリ秒)。 */
export const SYSTEM_CLOSING = 500;

// DOM の型がないアプリの型検査でも使えるように、必要な関数だけを宣言する。
export const clock = globalThis as unknown as {
	setTimeout(callback: () => void, delay: number): number;
	clearTimeout(id: number): void;
};

/** 終了の通知を待てるホストで、通知が来ないときに打ち切るまでの余裕(ミリ秒)。 */
export const EXIT_LIMIT = 10_000;

/** 動きの終わりを待つ要素に付ける属性。待っていないときは何も付けない。 */
export type MotionEndProps = {
	"data-ruvo-motion-end"?: number;
	onMotionEnd?: (event: MotionEndEvent) => void;
};

/** 依頼の番号。部品をまたいで重ならないようにする。 */
let lastToken = 0;

/**
 * `phase` が `null` 以外の値に変わるたびに、動きの終わりを一度だけ待って `done` を呼ぶ。
 * 返す属性は、動く要素をすべて含む要素に付ける。
 *
 * 終了を通知できるホストでは、アプリの CSS が変えた長さまで待つ。通知が来なくても
 * `fallback + limit` ミリ秒で打ち切る。通知できないホストと `limit` が 0 のときは、
 * `fallback` ミリ秒で呼ぶ。`done` は何度呼んでも同じ結果になるようにする。
 */
export function useMotionEnd(
	phase: unknown, fallback: number, done: () => void, limit = EXIT_LIMIT,
): MotionEndProps {
	const watched = limit > 0 && host()?.hostInfo?.motionEnd === true;
	const request = useRef({ phase: null as unknown, token: 0 });
	const latest = useRef(done);

	// 同じ動きを描き直す間は番号を変えず、やり直すときは古い通知と区別する。
	if (request.current.phase !== phase) {
		request.current = { phase, token: phase === null ? 0 : ++lastToken };
	}

	latest.current = done;

	const token = request.current.token;

	useEffect(() => {
		if (!token) {
			return;
		}

		const delay = watched ? fallback + limit : fallback;
		const timer = clock.setTimeout(() => {
			// 既に届きかけていた前の時間切れで、新しい退場を終わらせない。
			if (request.current.token === token) {
				latest.current();
			}
		}, delay);

		return () => clock.clearTimeout(timer);
	}, [token, fallback, watched, limit]);

	if (!token || !watched) {
		return {};
	}

	return {
		"data-ruvo-motion-end": token,
		onMotionEnd: (event: MotionEndEvent) => {
			if (event.token === request.current.token) {
				latest.current();
			}
		},
	};
}

/**
 * 表示をやめた後も、閉じる動きが終わるまで残す。1つ目は表示するか、2つ目は残す要素に
 * 付ける属性。`delay` は既定の動きの長さで、0 ならすぐに消す。`limit` を 0 にすると、
 * 通知を使わずに `delay` だけ待つ。OS が動かす面に使う。
 */
export function useExit(
	visible: boolean, delay: number, limit = EXIT_LIMIT,
): [boolean, MotionEndProps] {
	const [shown, setShown] = useState(visible);
	const waits = Number.isFinite(delay) && delay > 0;

	useEffect(() => {
		if (visible || !waits) {
			setShown(visible);
		}
	}, [visible, delay]);

	const leaving = !visible && waits && shown;
	const props = useMotionEnd(leaving ? "exit" : null, delay, () => setShown(false), limit);

	return [visible || (waits && shown), props];
}

/** 親が選択を消したときも、閉じる面には最後に表示した子を残す。退場後は参照を解放する。 */
export function useExitContent(visible: boolean, shown: boolean, children: Child): Child {
	const last = useRef<Child>(undefined);

	if (visible || !shown) {
		last.current = visible ? children : undefined;
	}

	return last.current;
}

/** `value` が `null` になった後も、閉じる動きが終わるまで直前の値を返す。位置や中身に使う。 */
export function useExitValue<T>(value: T | null, delay: number): [T | null, MotionEndProps] {
	const last = useRef(value);

	const [shown, props] = useExit(value !== null, delay);

	if (value !== null || !shown) {
		last.current = value;
	}

	return [last.current, props];
}

/** 表示していた部品を取り除いた後に、最後に描いたときの `onDismiss` を呼ぶ。 */
export function useDismiss(shown: boolean, onDismiss: (() => void) | undefined): void {
	const latest = useRef(onDismiss);

	useLayoutEffect(() => {
		latest.current = onDismiss;
	}, [onDismiss]);

	useEffect(() => {
		if (!shown) {
			return;
		}

		return () => latest.current?.();
	}, [shown]);
}
