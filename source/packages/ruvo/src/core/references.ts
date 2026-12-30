// 要素の参照と計測の寿命をそろえ、入れ替わる部品の購読、補間、後処理を片付ける。
import type { ElementHandle, ElementRef } from "ruvo/jsx-runtime";
import { command, runtime } from "ruvo/runtime";
import type { Hooks, Instance, Pass } from "ruvo/runtime";
import { useLayoutEffect, useMemo } from "ruvo/state";

/** `measure` の答え。`pageX` と `pageY` は画面の左上からの位置。 */
type MeasuredRect = {
	x: number;
	y: number;
	width: number;
	height: number;
	pageX: number;
	pageY: number;
};

/** 同じ要素でも参照を外して付け直したら、前のハンドルからは操作しない。 */
export type RefOwner = { id: number; tokens?: Set<number> };
export type Measurement = {
	id: number;
	answer: (rect: MeasuredRect) => void;
	cancel: () => void;
};

/** 一覧などが操作を追加した参照でも同じ要素を見つけられるよう、計測関数で照合する。 */
const owners = new WeakMap<ElementHandle["measureInWindow"], RefOwner>();

/** この参照が今も使えるかを調べる。 */
function attached(owner: RefOwner): boolean {
	return runtime.refs?.get(owner.id) === owner;
}

/** 要素への操作を送る。破棄済みの参照からは予約しない。 */
function send(owner: RefOwner, name: string, ...args: unknown[]): void {
	if (attached(owner)) {
		command(["command", owner.id, name, ...args]);
	}
}

/** 開発中のモジュールの破棄に備える。応答後は番号だけを残し、利用者の関数を持ち続けない。 */
function cancelOnDispose(token: number): void {
	runtime.engine?.onDispose?.(() => runtime.measuring?.get(token)?.cancel());
}

/** 計測の番号を関係する要素に登録する。応答か解放のどちらか一方だけが受け取る。 */
function measure(owner: RefOwner, answer: Measurement["answer"], other?: RefOwner): void {
	if (!attached(owner) || (other && !attached(other))) {
		return;
	}

	const token = runtime.measureId = (runtime.measureId ?? 0) + 1;

	/** 要素ごとの待機番号も、答えを呼ぶ前に外す。 */
	function cancel(): void {
		runtime.measuring?.delete(token);
		owner.tokens?.delete(token);
		other?.tokens?.delete(token);
	}

	(owner.tokens ??= new Set()).add(token);

	if (other) {
		(other.tokens ??= new Set()).add(token);
	}

	(runtime.measuring ??= new Map()).set(token, { id: owner.id, answer, cancel });
	cancelOnDispose(token);
	send(owner, "measure", token);
}

/** 応答が同じ要素への同じ依頼であれば、一度だけコールバックを呼ぶ。 */
export function measured(id: number, rect: MeasuredRect & { token: number }): void {
	const pending = runtime.measuring?.get(rect.token);

	if (pending?.id === id) {
		pending.cancel();
		pending.answer(rect);
	}
}

/** どちらの要素も表示中なら、基準の左上からの位置を伝える。 */
function measureLayout(
	owner: RefOwner, relativeTo: ElementHandle, callback: Parameters<ElementHandle["measureLayout"]>[1],
): void {
	if (!attached(owner)) {
		return;
	}

	const relative = owners.get(relativeTo.measureInWindow);

	/** 基準の位置に続いて、対象の要素を調べる。 */
	function next(left: number, top: number): void {
		measure(owner, ({ width, height, pageX, pageY }) => {
			callback(pageX - left, pageY - top, width, height);
		}, relative);
	}

	if (relative) {
		measure(relative, ({ pageX, pageY }) => next(pageX, pageY), owner);
	} else {
		relativeTo.measureInWindow(next);
	}
}

/** 表示中の要素に対する操作を作る。 */
function handle(id: number): ElementHandle {
	const owner: RefOwner = { id };
	const element: ElementHandle = {
		focus: () => send(owner, "focus"),
		blur: () => send(owner, "blur"),
		scrollTo: ({ x, y, animated }) => send(owner, "scrollTo", x ?? null, y ?? null, animated === true),
		scrollToEnd: (options) => send(owner, "scrollToEnd", options?.animated === true),
		flashScrollIndicators: () => send(owner, "flashScrollIndicators"),
		measure: (callback) => measure(owner, ({ x, y, width, height, pageX, pageY }) => {
			callback(x, y, width, height, pageX, pageY);
		}),
		measureInWindow: (callback) => measure(owner, ({ width, height, pageX, pageY }) => {
			callback(pageX, pageY, width, height);
		}),
		measureLayout: (relative, callback) => measureLayout(owner, relative, callback),
	};

	(runtime.refs ??= new Map()).set(id, owner);
	owners.set(element.measureInWindow, owner);
	return element;
}

/** 計測の返事が来ない要素の待機を、参照を外すときにすべて解放する。 */
function detach(id: number): void {
	const owner = runtime.refs?.get(id);

	runtime.refs?.delete(id);

	for (const token of owner?.tokens ?? []) {
		runtime.measuring?.get(token)?.cancel();
	}
}

type Ref<T> = { current: T | null } | ((value: T | null) => void);

/** 関数形式と入れ物形式の参照に、同じタイミングで値を渡す。 */
function setRef<T>(ref: Ref<T>, value: T | null): void {
	if (typeof ref === "function") {
		ref(value);
	} else {
		ref.current = value;
	}
}

/** 子の参照を部品の操作に変えて渡す。渡し先が変わると前の参照を外してから新しい参照に渡す。 */
export function useForwardedHandle<T, H>(
	ref: Ref<H> | undefined, create: (element: T) => H,
): { current: T | null } {
	// 外側の参照を替えたら、子にも付け直して前のハンドルと計測を無効にする。
	const target = useMemo(() => ({ current: null as T | null }), [ref]);

	useLayoutEffect(() => {
		if (!ref || target.current === null) {
			return;
		}

		setRef(ref, create(target.current));

		return () => setRef(ref, null);
	}, [ref, target]);

	return target;
}

/** 前の `ref` を空にし、新しい `ref` に要素を渡す。描画の確定までは予約だけにする。 */
export function moveRef(
	pass: Pass, id: number, before: ElementRef | undefined, after: ElementRef | undefined,
): void {
	if (before) {
		pass.detach.push(() => {
			detach(id);
			setRef(before, null);
		});
	}

	if (after) {
		pass.attach.push(() => setRef(after, handle(id)));
	}
}

/** 外れた購読と、状態に結び付いた補間を止める。編集前の補間は値を引き継いでも止める。 */
export function releaseHooks(pass: Pass, old: Hooks, next?: Hooks, reloaded = false): void {
	for (const [name, hook] of old) {
		const removed = next?.get(name) !== hook;

		if (hook.kind === "effect" && removed && hook.cleanup) {
			pass[hook.layout ? "detach" : "cleanups"].push(hook.cleanup);
		}

		if (hook.kind === "state" && (removed || reloaded)) {
			const cancel = runtime.motion?.cleanup(hook);

			if (cancel) {
				pass.cleanups.push(cancel);
			}
		}
	}
}

/** 外れる部分の参照と購読の後始末を、親から順に集める。 */
export function collectCleanups(pass: Pass, instance: Instance): void {
	if (instance.kind === "empty" || instance.kind === "text") {
		return;
	}

	if (instance.kind === "host") {
		if (instance.props.ref) {
			moveRef(pass, instance.id, instance.props.ref, undefined);
		}
	} else {
		if (instance.scope) {
			pass.released.push(instance.scope);
		}

		releaseHooks(pass, instance.hooks);
	}

	instance.children.forEach((child) => collectCleanups(pass, child));
}
