// ruvo/rn-animated。React Native の Animated と Easing の一部。値は JavaScript で毎フレーム計算する。
import { frameTask } from "ruvo/animation";
import { jsx } from "ruvo/jsx-runtime";
import type { VNode } from "ruvo/jsx-runtime";
import { Image, Text, View } from "ruvo/rn-components";
import { FlatList } from "ruvo/rn-lists";
import { ScrollView } from "ruvo/rn-scroll";
import { flattenStyle } from "ruvo/rn-style";
import { batch, runtime } from "ruvo/runtime";
import { useEffect, useState } from "ruvo/state";

type Props = Record<string, any>;
type EasingFunction = (t: number) => number;
type EndCallback = (result: { finished: boolean }) => void;

/** 制御点 (x1, y1)、(x2, y2) の 3 次ベジェ曲線。x から二分法で y を求める。 */
function bezier(x1: number, y1: number, x2: number, y2: number): EasingFunction {
	const at = (a: number, b: number, s: number) =>
		3 * a * s * (1 - s) ** 2 + 3 * b * s ** 2 * (1 - s) + s ** 3;

	return (t) => {
		let low = 0;
		let high = 1;

		if (t <= 0 || t >= 1) {
			return t;
		}

		for (let i = 0; i < 30; i++) {
			const middle = (low + high) / 2;

			if (at(x1, x2, middle) < t) {
				low = middle;
			} else {
				high = middle;
			}
		}

		return at(y1, y2, low);
	};
}

const ease = bezier(0.42, 0, 1, 1);

export const Easing = {
	step0: (t: number) => (t > 0 ? 1 : 0),
	step1: (t: number) => (t >= 1 ? 1 : 0),
	linear: (t: number) => t,
	ease,
	quad: (t: number) => t * t,
	cubic: (t: number) => t * t * t,
	poly: (n: number) => (t: number) => t ** n,
	sin: (t: number) => 1 - Math.cos((t * Math.PI) / 2),
	circle: (t: number) => 1 - Math.sqrt(1 - t * t),
	exp: (t: number) => 2 ** (10 * (t - 1)),
	elastic: (bounciness = 1) => (t: number) =>
		1 - Math.cos((t * Math.PI) / 2) ** 3 * Math.cos(t * bounciness * Math.PI),
	back: (s = 1.70158) => (t: number) => t * t * ((s + 1) * t - s),
	bounce: (t: number) => {
		const at = (offset: number, base: number) => 7.5625 * (t - offset) ** 2 + base;

		if (t < 1 / 2.75) {
			return at(0, 0);
		}

		if (t < 2 / 2.75) {
			return at(1.5 / 2.75, 0.75);
		}

		return t < 2.5 / 2.75 ? at(2.25 / 2.75, 0.9375) : at(2.625 / 2.75, 0.984375);
	},
	bezier,
	in: (easing: EasingFunction) => easing,
	out: (easing: EasingFunction) => (t: number) => 1 - easing(1 - t),
	inOut: (easing: EasingFunction) => (t: number) =>
		t < 0.5 ? easing(t * 2) / 2 : 1 - easing((1 - t) * 2) / 2,
};

/** 変化を知らせる値。 */
abstract class AnimatedNode {
	abstract __value(): any;
	/** 変化を購読し、解除する関数を返す。 */
	abstract __attach(listener: () => void): () => void;

	interpolate(config: InterpolationConfig): AnimatedNode {
		return new Derived([this], () => interpolate(Number(this.__value()), config));
	}
}

/** ほかの値から計算する値。 */
class Derived extends AnimatedNode {
	private parents: AnimatedNode[];
	private compute: () => unknown;

	constructor(parents: AnimatedNode[], compute: () => unknown) {
		super();
		this.parents = parents;
		this.compute = compute;
	}

	__value(): any {
		return this.compute();
	}

	__attach(listener: () => void): () => void {
		// 同じ親を二度使う値もあるので、親ごとに別の関数で購読する。
		const detach = this.parents.map((parent) => parent.__attach(() => listener()));

		return () => detach.forEach((remove) => remove());
	}
}

class AnimatedValue extends AnimatedNode {
	private current: number;
	private offset = 0;
	private listeners = new Set<() => void>();
	private named = new Map<string, () => void>();
	private nextId = 0;
	/** 動かしている処理を止める関数。 */
	__stop: (() => void) | null = null;
	/** 値を見せている部品の数。`addListener` の利用者は数えない。 */
	private attached = 0;
	/** 一度は部品が値を見せ、今はどの部品も見せていない。 */
	__orphaned = false;

	constructor(value: number) {
		super();
		this.current = value;
	}

	__value(): number {
		return this.current + this.offset;
	}

	/** オフセットを含まない値。 */
	__raw(): number {
		return this.current;
	}

	__attach(listener: () => void): () => void {
		this.listeners.add(listener);
		this.attached++;
		this.__orphaned = false;

		let detached = false;

		return () => {
			if (detached) {
				return;
			}

			detached = true;
			this.listeners.delete(listener);

			if (--this.attached > 0) {
				return;
			}

			// 描き直しでは外した直後に付け直すので、同じ処理が終わってから判断する。
			queueMicrotask(() => {
				if (this.attached === 0) {
					this.__orphaned = true;
					this.__stop?.();
				}
			});
		};
	}

	/** 動きを止めずに値を書く。 */
	__update(value: number): void {
		this.current = value;
		this.listeners.forEach((listener) => listener());
	}

	setValue(value: number): void {
		this.__stop?.();
		this.__update(value);
	}

	setOffset(offset: number): void {
		this.offset = offset;
		this.__update(this.current);
	}

	flattenOffset(): void {
		this.current += this.offset;
		this.offset = 0;
	}

	extractOffset(): void {
		this.offset += this.current;
		this.current = 0;
	}

	addListener(listener: (state: { value: number }) => void): string {
		const id = String(this.nextId++);
		const notify = () => listener({ value: this.__value() });

		this.named.set(id, notify);
		this.listeners.add(notify);

		return id;
	}

	removeListener(id: string): void {
		const notify = this.named.get(id);

		if (notify) {
			this.listeners.delete(notify);
			this.named.delete(id);
		}
	}

	removeAllListeners(): void {
		for (const id of [...this.named.keys()]) {
			this.removeListener(id);
		}
	}

	stopAnimation(callback?: (value: number) => void): void {
		this.__stop?.();
		callback?.(this.__value());
	}

	resetAnimation(callback?: (value: number) => void): void {
		this.stopAnimation(callback);
	}
}

class AnimatedValueXY {
	x: AnimatedValue;
	y: AnimatedValue;

	constructor(value: { x: number; y: number } = { x: 0, y: 0 }) {
		this.x = new AnimatedValue(value.x);
		this.y = new AnimatedValue(value.y);
	}

	setValue({ x, y }: { x: number; y: number }): void {
		this.x.setValue(x);
		this.y.setValue(y);
	}

	setOffset({ x, y }: { x: number; y: number }): void {
		this.x.setOffset(x);
		this.y.setOffset(y);
	}

	flattenOffset(): void {
		this.x.flattenOffset();
		this.y.flattenOffset();
	}

	extractOffset(): void {
		this.x.extractOffset();
		this.y.extractOffset();
	}

	stopAnimation(callback?: (value: { x: number; y: number }) => void): void {
		this.x.stopAnimation();
		this.y.stopAnimation();
		callback?.({ x: this.x.__value(), y: this.y.__value() });
	}

	getLayout() {
		return { left: this.x, top: this.y };
	}

	getTranslateTransform() {
		return [{ translateX: this.x }, { translateY: this.y }];
	}
}

type InterpolationConfig = {
	inputRange: readonly number[];
	outputRange: readonly (number | string)[];
	easing?: EasingFunction;
	extrapolate?: "extend" | "clamp" | "identity";
	extrapolateLeft?: "extend" | "clamp" | "identity";
	extrapolateRight?: "extend" | "clamp" | "identity";
};

const NUMBERS = /-?\d*\.?\d+(?:e[+-]?\d+)?/gi;

/** `#rgb` などの色は、数値を補間できるように `rgba()` にする。 */
function normalize(text: string): string {
	const hex = /^#([0-9a-f]{3,8})$/i.exec(text)?.[1];

	if (!hex) {
		return text.replace(/,\s+/g, ",");
	}

	const full = hex.length < 6 ? [...hex].map((c) => c + c).join("") : hex;
	const [r, g, b, a = 255] = full.match(/../g)!.map((pair) => parseInt(pair, 16));

	return `rgba(${r},${g},${b},${a / 255})`;
}

/** 入力の範囲に合う出力を、直線で補って求める。文字列は、数値の部分だけを補う。 */
function interpolate(input: number, config: InterpolationConfig): number | string {
	const { inputRange, outputRange, easing = Easing.linear } = config;
	let i = 1;

	while (i < inputRange.length - 1 && inputRange[i]! < input) {
		i++;
	}

	const from = inputRange[i - 1]!;
	const to = inputRange[i]!;
	let value = input;
	const side = input < from ? config.extrapolateLeft : input > to ? config.extrapolateRight : undefined;
	const mode = input < from || input > to ? side ?? config.extrapolate ?? "extend" : undefined;

	if (mode === "identity") {
		return input;
	}

	if (mode === "clamp") {
		value = Math.min(Math.max(value, from), to);
	}

	let t = to === from ? (value >= to ? 1 : 0) : (value - from) / (to - from);

	if (t >= 0 && t <= 1) {
		t = easing(t);
	}

	const a = outputRange[i - 1]!;
	const b = outputRange[i]!;

	if (typeof a === "number" && typeof b === "number") {
		return a + (b - a) * t;
	}

	const start = normalize(String(a));
	const end = normalize(String(b));
	const targets = end.match(NUMBERS) ?? [];
	let index = 0;

	if (start.replace(NUMBERS, "#") !== end.replace(NUMBERS, "#")) {
		throw new Error(`ruvo: cannot interpolate between "${a}" and "${b}"`);
	}

	return start.replace(NUMBERS, (number) =>
		String(Number(number) + (Number(targets[index++]) - Number(number)) * t));
}

type Animation = {
	start(callback?: EndCallback): void;
	stop(): void;
	reset(): void;
	/** 動かす値。`loop` が表示先の有無を調べる。 */
	__values(): AnimatedValue[];
};

/** 動きの軽減が有効なら、途中を見せずに終点にする。 */
function reduced(): boolean {
	return runtime.viewport.reducedMotion;
}

/**
 * `step` が `true` を返すまで、毎フレーム経過時間を渡す。返す関数は中断する。
 * `finish` は動きの軽減が有効になったときに終点を書く。省くと最後まで待つ。
 */
function frames(
	step: (elapsed: number) => boolean,
	done: EndCallback,
	finish?: () => void,
): () => void {
	let finished = false;

	/** 予約を外して、一度だけ結果を知らせる。 */
	const end = (result: boolean): void => {
		if (!finished) {
			finished = true;
			release();
			done({ finished: result });
		}
	};
	const release = frameTask(
		(elapsed) => {
			let ended = false;

			try {
				batch(() => {
					ended = step(elapsed);
				});
			} catch (error) {
				finished = true;
				release();
				throw error;
			}

			if (ended) {
				end(true);
			}
		},
		() => {
			if (finish && !finished) {
				finish();
				end(true);
			}
		},
	);

	return () => end(false);
}

/** 経過時間から値を求める関数と、終点。 */
type Sample = {
	to: number;
	next: (elapsed: number) => { value: number; done: boolean };
};

/** 一つの値を動かす。`sample` は、始点から経過時間ごとの値を求める関数を作る。 */
function drive(value: AnimatedValue, sample: (from: number) => Sample): Animation {
	let stop: (() => void) | null = null;
	let initial: number | undefined;

	return {
		start(callback) {
			value.__stop?.();
			initial ??= value.__raw();

			const { to, next } = sample(value.__raw());

			/** 終点が数値でなければ、今の値を残す。 */
			const settle = (): void => {
				if (Number.isFinite(to)) {
					value.__update(to);
				}
			};

			if (reduced() || !Number.isFinite(to)) {
				stop = null;
				settle();
				callback?.({ finished: true });
				return;
			}

			stop = frames(
				(elapsed) => {
					const result = next(elapsed);

					// 計算が発散したら、終点で終える。
					if (!Number.isFinite(result.value)) {
						settle();
						return true;
					}

					value.__update(result.value);

					return result.done;
				},
				(result) => {
					value.__stop = null;
					callback?.(result);
				},
				settle,
			);
			value.__stop = stop;
		},
		stop: () => stop?.(),
		reset() {
			stop?.();

			if (initial !== undefined) {
				value.__update(initial);
			}
		},
		__values: () => [value],
	};
}

/** `ValueXY` は、縦と横を同時に動かす。 */
function each(
	value: AnimatedValue | AnimatedValueXY,
	config: Props,
	animate: (value: AnimatedValue, config: Props) => Animation,
): Animation {
	if (!(value instanceof AnimatedValueXY)) {
		return animate(value, config);
	}

	const axis = (name: "x" | "y") =>
		animate(value[name], {
			...config,
			toValue: config.toValue?.[name],
			velocity: config.velocity?.[name],
		});

	return parallel([axis("x"), axis("y")]);
}

/** 目標は、数値か別の値。 */
function target(value: unknown): number {
	return value instanceof AnimatedNode ? Number(value.__value()) : Number(value);
}

function timingValue(value: AnimatedValue, config: Props): Animation {
	const { duration = 500, delay = 0, easing = Easing.inOut(Easing.ease) } = config;

	return drive(value, (from) => {
		const to = target(config.toValue);

		// 時間が数値でなければ、すぐに終点にする。
		const timed = Number.isFinite(duration) && Number.isFinite(delay);

		return {
			to,
			next: (elapsed) => {
				const t = duration > 0 ? Math.min(Math.max((elapsed - delay) / duration, 0), 1) : 1;
				const done = !timed || elapsed >= delay + duration;

				return { value: done ? to : from + (to - from) * easing(t), done };
			},
		};
	});
}

/** React Native と同じ式で、`friction` と `tension` をばねの定数にする。 */
function springValue(value: AnimatedValue, config: Props): Animation {
	const origami = config.stiffness === undefined && config.damping === undefined &&
		config.mass === undefined;
	const stiffness = origami ? ((config.tension ?? 40) - 30) * 3.62 + 194 : config.stiffness ?? 100;
	const damping = origami ? ((config.friction ?? 7) - 8) * 3 + 25 : config.damping ?? 10;
	const { mass = 1, delay = 0, overshootClamping = false } = config;
	const restSpeed = config.restSpeedThreshold ?? 0.001;
	const restDistance = config.restDisplacementThreshold ?? 0.001;

	return drive(value, (from) => {
		// React Native と同じく、0 以下の定数は始めるときに例外にする。
		for (const [name, constant] of [["Stiffness", stiffness], ["Damping", damping], ["Mass", mass]] as const) {
			if (constant <= 0) {
				throw new Error(`${name} value must be greater than 0`);
			}
		}

		const to = target(config.toValue);
		let position = from;
		let velocity: number = config.velocity ?? 0;
		let simulated = 0;
		// 数値でない設定は、積分が終わらないので、すぐに終点にする。
		const valid = [stiffness, damping, mass, delay, velocity, restSpeed, restDistance]
			.every((n) => Number.isFinite(n));

		return {
			to,
			next: (elapsed) => {
				if (!valid) {
					return { value: to, done: true };
				}

				// 長く止まった後も、一度に進める時間を抑える。
				const goal = Math.max(elapsed - delay, 0);

				simulated = Math.max(simulated, goal - 64);

				for (; simulated < goal; simulated++) {
					velocity += ((-stiffness * (position - to) - damping * velocity) / mass) * 0.001;
					position += velocity * 0.001;
				}

				const crossed = from < to ? position > to : position < to;
				const diverged = !Number.isFinite(position) || !Number.isFinite(velocity);
				const done = diverged || overshootClamping && crossed ||
					Math.abs(velocity) <= restSpeed && Math.abs(position - to) <= restDistance;

				return { value: done ? to : position, done };
			},
		};
	});
}

function timing(value: AnimatedValue | AnimatedValueXY, config: Props): Animation {
	return each(value, config, timingValue);
}

function spring(value: AnimatedValue | AnimatedValueXY, config: Props): Animation {
	return each(value, config, springValue);
}

function delay(time: number): Animation {
	let stop: (() => void) | null = null;

	return {
		start(callback) {
			stop?.();
			// 待ち時間は動きではないので、軽減が有効でも待つ。
			stop = frames(
				(elapsed) => !Number.isFinite(time) || elapsed >= time,
				(result) => callback?.(result),
			);
		},
		stop: () => stop?.(),
		reset: () => stop?.(),
		__values: () => [],
	};
}

function parallel(animations: Animation[], config: { stopTogether?: boolean } = {}): Animation {
	let stopped = false;

	/** 全体を止める。 */
	function stop(): void {
		if (!stopped) {
			stopped = true;
			animations.forEach((animation) => animation.stop());
		}
	}

	return {
		start(callback) {
			let left = animations.length;
			let finished = true;

			stopped = false;

			if (left === 0) {
				callback?.({ finished: true });
			}

			for (const animation of animations) {
				animation.start((result) => {
					finished &&= result.finished;

					if (!result.finished && config.stopTogether !== false) {
						stop();
					}

					if (--left === 0) {
						callback?.({ finished });
					}
				});
			}
		},
		stop,
		reset: () => animations.forEach((animation) => animation.reset()),
		__values: () => animations.flatMap((animation) => animation.__values()),
	};
}

function sequence(animations: Animation[]): Animation {
	let index = 0;

	return {
		start(callback) {
			/** 終わったら次を始める。 */
			const next = (): void => {
				const animation = animations[index];

				if (!animation) {
					callback?.({ finished: true });
					return;
				}

				animation.start((result) => {
					if (result.finished) {
						index++;
						next();
					} else {
						callback?.(result);
					}
				});
			};

			index = 0;
			next();
		},
		stop: () => animations[index]?.stop(),
		reset() {
			[...animations].reverse().forEach((animation) => animation.reset());
		},
		__values: () => animations.flatMap((animation) => animation.__values()),
	};
}

function stagger(time: number, animations: Animation[]): Animation {
	return parallel(animations.map((animation, i) => sequence([delay(time * i), animation])));
}

function loop(animation: Animation, config: { iterations?: number; resetBeforeIteration?: boolean } = {}): Animation {
	const { iterations = -1, resetBeforeIteration = true } = config;
	let stopped = false;

	return {
		start(callback) {
			let done = 0;

			/** 次の回を始める。 */
			const run = (): void => {
				if (stopped || done === iterations) {
					callback?.({ finished: !stopped });
					return;
				}

				if (resetBeforeIteration) {
					animation.reset();
				}

				// 空の sequence や不正な終点は同期で完了する。再帰してスタックを使い切らない。
				let asynchronous = false;

				animation.start((result) => {
					if (!result.finished) {
						callback?.(result);
						return;
					}

					done++;

					// 軽減が有効なら、1 回分の終点で止める。
					if (!asynchronous || reduced()) {
						callback?.({ finished: !stopped });
						return;
					}

					// 待ち時間の間に部品が消えた場合は、次の回を始めない。
					const values = animation.__values();

					if (values.length && values.every((value) => value.__orphaned)) {
						callback?.({ finished: false });
						return;
					}

					run();
				});
				asynchronous = true;
			};

			stopped = false;
			run();
		},
		stop() {
			stopped = true;
			animation.stop();
		},
		reset: () => animation.reset(),
		__values: () => animation.__values(),
	};
}

/** イベントの中の値を、`mapping` の同じ位置の Animated の値に書く。 */
function event(mapping: readonly any[], config: { listener?: (...args: any[]) => void } = {}) {
	/** 形をたどって値を書く。 */
	const write = (shape: any, value: any): void => {
		if (shape instanceof AnimatedValue) {
			shape.setValue(value);
		} else if (shape instanceof AnimatedValueXY) {
			shape.setValue(value);
		} else if (shape && value) {
			Object.keys(shape).forEach((key) => write(shape[key], value[key]));
		}
	};

	return (...args: any[]): void => {
		mapping.forEach((shape, i) => write(shape, args[i]));
		config.listener?.(...args);
	};
}

/** 値の計算をする部品を作る。 */
function operation(a: AnimatedNode | number, b: AnimatedNode | number, apply: (a: number, b: number) => number) {
	const parents = [a, b].filter((item) => item instanceof AnimatedNode) as AnimatedNode[];

	return new Derived(parents, () => apply(target(a), target(b)));
}

/** 中にある Animated の値を集める。 */
function collect(value: unknown, found: AnimatedNode[]): void {
	if (value instanceof AnimatedNode) {
		found.push(value);
	} else if (Array.isArray(value)) {
		value.forEach((item) => collect(item, found));
	} else if (value && Object.getPrototypeOf(value) === Object.prototype) {
		Object.values(value).forEach((item) => collect(item, found));
	}
}

/** Animated の値を、今の数値に置き換える。 */
function resolve(value: any): any {
	if (value instanceof AnimatedNode) {
		return value.__value();
	}

	if (Array.isArray(value)) {
		return value.map(resolve);
	}

	if (value && Object.getPrototypeOf(value) === Object.prototype) {
		return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, resolve(item)]));
	}

	return value;
}

/** `style` と属性の Animated の値が変わるたびに、描き直す部品を作る。 */
function createAnimatedComponent(component: any) {
	return (props: Props): VNode => {
		const [, setVersion] = useState(0);
		const style = flattenStyle(props.style);
		const nodes: AnimatedNode[] = [];
		const given: Props = { ...props, style: style && resolve(style) };

		collect(style, nodes);

		for (const [name, value] of Object.entries(props)) {
			if (value instanceof AnimatedNode) {
				nodes.push(value);
				given[name] = value.__value();
			}
		}

		const shown = nodes.map((node) => node.__value());

		useEffect(() => {
			const update = () => setVersion((version) => version + 1);
			const detach = nodes.map((node) => node.__attach(update));

			// 描画から購読までの間の変化を拾う。
			if (nodes.some((node, i) => !Object.is(node.__value(), shown[i]))) {
				update();
			}

			return () => detach.forEach((remove) => remove());
		}, nodes);

		return jsx(component, given);
	};
}

export const Animated = {
	Value: AnimatedValue,
	ValueXY: AnimatedValueXY,
	View: createAnimatedComponent(View),
	Text: createAnimatedComponent(Text),
	Image: createAnimatedComponent(Image),
	ScrollView: createAnimatedComponent(ScrollView),
	FlatList: createAnimatedComponent(FlatList),
	createAnimatedComponent,
	timing,
	spring,
	delay,
	parallel,
	sequence,
	stagger,
	loop,
	event,
	add: (a: AnimatedNode | number, b: AnimatedNode | number) => operation(a, b, (x, y) => x + y),
	subtract: (a: AnimatedNode | number, b: AnimatedNode | number) => operation(a, b, (x, y) => x - y),
	multiply: (a: AnimatedNode | number, b: AnimatedNode | number) => operation(a, b, (x, y) => x * y),
	divide: (a: AnimatedNode | number, b: AnimatedNode | number) => operation(a, b, (x, y) => x / y),
	modulo: (a: AnimatedNode | number, m: number) => operation(a, m, (x, y) => ((x % y) + y) % y),
};

/** 描き直しをまたいで同じ値を使う。 */
export function useAnimatedValue(initial: number): AnimatedValue {
	return useState(() => new AnimatedValue(initial))[0];
}
