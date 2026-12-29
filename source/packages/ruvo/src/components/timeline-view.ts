// 一定の間隔で中身を描き直す(TimelineView)。画面の外へ出たときと背景にある間は止める。
import { getViewport } from "ruvo/app";
import { AppState } from "ruvo/environment";
import { jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementHandle, ElementProps } from "ruvo/jsx-runtime";
import { useEffect, useRef, useState } from "ruvo/state";
import { clock } from "ruvo/timer";

export type TimelineViewProps = Omit<ElementProps["view"], "children"> & {
	/** 描き直す間隔(ミリ秒)。16 より短くはしない。 */
	interval: number;
	/** 止める。 */
	paused?: boolean;
	/** 今の日時を受け取って中身を作る。 */
	children: (date: Date) => Child;
};

/** `interval` ごとに `children(new Date())` を描く。 */
export const TimelineView: Component<TimelineViewProps> = (props) => {
	const { interval, paused, children, class: given, className, ref, ...rest } = props;
	const [date, setDate] = useState(() => new Date());
	const [active, setActive] = useState(() => AppState.current === "active");
	const element = useRef<ElementHandle | null>(null);

	useEffect(() => AppState.subscribe((status) => setActive(status === "active")), []);

	useEffect(() => {
		if (paused || !active) {
			return;
		}

		const every = Number.isFinite(interval) ? Math.max(interval, 16) : 1000;
		let timer = 0;
		let stopped = false;

		/** 画面の中にあれば描き直す。大きさがまだない間も描き直す。 */
		const update = (): void => element.current?.measureInWindow((x, y, width, height) => {
			const screen = getViewport();
			const outside = width > 0 && height > 0
				&& (x + width < 0 || y + height < 0 || x > screen.width || y > screen.height);

			if (!outside && !stopped) {
				setDate(new Date());
			}
		});

		/** 次の区切りの時刻まで待つ。 */
		const schedule = (): void => {
			timer = clock.setTimeout(() => {
				update();
				schedule();
			}, every - (Date.now() % every));
		};

		setDate(new Date());
		schedule();

		return () => {
			stopped = true;
			clock.clearTimeout(timer);
		};
	}, [interval, paused, active]);

	const [attach] = useState(() => ({ ref }));

	attach.ref = ref;

	return jsx("view", {
		...rest,
		ref: (handle: ElementHandle | null) => {
			element.current = handle;

			if (typeof attach.ref === "function") {
				attach.ref(handle);
			} else if (attach.ref) {
				attach.ref.current = handle;
			}
		},
		class: ["ruvo-timeline", className ?? given].filter(Boolean).join(" "),
		children: children(date),
	});
};
