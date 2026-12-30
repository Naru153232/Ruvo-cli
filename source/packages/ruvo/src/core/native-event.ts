// React Native と同じ `event.nativeEvent` の形。Ruvo のイベントは値を直接持つので、
// 読んだときだけ、React Native の名前を足した形を作る。

type Payload = Record<string, any>;

/** 触れている点。位置の名前は React Native に合わせる。 */
export type NativeTouch = {
	identifier: number;
	/** 要素の左上からの位置。 */
	locationX: number;
	locationY: number;
	/** 画面の左上からの位置。 */
	pageX: number;
	pageY: number;
	/** ペンの筆圧。0 から 1。 */
	force: number;
	timestamp: number;
};

/** ポインターの通知を、React Native の名前にする。 */
export function nativeTouch(event: Payload): NativeTouch {
	return {
		identifier: event.pointerId ?? 0,
		locationX: event.offsetX ?? event.x,
		locationY: event.offsetY ?? event.y,
		pageX: event.x,
		pageY: event.y,
		force: event.pressure ?? 0,
		timestamp: event.timestamp ?? Date.now(),
	};
}

/** 種類ごとの、React Native の名前を足す関数。ほかの種類は値をそのまま見せる。 */
const SHAPES: Record<string, (event: Payload) => Payload> = {
	layout: ({ x, y, width, height }) => ({ layout: { x, y, width, height } }),
	scroll: ({ left, top }) => ({ contentOffset: { x: left, y: top } }),
};

/** `event.nativeEvent` の値を作る。 */
export function nativeEvent(type: string, event: Payload): Payload {
	const values: Payload = {};

	// `nativeEvent` 自身は読むたびに作るので、写さない。
	for (const name of Object.keys(event)) {
		if (name !== "nativeEvent" && typeof event[name] !== "function") {
			values[name] = event[name];
		}
	}

	const isPoint = typeof event.x === "number" && type !== "layout";

	const points = isPoint
		? { touches: [], changedTouches: [nativeTouch(event)], ...nativeTouch(event) }
		: {};

	// 入力欄の値は、React Native の `nativeEvent.text` でも読める。
	const text = typeof event.value === "string" ? { text: event.value } : {};

	return { ...points, ...values, ...text, ...SHAPES[type]?.(event) };
}
