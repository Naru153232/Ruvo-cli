// 音声と動画が共有する再生。ホストへの指示と、届いた変化を状態として読めるようにする。
import { DeviceError, host } from "ruvo/operation";
import type { DeviceErrorCode } from "ruvo/operation";
import { invalidate, read } from "ruvo/reactive";
import type { Source } from "ruvo/reactive";
import { batch, runtime, schedule } from "ruvo/runtime";

export type MediaKind = "audio" | "video";

/** 再生の状態。`loading` は準備中、`failed` は開けなかったか途中で読めなくなったことを表す。 */
export type MediaStatus = "loading" | "paused" | "playing" | "ended" | "failed";

export type MediaOptions = {
	/** 最後まで再生したら先頭に戻って続ける。省略すると `false`。 */
	loop?: boolean;
	/** 0 から 1 の音量。省略すると 1。iPhone と iPad のブラウザでは、端末の音量だけが効く。 */
	volume?: number;
	/** 音を出さない。省略すると `false`。 */
	muted?: boolean;
	/** 再生の速さ。0.5 から 2。省略すると 1。 */
	rate?: number;
};

/** 開いている一つの再生。値はどれも状態なので、画面で読むと変わったときに描き直す。 */
export type MediaPlayer = {
	readonly status: MediaStatus;
	/** 今の位置の秒数。再生中は毎秒 4 回ほど変わる。 */
	readonly position: number;
	/** 全体の秒数。準備中と、配信のように終わりのないものでは `null`。 */
	readonly duration: number | null;
	/** 失敗か、OS やブラウザに再生を断られた理由。次の `play()` で消える。 */
	readonly error: DeviceError | null;
	loop: boolean;
	volume: number;
	muted: boolean;
	/** 再生の速さ。0.5 から 2。 */
	rate: number;
	/** 再生する。最後まで再生した後なら先頭から始める。準備中なら、できしだい始める。 */
	play(): void;
	/** 今の位置で止める。 */
	pause(): void;
	/** 先頭からの秒数へ移る。 */
	seek(seconds: number): void;
	/** 止めて資源を手放す。以後の操作は無視する。 */
	dispose(): void;
};

/** 動画の表示が使う、画面に出さない情報。 */
export type OpenedMedia = {
	player: MediaPlayer;
	/** 開けなかったら 0。 */
	id: number;
	/** 動画の縦横の画素数。準備中と音声では 0。 */
	size(): { width: number; height: number };
	/** 再生の始まり、停止、終わり、失敗を受け取る。戻り値で受け取りをやめる。 */
	listen(handler: (change: MediaChange) => void): () => void;
};

/** `listen` に届く変化。`ready` は準備の完了、`time` は位置の変化、`blocked` は OS かブラウザが再生を始めさせなかったこと。 */
export type MediaChange = "ready" | "time" | "playing" | "paused" | "ended" | "blocked" | "failed";

type Payload = { id: number; type: string; [name: string]: unknown };

/** 描画と計算値から追える値。部品の中で作っても、フックの順番に影響しない。 */
type Cell<T> = { get(): T; peek(): T; set(next: T): void };

/** 開いている再生が、自分への通知を受け取る関数。 */
const receivers = new Map<number, (payload: Payload) => void>();

/** 値を一つ持つ。変わったときだけ、読んでいる画面を描き直す。 */
function cell<T>(initial: T): Cell<T> {
	const source: Source = { version: 0, listeners: new Set() };
	let value = initial;

	return {
		/** 依存として記録して読む。 */
		get() {
			read(source);
			return value;
		},
		/** 記録せずに読む。 */
		peek: () => value,
		/** 同じ値なら何もしない。 */
		set(next) {
			if (Object.is(next, value)) {
				return;
			}

			value = next;
			batch(() => {
				if (invalidate(source)) {
					schedule();
				}
			});
		},
	};
}

/** 有限の数だけを受け付ける。 */
function finite(value: unknown): number {
	if (typeof value !== "number" || !Number.isFinite(value)) {
		throw new DeviceError("invalid");
	}

	return value;
}

/** 音量を範囲に収める。 */
function level(value: unknown): number {
	return Math.min(1, Math.max(0, finite(value)));
}

/** 速さを、どのホストでも使える範囲に収める。 */
function speed(value: unknown): number {
	return Math.min(2, Math.max(0.5, finite(value)));
}

/** 閉じた後に届いた通知は捨てる。 */
function receive(payload: Payload): void {
	const receiver = receivers.get(payload.id);

	if (receiver) {
		batch(() => receiver(payload));
	}
}

/** ホストがその種類を再生できるかを調べる。何も開かない。 */
export function supportsMedia(kind: MediaKind): boolean {
	return host()?.hostInfo?.[kind] === true;
}

/**
 * 音声か動画を開いて準備を始める。開けないときも例外にせず、`status` と `error` で伝える。
 * 引数の型が違うときだけ `DeviceError` を投げる。
 */
export function openMedia(kind: MediaKind, src: string, options: MediaOptions = {}): OpenedMedia {
	const engine = host();
	const status = cell<MediaStatus>("loading");
	const position = cell(0);
	const duration = cell<number | null>(null);
	const error = cell<DeviceError | null>(null);
	const size = cell({ width: 0, height: 0 });
	const loop = cell(options.loop === true);
	const muted = cell(options.muted === true);
	const volume = cell(level(options.volume ?? 1));
	const rate = cell(speed(options.rate ?? 1));
	const listeners = new Set<(change: MediaChange) => void>();
	/** アプリが再生を望んでいるか。準備が終わったときの状態を決める。 */
	let wanted = false;
	let id = 0;

	if (typeof src !== "string") {
		throw new DeviceError("invalid");
	}

	/** 開いている間だけホストに指示する。 */
	function send(...command: unknown[]): void {
		if (id !== 0 && receivers.has(id)) {
			engine?.commit([["media", id, ...command]]);
		}
	}

	/** これ以上使えないことを伝える。 */
	function fail(code: DeviceErrorCode): void {
		receivers.delete(id);
		wanted = false;
		error.set(new DeviceError(code));
		status.set("failed");
	}

	/** 変化の受け取りを始める。 */
	function listen(handler: (change: MediaChange) => void): () => void {
		listeners.add(handler);
		return () => {
			listeners.delete(handler);
		};
	}

	/** ホストからの通知を状態に直す。 */
	function update(payload: Payload): void {
		switch (payload.type) {
			case "ready":
				duration.set(typeof payload.duration === "number" ? payload.duration : null);
				size.set({ width: Number(payload.width) || 0, height: Number(payload.height) || 0 });

				if (status.peek() === "loading") {
					status.set(wanted ? "playing" : "paused");
				}

				break;
			case "playing":
				wanted = true;
				error.set(null);
				status.set("playing");
				break;
			case "paused":
				wanted = false;

				if (status.peek() === "playing") {
					status.set("paused");
				}

				break;
			case "time":
				position.set(Number(payload.time) || 0);
				break;
			case "ended":
				wanted = false;
				position.set(duration.peek() ?? position.peek());
				status.set("ended");
				break;
			case "blocked":
				wanted = false;
				error.set(new DeviceError("denied"));

				if (status.peek() === "playing") {
					status.set("paused");
				}

				break;
			case "failed":
				fail(payload.error as DeviceErrorCode);
				break;
		}

		for (const handler of [...listeners]) {
			handler(payload.type as MediaChange);
		}
	}

	const player: MediaPlayer = {
		get status() {
			return status.get();
		},
		get position() {
			return position.get();
		},
		get duration() {
			return duration.get();
		},
		get error() {
			return error.get();
		},
		get loop() {
			return loop.get();
		},
		set loop(next) {
			loop.set(next === true);
			send("loop", loop.peek());
		},
		get volume() {
			return volume.get();
		},
		set volume(next) {
			volume.set(level(next));
			send("volume", volume.peek());
		},
		get muted() {
			return muted.get();
		},
		set muted(next) {
			muted.set(next === true);
			send("muted", muted.peek());
		},
		get rate() {
			return rate.get();
		},
		set rate(next) {
			rate.set(speed(next));
			send("rate", rate.peek());
		},
		/** 押した直後に表示を変えるため、ホストの通知を待たない。断られたら通知で戻す。 */
		play() {
			if (!receivers.has(id)) {
				return;
			}

			batch(() => {
				wanted = true;
				error.set(null);

				if (status.peek() === "ended") {
					position.set(0);
				}

				if (status.peek() !== "loading") {
					status.set("playing");
				}
			});
			send("play");
		},
		pause() {
			wanted = false;

			if (status.peek() === "playing") {
				status.set("paused");
			}

			send("pause");
		},
		seek(seconds) {
			const target = Math.min(Math.max(0, finite(seconds)), duration.peek() ?? Infinity);

			if (!receivers.has(id)) {
				return;
			}

			batch(() => {
				position.set(target);

				if (status.peek() === "ended") {
					status.set("paused");
				}
			});
			send("seek", target);
		},
		dispose() {
			if (!receivers.has(id)) {
				return;
			}

			send("close");
			receivers.delete(id);
			wanted = false;

			if (status.peek() !== "ended") {
				status.set("paused");
			}
		},
	};

	if (!engine || !supportsMedia(kind)) {
		fail("unavailable");
		return { player, id: 0, size: size.get, listen };
	}

	id = engine.mediaId = (engine.mediaId ?? 0) + 1;
	engine.mediaEvent = receive;
	receivers.set(id, update);
	send("open", kind, src);
	send("volume", volume.peek());

	if (loop.peek()) {
		send("loop", true);
	}

	if (muted.peek()) {
		send("muted", true);
	}

	if (rate.peek() !== 1) {
		send("rate", rate.peek());
	}

	// 開発中にファイルを差し替えたとき、直下で開いた前の再生を鳴らし続けない。
	if (!runtime.busy) {
		engine.onDispose?.(() => player.dispose());
	}

	return { player, id, size: size.get, listen };
}

/** SDK 自体が差し替わったら、残っている再生をすべて閉じる。 */
function cleanup(): void {
	const engine = host();

	for (const id of [...receivers.keys()]) {
		receivers.delete(id);
		engine?.commit([["media", id, "close"]]);
	}

	if (engine?.mediaEvent === receive) {
		engine.mediaEvent = undefined;
	}
}
host()?.onDispose?.(cleanup);
