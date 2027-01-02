// 起点に重ならない領域を求め、ドロップダウンを画面に収まる側に置く。
import type { ElementHandle, ElementRef } from "ruvo/jsx-runtime";
import type { Viewport } from "ruvo/runtime";
import { useLayoutEffect, useRef } from "ruvo/state";

export type MenuPlacement = "auto" | "top" | "bottom" | "left" | "right";
type Side = Exclude<MenuPlacement, "auto">;
type Box = { x: number; y: number; width: number; height: number };
type Space = Record<Side, number>;
export type AnchorViewport = Pick<Viewport, "width" | "height" | "safeArea" | "keyboardHeight">;

/** ボタンとの間隔と画面の端の余白。 */
export const GAP = 8;
/** default.css の .ruvo-menu-panel に合わせる。 */
const MIN_WIDTH = 160;
const MAX_WIDTH = 280;

/** 向きを指定したときは少なくとも一行を見せられる限り守る。入らなければ反対側も試す。 */
function choose(
	room: Space, placement: MenuPlacement, rows: number, title: boolean,
): Side {
	const first = 10 + (title ? 32 : 0) + 44;
	const full = first + Math.max(rows - 1, 0) * 44;
	const vertical = room.bottom >= Math.min(room.top, full) ? "bottom" : "top";
	const sideways = room.right >= room.left ? "right" : "left";

	if (placement === "left" || placement === "right") {
		if (room[placement] >= MIN_WIDTH) {
			return placement;
		}

		if (room[sideways] >= MIN_WIDTH) {
			return sideways;
		}
	} else if (placement !== "auto" && room[placement] >= first) {
		return placement;
	}

	if (room[vertical] < first && (room[sideways] >= MIN_WIDTH || !room[vertical])) {
		return sideways;
	}

	return vertical;
}

/** ボタンの近い端をそろえる。足りないときだけ、必要な寸法を確保するためにずらす。 */
function span(start: number, end: number, near: number, far: number, size: number): number {
	const preferred = start + end > near + far ? end - near : far - start;

	return Math.min(far - near, Math.max(size, preferred));
}

/** 起点と画面の間で使える領域。キーボードと下の安全領域は重ねて引かない。 */
export function anchorBounds(box: Box, viewport: AnchorViewport) {
	const { width, height, safeArea, keyboardHeight } = viewport;
	const left = safeArea.left + GAP;
	const right = Math.max(left, width - safeArea.right - GAP);
	const top = safeArea.top + GAP;
	const bottom = Math.max(top, height - Math.max(safeArea.bottom, keyboardHeight) - GAP);
	const x = box.x + box.width;
	const y = box.y + box.height;
	const room = {
		top: Math.max(0, Math.min(box.y - GAP, bottom) - top),
		bottom: Math.max(0, bottom - Math.max(y + GAP, top)),
		left: Math.max(0, Math.min(box.x - GAP, right) - left),
		right: Math.max(0, right - Math.max(x + GAP, left)),
	};

	return { left, right, top, bottom, x, y, room };
}

/** 配置後に行が折り返しても、指定した側の空きまででスクロールする。 */
export function dropdown(
	box: Box, viewport: AnchorViewport,
	rows: number, title: boolean, placement: MenuPlacement = "auto", maxWidth = MAX_WIDTH,
): Record<string, string> {
	const { width, height } = viewport;
	const { left, right, top, bottom, x, y, room } = anchorBounds(box, viewport);
	const side = choose(room, placement, rows, title);
	const vertical = side === "bottom" || side === "top";
	const across = vertical
		? span(box.x, x, left, right, MIN_WIDTH)
		: room[side] || right - left;
	const down = vertical
		? room[side]
		: span(box.y, y, top, bottom, rows * 44 + (title ? 32 : 0) + 10);
	const panel = Math.min(maxWidth, across);
	const fromRight = vertical ? box.x + x > left + right : side === "left";
	const fromBottom = vertical ? side === "top" : box.y + y > top + bottom;

	return {
		[fromRight ? "right" : "left"]: `${fromRight ? width - left - across : right - across}px`,
		[fromBottom ? "bottom" : "top"]: `${fromBottom ? height - top - down : bottom - down}px`,
		"min-width": `${Math.min(MIN_WIDTH, panel)}px`,
		"max-width": `${panel}px`,
		"max-height": `${down}px`,
	};
}

type Measurement = (x: number, y: number, width: number, height: number) => void;

/** アプリにも参照を渡しつつ、最後の測定だけを採用する。取り外した要素への遅い応答は捨てる。 */
export function useAnchor(ref?: ElementRef) {
	const anchor = useRef<ElementHandle | null>(null);
	const outer = useRef(ref);
	const revision = useRef(0);

	outer.current = ref;

	const attach = useRef((element: ElementHandle | null): void => {
		if (element !== anchor.current) {
			revision.current++;
			anchor.current = element;
		}

		const given = outer.current;

		if (typeof given === "function") {
			given(element);
		} else if (given) {
			given.current = element;
		}
	}).current;

	const cancel = useRef((): void => {
		revision.current++;
	}).current;

	useLayoutEffect(() => cancel, []);

	const measure = useRef((accept: Measurement): void => {
		const ticket = ++revision.current;
		anchor.current?.measureInWindow((x, y, w, h) => {
			if (ticket === revision.current && anchor.current) {
				accept(x, y, w, h);
			}
		});
	}).current;

	return { anchor, attach, measure, cancel };
}
