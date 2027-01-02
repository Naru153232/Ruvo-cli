// 動画の部品。再生は音声と同じ仕組みを使い、画面には OS の表示を要素の位置に重ねる。
import { jsx } from "ruvo/jsx-runtime";
import type { Component, ElementProps } from "ruvo/jsx-runtime";
import { openMedia, supportsMedia } from "ruvo/media";
import type { MediaChange, MediaPlayer, OpenedMedia } from "ruvo/media";
import type { DeviceError } from "ruvo/operation";
import { styleText } from "ruvo/props";
import { publish, useEffect, useState } from "ruvo/state";

export type { MediaPlayer, MediaStatus } from "ruvo/media";

export type VideoProps = Omit<ElementProps["view"], "children"> & {
	/** import した動画ファイル（mp4）か、https の URL。変えると開き直す。 */
	src: string;
	/** 準備ができたら再生する。音を出す動画は、ブラウザが利用者の操作まで断ることがある。 */
	autoPlay?: boolean;
	loop?: boolean;
	muted?: boolean;
	/** true で止め、false で再生する。指定すると `autoPlay` より優先する。 */
	paused?: boolean;
	/** 0 から 1 の音量。省略すると 1。 */
	volume?: number;
	/** 再生の速さ。0.5 から 2。省略すると 1。 */
	rate?: number;
	/** OS の再生操作を重ねる。今は Web だけが対応する。 */
	controls?: boolean;
	/** 枠と縦横比が違うときの合わせ方。省略すると `"contain"`。 */
	fit?: "contain" | "cover" | "fill";
	/** React Native の書き方。`fit` があれば `fit` が勝つ。 */
	resizeMode?: "contain" | "cover" | "stretch";
	/** 開き始めるときに呼ぶ。 */
	onLoadStart?: () => void;
	/** 準備ができたら、長さ(秒)と大きさを受け取る。 */
	onLoad?: (event: { duration: number | null; width: number; height: number }) => void;
	/** 再生の位置が変わるたびに、毎秒 4 回ほど呼ぶ。 */
	onProgress?: (event: { position: number; duration: number | null }) => void;
	/** 再生の操作に使う。開き直すたびに新しいものが届く。 */
	onReady?: (player: MediaPlayer) => void;
	onPlay?: () => void;
	onPause?: () => void;
	onEnded?: () => void;
	onError?: (error: DeviceError) => void;
};

/** 変化に応じて呼ぶ属性。 */
type Handlers = Pick<VideoProps, "onPlay" | "onPause" | "onEnded" | "onError" | "onLoad" | "onProgress">;

/** 開いた動画に変化を伝える。 */
function notify(opened: OpenedMedia, handlers: Handlers, change: MediaChange): void {
	const error = opened.player.error;

	switch (change) {
		case "ready":
			handlers.onLoad?.({ duration: opened.player.duration, ...opened.size() });
			break;
		case "time":
			handlers.onProgress?.({ position: opened.player.position, duration: opened.player.duration });
			break;
		case "playing":
			handlers.onPlay?.();
			break;
		case "paused":
			handlers.onPause?.();
			break;
		case "ended":
			handlers.onEnded?.();
			break;
		case "blocked":
		case "failed":
			if (error) {
				handlers.onError?.(error);
			}

			break;
	}
}

/** この環境で動画を再生できるか。 */
export function isVideoAvailable(): boolean {
	return supportsMedia("video");
}

/**
 * 動画を再生する。大きさは CSS で決め、省略すると幅いっぱいで、縦横比は動画に合わせる。
 * OS の表示を描画面の上に重ねるので、手前の固定の要素（Modal など）と重なる間は隠れる。
 */
export const Video: Component<VideoProps> = (props) => {
	const {
		src,
		autoPlay,
		loop,
		muted,
		paused,
		volume,
		rate,
		controls,
		fit,
		resizeMode,
		onLoadStart,
		onLoad,
		onProgress,
		onReady,
		onPlay,
		onPause,
		onEnded,
		onError,
		style,
		...rest
	} = props;
	const [box] = useState(() => ({ opened: null as OpenedMedia | null, handlers: {} as Handlers, paused: undefined as boolean | undefined }));
	const [, redraw] = useState(0);

	publish(() => { box.handlers = { onPlay, onPause, onEnded, onError, onLoad, onProgress }; });
	useEffect(() => {
		onLoadStart?.();
		const opened = openMedia("video", src, { loop, muted, volume, rate });
		let stop: (() => void) | undefined;

		/** 初期化に失敗しても、この再生と購読だけを閉じる。 */
		function close(): void {
			if (box.opened === opened) {
				box.opened = null;
			}

			stop?.();
			opened.player.dispose();
		}

		try {
			stop = opened.listen((change) => notify(opened, box.handlers, change));
			box.opened = opened;
			box.paused = paused;
			redraw((count) => count + 1);

			if (opened.player.error) {
				box.handlers.onError?.(opened.player.error);
			} else if (paused === false || (autoPlay && paused !== true)) {
				opened.player.play();
			}

			onReady?.(opened.player);
			return close;
		} catch (error) {
			close();
			throw error;
		}
	}, [src]);
	useEffect(() => {
		const player = box.opened?.player;

		if (player && player.loop !== (loop === true)) {
			player.loop = loop === true;
		}

		if (player && player.muted !== (muted === true)) {
			player.muted = muted === true;
		}

		// 範囲の外の値は丸められるので、同じ丸め方で比べる。
		const loud = Math.min(1, Math.max(0, volume ?? 1));
		const speed = Math.min(2, Math.max(0.5, rate ?? 1));

		if (player && player.volume !== loud) {
			player.volume = loud;
		}

		if (player && player.rate !== speed) {
			player.rate = speed;
		}
	}, [loop, muted, volume, rate]);
	useEffect(() => {
		// 開いた直後は上で再生を決めたので、値が変わったときだけ指示する。
		if (paused === box.paused) {
			return;
		}

		box.paused = paused;

		if (paused === true) {
			box.opened?.player.pause();
		} else if (paused === false) {
			box.opened?.player.play();
		}
	}, [paused]);

	// 描画の後に開くので、最初の描画では番号がない。開いたら描き直し、以後は状態の変化で描き直す。
	const opened = box.opened;
	const size = opened?.size() ?? { width: 0, height: 0 };
	const ratio = size.width > 0 && size.height > 0 ? `aspect-ratio: ${size.width} / ${size.height}` : "";
	const merged = [ratio, styleText(style)].filter(Boolean).join("; ");

	if (opened) {
		// 状態を読み、準備と再生の変化で描き直す。
		void opened.player.status;
	}

	return jsx("video", {
		role: rest["aria-label"] === undefined ? undefined : "img",
		...rest,
		style: merged || undefined,
		player: opened?.id ?? 0,
		fit: fit ?? (resizeMode === "stretch" ? "fill" : resizeMode) ?? "contain",
		controls: controls === true,
	});
};
