// 指の操作を、どの要素が受け持つかを決める。名前と順番は React Native の Responder に合わせる。
// 受け持つ要素があるあいだ、Engine はその指でスクロールを始めない。
import { nativeTouch } from "ruvo/native-event";
import type { NativeTouch } from "ruvo/native-event";

type Props = Record<string, any>;
type Target = { id: number; type: string; props: Props };
type Pointer = { type: string; pointerId: number; pointerType: string; [name: string]: any };

/** 触れている点。番号ごとに、最後の位置を持つ。 */
const touches = new Map<number, NativeTouch>();

/** いま操作を受け持つ要素の番号。 */
let current: number | null = null;

/** 押す部品は、触れた時点で自分が受け持つとみなし、外側に尋ねない。 */
function takesPress({ type, props }: Target): boolean {
	return type === "button" || type === "input" || type === "textarea" ||
		Boolean(props.onPress || props.onClick || props.onLongPress);
}

/** 受け持ちたい要素を、外側から順に(Capture)、次に内側から順に探す。 */
function wanting(phase: "Start" | "Move", path: readonly Target[], event: object): Target | null {
	const name = `on${phase}ShouldSetResponder`;

	for (let i = path.length - 1; i >= 0; i--) {
		if (path[i]!.props[`${name}Capture`]?.(event)) {
			return path[i]!;
		}
	}

	for (const target of path) {
		if (target.props[name]?.(event)) {
			return target;
		}

		if (phase === "Start" && takesPress(target)) {
			return null;
		}
	}

	return null;
}

/** 受け持つ要素を替える。いまの要素が断れば替えない。 */
function grant(next: Target, holder: Target | null, event: object): void {
	if (holder) {
		// 省略したときは、React Native と同じく譲る。
		if (holder.props.onResponderTerminationRequest?.(event) === false) {
			next.props.onResponderReject?.(event);
			return;
		}

		holder.props.onResponderTerminate?.(event);
	}

	current = next.id;
	next.props.onResponderGrant?.(event);
}

/**
 * ポインターの通知を、受け持つ要素に渡す。`path` は触れた要素から根までで、`find` は番号から
 * 今の要素を返す。受け持つ要素があれば `true` を返す。
 * 重ねた部品 (`data-ruvo-modal`) の中の操作は、その外側の要素には尋ねない。
 */
export function respond(
	event: Pointer,
	path: readonly Target[],
	find: (id: number) => Target | null,
): boolean {
	const { type, pointerId } = event;
	const edge = path.findIndex((target) => target.props["data-ruvo-modal"] === true);
	const reach = edge < 0 ? path : path.slice(0, edge + 1);

	if (type === "pointerdown") {
		if (!touches.size) {
			current = null;
		}
	} else if (!touches.has(pointerId)) {
		return false;
	}

	const ends = type === "pointerup" || type === "pointercancel";

	if (ends) {
		touches.delete(pointerId);
	} else {
		touches.set(pointerId, nativeTouch(event));
	}

	event.touches = [...touches.values()];
	let holder = current === null ? null : find(current);

	if (!ends) {
		// すでに受け持つ要素があれば、その外側だけが横取りを試せる。
		const at = holder ? reach.findIndex((target) => target.id === current) : -1;
		const asked = holder && at < 0 ? [] : reach.slice(at + 1);
		const next = wanting(type === "pointerdown" ? "Start" : "Move", asked, event);

		if (next) {
			grant(next, holder, event);
			holder = current === null ? null : find(current);
		}
	}

	if (!holder) {
		current = null;
		return false;
	}

	const { props } = holder;

	if (type === "pointerdown") {
		props.onResponderStart?.(event);
	} else if (type === "pointermove") {
		props.onResponderMove?.(event);
	} else if (type === "pointercancel") {
		current = null;
		props.onResponderTerminate?.(event);
	} else {
		props.onResponderEnd?.(event);

		if (!touches.size) {
			current = null;
			props.onResponderRelease?.(event);
		}
	}

	return true;
}
