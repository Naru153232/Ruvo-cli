// 閉じる動きが終わるまで待つための、部品どうしで共通の時計。アプリは直接使わない。
import { useEffect, useLayoutEffect, useRef, useState } from "ruvo/state";

// DOM の型がないアプリの型検査でも使えるように、必要な関数だけを宣言する。
export const clock = globalThis as unknown as {
	setTimeout(callback: () => void, delay: number): number;
	clearTimeout(id: number): void;
};

/** 表示をやめた後も、`delay` ミリ秒だけ残す。閉じる動きを見せる間に使う。 */
export function useLingering(visible: boolean, delay: number): boolean {
	const [shown, setShown] = useState(visible);
	const waits = Number.isFinite(delay) && delay > 0;

	useEffect(() => {
		if (visible || !waits) {
			setShown(visible);
			return;
		}

		if (!shown) {
			return;
		}

		const timer = clock.setTimeout(() => setShown(false), delay);

		return () => clock.clearTimeout(timer);
	}, [visible, delay]);

	return visible || (waits && shown);
}

/** `value` が `null` になった後も、`delay` ミリ秒だけ直前の値を返す。閉じる面の位置や中身に使う。 */
export function useLingeringValue<T>(value: T | null, delay: number): T | null {
	const last = useRef(value);

	if (value !== null) {
		last.current = value;
	}

	return useLingering(value !== null, delay) ? last.current : null;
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
