/**
 * 数値の状態を時刻に応じて更新する。複数の値は一つのフレームでまとめて反映する。
 * CSS のアニメーションはこの経路を通さず Rust が描画時に計算する。
 */
import { message } from "ruvo/messages";
import { untracked } from "ruvo/reactive";
import { batch, runtime } from "ruvo/runtime";
import type { Engine, State } from "ruvo/runtime";

export type Easing = "linear" | "easeIn" | "easeOut" | "easeInOut";
export type AnimationOptions = { duration?: number; easing?: Easing };
export type SpringOptions = { stiffness?: number; damping?: number; mass?: number };
export type AnimationHandle = {
	/** 現在の値で終了する。 */
	cancel(): void;
	/** 時刻の進行を一時停止する。 */
	pause(): void;
	/** 一時停止した位置から続ける。 */
	resume(): void;
	/** 目的の値まで進めて終了する。 */
	finish(): void;
};

type Clock = {
	performance: { now(): number };
	requestAnimationFrame(callback: (time: number) => void): number;
	cancelAnimationFrame(id: number): void;
};
type Sample = (elapsedMs: number) => number | null;
type Motion = {
	elapsed: number;
	previous: number;
	step(delta: number): void;
	/** 動きの軽減が有効になったときに呼ぶ。 */
	handle: Pick<AnimationHandle, "finish">;
};
type StateMotion = Motion & { handle: AnimationHandle };

const clock = globalThis as unknown as Clock;
const active = new Set<Motion>();
let current = new WeakMap<State<unknown>, StateMotion>();
let pending: number | undefined;
let background = runtime.background;
let disposed = false;

const motion = { event: motionEvent, cleanup: motionCleanup };
runtime.motion = motion;
// 直接 import したときは、画面を接続する前にこのモジュールが評価されることもある。
const host = (globalThis as typeof globalThis & { __ruvo?: Engine }).__ruvo;
host?.onDispose?.(dispose);

/** 補間が依存から消えたら、予約と停止中のハンドルの所有権を一緒に手放す。 */
function dispose(): void {
	disposed = true;
	active.clear();
	current = new WeakMap();
	schedule();

	if (runtime.motion === motion) {
		runtime.motion = undefined;
	}
}

/** フレームと同じ時計を使う。独立したテスト環境ではその環境の時計を参照する。 */
function now(): number {
	return runtime.engine?.frameTime?.() ?? clock.performance.now();
}

/** 予約は全アニメーションで一件だけ持ち、最後の停止時に解除する。 */
function schedule(): void {
	if (!active.size || background) {
		if (pending !== undefined) {
			clock.cancelAnimationFrame(pending);
		}

		pending = undefined;
	} else if (pending === undefined) {
		pending = clock.requestAnimationFrame(tick);
	}
}

/** 画面の更新間隔の違いにかかわらず、渡された時刻から位置を決める。 */
function tick(now: number): void {
	pending = undefined;

	if (background) {
		return;
	}

	try {
		batch(() => {
			for (const motion of [...active]) {
				if (!active.has(motion)) {
					continue;
				}

				const delta = Math.max(0, now - motion.previous);

				motion.previous += delta;
				motion.step(delta);
			}
		});
	} finally {
		schedule();
	}
}

/**
 * state を持たない動き (`ruvo/rn-animated`) を同じ予約に載せる。`step` には背面の時間を
 * 除いた経過時間を渡し、動きの軽減が有効になったら `finish` を呼ぶ。返す関数は予約を外す。
 */
export function frameTask(step: (elapsed: number) => void, finish: () => void): () => void {
	if (disposed) {
		throw new Error(message("animation.disposed"));
	}

	if (typeof clock.requestAnimationFrame !== "function") {
		throw new Error(message("animation.environment"));
	}

	const item: Motion = {
		elapsed: 0,
		previous: now(),
		step(delta) {
			item.elapsed += delta;
			step(item.elapsed);
		},
		handle: { finish: () => untracked(finish) },
	};

	active.add(item);
	schedule();

	return () => {
		active.delete(item);
		schedule();
	};
}

/** 背面の時間を進行に含めない。OS で動きの軽減を有効にしたら現在の動作も完了する。 */
export function motionEvent(type: string): void {
	if (type === "pause") {
		background = true;
	} else if (type === "resume" && background) {
		background = false;
		const resumed = now();

		for (const item of active) {
			item.previous = resumed;
		}
	} else if (type === "viewport" && runtime.viewport.reducedMotion) {
		for (const item of [...active]) {
			item.handle.finish();
		}
	} else {
		return;
	}

	schedule();
}

/** 破棄が確定したときに、描画前の動作だけを停止するための関数を返す。 */
export function motionCleanup(value: State<unknown>): (() => void) | undefined {
	return current.get(value)?.handle.cancel;
}

/** 呼び出し元の effect を、動かす状態に購読させずに始める。 */
function start(value: State<number>, to: number, sample: Sample): AnimationHandle {
	return untracked(() => begin(value, to, sample));
}

/** 同じ状態の古い動作を終了し、途中の値から新しい動作を始める。 */
function begin(value: State<number>, to: number, sample: Sample): AnimationHandle {
	if (disposed) {
		throw new Error(message("animation.disposed"));
	}

	const from = value.value;

	if (![from, to, to - from].every(Number.isFinite)) {
		throw new RangeError(message("animation.finite"));
	}

	const immediate = runtime.viewport.reducedMotion || from === to || sample(0) === null;

	if (!immediate && typeof clock.requestAnimationFrame !== "function") {
		throw new Error(message("animation.environment"));
	}

	current.get(value)?.handle.cancel();
	let last = from;

	/** 外部から値を更新した場合は上書きしない。 */
	function owns(): boolean {
		return current.get(value) === item && value.value === last;
	}

	/** 古いハンドルから新しい動作を止めないよう、参照を照合する。 */
	function cancel(): void {
		if (current.get(value) !== item) {
			return;
		}

		current.delete(value);
		active.delete(item);
		schedule();
	}

	/** 終点は丸め誤差を残さず指定値に合わせる。 */
	function finish(): void {
		const write = owns();

		cancel();

		if (write) {
			value.value = to;
		}
	}

	/** 明示的な停止では状態と対応だけを残す。 */
	function pause(): void {
		active.delete(item);
		schedule();
	}

	/** 背面または停止中の経過時間は除外する。 */
	function resume(): void {
		if (!owns()) {
			return cancel();
		}

		if (runtime.viewport.reducedMotion) {
			return finish();
		}

		if (active.has(item)) {
			return;
		}

		item.previous = now();
		active.add(item);
		schedule();
	}

	/** 状態が差し替えられるまで、開始点からの割合で進める。 */
	function step(delta: number): void {
		if (!owns()) {
			return cancel();
		}

		item.elapsed += delta;
		const fraction = sample(item.elapsed);

		if (fraction === null) {
			return finish();
		}

		last = from + (to - from) * fraction;

		if (!Number.isFinite(last)) {
			return finish();
		}

		value.value = last;
	}

	// ハンドルも effect から呼べるので、状態の読み取りを購読させない。
	const handle = {
		cancel,
		finish: () => untracked(finish),
		pause,
		resume: () => untracked(resume),
	};
	const item: StateMotion = { handle, elapsed: 0, previous: 0, step };

	current.set(value, item);

	if (immediate) {
		finish();
	} else {
		if (!runtime.busy) {
			runtime.engine?.onDispose?.(cancel);
		}

		resume();
	}

	return handle;
}

/** 始点と終点が一致するように正規化した二次補間。 */
function ease(kind: Easing, t: number): number {
	switch (kind) {
		case "linear": return t;
		case "easeIn": return t * t;
		case "easeOut": return t * (2 - t);
		case "easeInOut": return t < 0.5 ? 2 * t * t : 1 - 2 * (1 - t) ** 2;
	}
}

/** 指定した時間（ミリ秒）で目標値へ移動する。 */
export function animate(
	value: State<number>,
	to: number,
	options: AnimationOptions = {},
): AnimationHandle {
	const { duration = 300, easing = "linear" } = options;

	if (!Number.isFinite(duration) || duration < 0) {
		throw new RangeError(message("animation.duration"));
	}

	if (!["linear", "easeIn", "easeOut", "easeInOut"].includes(easing)) {
		throw new RangeError(message("animation.easing"));
	}

	return start(value, to, ms => ms >= duration ? null : ease(easing, ms / duration));
}

/** 減衰ばねの運動方程式を初速 0 で解き、経過時間から状態を計算する。 */
export function spring(
	value: State<number>,
	to: number,
	options: SpringOptions = {},
): AnimationHandle {
	const { stiffness = 120, damping = 14, mass = 1 } = options;
	const alpha = damping / (2 * mass);
	const frequency2 = stiffness / mass;

	if (![stiffness, damping, mass, alpha, alpha ** 2, frequency2]
		.every(n => n > 0 && Number.isFinite(n))) {
		throw new RangeError(message("animation.spring"));
	}

	const discriminant = alpha ** 2 - frequency2;
	const rate = Math.sqrt(Math.abs(discriminant));

	return start(value, to, ms => {
		const t = ms / 1000;
		let distance: number;
		let velocity: number;

		if (Math.abs(discriminant) <= 1e-9 * frequency2) {
			// 臨界減衰では、ほぼ等しい根の差による除算を避ける。
			const decay = Math.exp(-alpha * t);

			distance = decay * (1 + alpha * t);
			velocity = -frequency2 * t * decay;
		} else if (discriminant < 0) {
			const decay = Math.exp(-alpha * t);
			const wave = Math.sin(rate * t) / rate;

			distance = decay * (Math.cos(rate * t) + alpha * wave);
			velocity = -frequency2 * decay * wave;
		} else {
			// 過減衰では、二つの負の指数の和にして双曲線関数の桁あふれを避ける。
			const fast = -alpha - rate;
			const slow = frequency2 / fast;
			const a = Math.exp(slow * t);
			const b = Math.exp(fast * t);

			distance = (slow * b - fast * a) / (2 * rate);
			velocity = frequency2 * (b - a) / (2 * rate);
		}

		return Math.abs(distance) < 0.001 && Math.abs(velocity) < 0.001 ? null : 1 - distance;
	});
}
