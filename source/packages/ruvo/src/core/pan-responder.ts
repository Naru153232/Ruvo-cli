// 指の移動量と速さを数えながら、操作を受け持つ。名前と値は React Native の PanResponder に合わせる。
import type { PointerEvent, ResponderProps } from "ruvo/jsx-runtime";
import { nativeTouch } from "ruvo/native-event";
import type { NativeTouch } from "ruvo/native-event";

/** 操作の始まりから今までの動き。長さは px、速さは px/ミリ秒。 */
export type PanResponderGestureState = {
	/** 操作ごとの番号。指が残っている間は変わらない。 */
	stateID: number;
	/** 最後に動いた位置。画面の左上から数える。 */
	moveX: number;
	moveY: number;
	/** 受け持ち始めた位置。 */
	x0: number;
	y0: number;
	/** 受け持ち始めてから動いた量。 */
	dx: number;
	dy: number;
	/** 今の速さ。 */
	vx: number;
	vy: number;
	/** 触れている指の数。 */
	numberActiveTouches: number;
};

type Listener<Result> = (event: PointerEvent, gestureState: PanResponderGestureState) => Result;

/** どれも省略できる。受け持つには `...ShouldSetPanResponder` のどれかで `true` を返す。 */
export type PanResponderCallbacks = {
	onStartShouldSetPanResponder?: Listener<boolean>;
	onStartShouldSetPanResponderCapture?: Listener<boolean>;
	onMoveShouldSetPanResponder?: Listener<boolean>;
	onMoveShouldSetPanResponderCapture?: Listener<boolean>;
	/** 受け持ち始めた。 */
	onPanResponderGrant?: Listener<void>;
	/** ほかの要素が譲らず、受け持てなかった。 */
	onPanResponderReject?: Listener<void>;
	/** 指が触れた。 */
	onPanResponderStart?: Listener<void>;
	onPanResponderMove?: Listener<void>;
	/** 指が1本離れた。 */
	onPanResponderEnd?: Listener<void>;
	/** すべての指が離れて、操作が終わった。 */
	onPanResponderRelease?: Listener<void>;
	/** ほかの要素か OS に取られて、操作が終わった。 */
	onPanResponderTerminate?: Listener<void>;
	/** ほかの要素に譲るか。省略すると譲る。 */
	onPanResponderTerminationRequest?: Listener<boolean>;
};

export type PanResponderInstance = {
	/** `<View {...responder.panHandlers}>` のように渡す。 */
	panHandlers: ResponderProps;
};

/** 指が最後に動いてからこの時間(ミリ秒)が過ぎて離れたら、弾いていないとみなす。 */
const REST = 100;

/** 触れている指の中心と、その時刻。 */
type Center = { x: number; y: number; time: number; ids: string };

/** 触れている指の中心を求める。最後の指が離れた通知では、離れた位置を使う。 */
function centerOf(event: PointerEvent): Center {
	const active = (event as { touches?: NativeTouch[] }).touches ?? [];
	const now = nativeTouch(event);
	const touches = active.length ? active : [now];
	const sum = (read: (touch: NativeTouch) => number) =>
		touches.reduce((total, touch) => total + read(touch), 0) / touches.length;

	return {
		x: sum((touch) => touch.pageX),
		y: sum((touch) => touch.pageY),
		time: now.timestamp,
		ids: touches.map((touch) => touch.identifier).join(),
	};
}

/** 今の操作の動きを数え、受け持ちの通知に添えて渡す。 */
function create(config: PanResponderCallbacks): PanResponderInstance {
	const gesture: PanResponderGestureState = {
		stateID: Math.random(),
		moveX: 0,
		moveY: 0,
		x0: 0,
		y0: 0,
		dx: 0,
		dy: 0,
		vx: 0,
		vy: 0,
		numberActiveTouches: 0,
	};
	let last: Center | null = null;
	/** 最後に動いた時刻。 */
	let moved = 0;

	/** 数え直す。 */
	function restart(): void {
		Object.assign(gesture, { x0: 0, y0: 0, dx: 0, dy: 0, vx: 0, vy: 0, moveX: 0, moveY: 0 });
	}

	/** 指の数と、前の通知からの動きを足す。指が増減したときの中心のずれは、動きに数えない。 */
	function track(event: PointerEvent): void {
		const center = centerOf(event);

		gesture.numberActiveTouches = (event as { touches?: unknown[] }).touches?.length ?? 0;

		if (last && last.ids === center.ids) {
			const time = center.time - last.time;
			const [x, y] = [center.x - last.x, center.y - last.y];

			// 同じ動きを、`Capture` と通常の両方で受け取ることがある。
			if (!x && !y && !time) {
				return;
			}

			gesture.dx += x;
			gesture.dy += y;

			// 離した通知では、弾いた速さをアプリが使えるように残す。指を止めてから離したら 0 にする。
			if (event.type === "pointermove") {
				if (time > 0) {
					gesture.vx = x / time;
					gesture.vy = y / time;
				}
			} else if (center.time - moved > REST) {
				gesture.vx = 0;
				gesture.vy = 0;
			}
		}

		if (event.type === "pointermove") {
			gesture.moveX = center.x;
			gesture.moveY = center.y;
			moved = center.time;
		}

		last = center;
	}

	/** 動きを数えてから、アプリの関数を呼ぶ。 */
	function tell<Result>(listener: Listener<Result> | undefined, event: PointerEvent): Result | undefined {
		track(event);
		return listener?.(event, gesture);
	}

	/** 操作の終わりを伝えて、数え直す。 */
	function finish(listener: Listener<void> | undefined, event: PointerEvent): void {
		listener?.(event, gesture);
		restart();
		last = null;
	}

	return {
		panHandlers: {
			onStartShouldSetResponderCapture(event) {
				// 1本目の指から、新しい操作とみなす。
				if (((event as { touches?: unknown[] }).touches?.length ?? 1) <= 1) {
					restart();
					last = null;
					gesture.stateID = Math.random();
				}

				return tell(config.onStartShouldSetPanResponderCapture, event) === true;
			},
			onStartShouldSetResponder: (event) =>
				tell(config.onStartShouldSetPanResponder, event) === true,
			onMoveShouldSetResponderCapture: (event) =>
				tell(config.onMoveShouldSetPanResponderCapture, event) === true,
			onMoveShouldSetResponder: (event) =>
				tell(config.onMoveShouldSetPanResponder, event) === true,
			onResponderGrant(event) {
				const { x, y } = centerOf(event);

				Object.assign(gesture, { x0: x, y0: y, dx: 0, dy: 0 });
				config.onPanResponderGrant?.(event, gesture);
			},
			onResponderReject: (event) => config.onPanResponderReject?.(event, gesture),
			onResponderStart: (event) => void tell(config.onPanResponderStart, event),
			onResponderMove: (event) => void tell(config.onPanResponderMove, event),
			onResponderEnd: (event) => void tell(config.onPanResponderEnd, event),
			onResponderRelease: (event) => finish(config.onPanResponderRelease, event),
			onResponderTerminate: (event) => finish(config.onPanResponderTerminate, event),
			onResponderTerminationRequest: (event) =>
				config.onPanResponderTerminationRequest?.(event, gesture) ?? true,
		},
	};
}

/** 指の操作を数える。`useRef` か `useMemo` で一度だけ作る。 */
export const PanResponder = { create };
