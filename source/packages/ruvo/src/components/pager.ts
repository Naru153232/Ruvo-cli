// 横に払ってめくるページ。今のページはアプリが持ち、払った結果だけを知らせる。
import { PageControl } from "ruvo/choice-controls";
import { jsx, withParts } from "ruvo/jsx-runtime";
import type {
	Child, Component, ElementHandle, ElementProps, LayoutEvent, Parts, ScrollEvent,
} from "ruvo/jsx-runtime";
import { ScrollView } from "ruvo/layout";
import { useEffect, useRef, useState } from "ruvo/state";

export type PagerProps = ElementProps["view"] & Parts<"pages" | "page"> & {
	/** 今のページ。0 から数える。 */
	index: number;
	/** 利用者がめくったページを受け取る。 */
	onChange?: (index: number) => void;
	/** 下にページの点を出す。 */
	indicator?: boolean;
	/** 今のページの点の色。 */
	indicatorColor?: string;
	/** `false` で、指ではめくれなくする。 */
	swipeEnabled?: boolean;
};

/** 子の一つずつを、枠と同じ幅のページにする。 */
export const Pager: Component<PagerProps> = (props) => {
	const {
		index, onChange, indicator, indicatorColor, swipeEnabled = true, children, class: given,
		className, ...rest
	} = props;
	const pages = ([children] as Child[])
		.flat(Infinity as 1)
		.filter((child) => child !== null && child !== undefined && typeof child !== "boolean");
	// 幅は送り先の計算にだけ使う。計測のたびに全ページを評価し直さない。
	const width = useRef(0);
	/** めくったことを知らせた回数。親が `index` を変えなかったときに、元へ戻すために描き直す。 */
	const [reports, setReports] = useState(0);
	const scroller = useRef<ElementHandle | null>(null);
	/** 最後に見せたページ。自分で動かした分を、もう一度動かさない。 */
	const seen = useRef(-1);
	const count = useRef(pages.length);
	/** 枠の今の横の位置。 */
	const offset = useRef(0);
	/** 指で動かしている間は `held`、離した後は `released`。自分で動かすと `none`。 */
	const finger = useRef<"none" | "held" | "released">("none");

	/** 初回と幅の変更時には、動きを付けずに今のページを表示する。 */
	const position = (): void => {
		if (width.current <= 0 || seen.current === index) {
			return;
		}

		const x = index * width.current;

		scroller.current?.scrollTo({ x, animated: seen.current >= 0 });
		offset.current = x;
		seen.current = index;
		finger.current = "none";
	};

	useEffect(() => {
		// 今のページがなかった間は、枠が手前で止まっている。増減したら置き直す。
		if (count.current !== pages.length) {
			if (index >= Math.min(count.current, pages.length)) {
				seen.current = -1;
			}

			count.current = pages.length;
			finger.current = "none";
		}

		position();
	}, [index, pages.length, reports]);

	/** 指で動かした後、ページの境目で止まったら知らせる。 */
	const arrive = (left: number): void => {
		offset.current = left;

		const size = width.current;
		const at = Math.round(left / size);

		// 離した位置ではまだ吸着の途中なので、境目に着くまで待つ。
		if (finger.current !== "released" || size <= 0 || at < 0 || at >= pages.length
			|| Math.abs(left - at * size) > 1 || at === seen.current) {
			return;
		}

		seen.current = at;
		onChange?.(at);
		setReports((value) => value + 1);
	};

	const hold = (): void => {
		finger.current = "held";
	};
	const release = (event: ScrollEvent): void => {
		finger.current = "released";
		arrive(event.left);
	};
	/** ページの中のドラッグの通知は、枠の位置として扱わない。 */
	const keep = (handle: () => void) => (event: ScrollEvent): void => {
		event.stopPropagation();
		handle();
	};
	// 中の横スクロールが端まで来ると、指の操作の通知は中の要素に届くまま、枠が動く。
	const inner = {
		onScrollBeginDrag: keep(hold),
		onScrollEndDrag: keep(() => {
			finger.current = "released";
			arrive(offset.current);
		}),
	};

	return jsx("view", {
		...rest,
		class: ["ruvo-pager", className ?? given].filter(Boolean).join(" "),
		children: [
			jsx(ScrollView, {
				ref: scroller,
				class: "ruvo-pager-pages",
				horizontal: true,
				pagingEnabled: true,
				disableIntervalMomentum: true,
				scrollEnabled: swipeEnabled,
				showsHorizontalScrollIndicator: false,
				onLayout: (event: LayoutEvent) => {
					// 幅が変わったら、同じページの新しい位置へ動かし直す。
					if (event.width !== width.current) {
						seen.current = -1;
						width.current = event.width;
						position();
					}
				},
				onScroll: (event: ScrollEvent) => arrive(event.left),
				onScrollBeginDrag: hold,
				onScrollEndDrag: release,
				children: pages.map((page, at) => jsx("view", {
					...inner,
					class: "ruvo-page",
					style: { width: "100%" },
					// 見えていないページは読み上げない。
					"aria-hidden": at !== index,
					children: page,
				}, at)),
			}),
			indicator
				? jsx(PageControl, { count: pages.length, index, onChange, color: indicatorColor })
				: null,
		],
	});
};

withParts(Pager, { pages: "ruvo-pager-pages", page: "ruvo-page" });
