/**
 * 音声と動画の再生。Engine の指示をブラウザの要素に渡し、変化を知らせる。動画の要素は、
 * 描画面の上の要素の位置に重ねる。
 *
 * 番号の意味は ruvo-platform の media.rs と一致させること。
 */

/** @typedef {import("./wasm-host.js").WasmHost} WasmHost */
/** @typedef {import("./wasm-host.js").ImportTable} ImportTable */

const READY = 0;
const PLAYING = 1;
const PAUSED = 2;
const TIME = 3;
const ENDED = 4;
const BLOCKED = 5;
const FAILED = 6;

/** 重ねる動画 1 件の数の個数。ruvo-platform の `Overlay::encode` と一致させること。 */
const OVERLAY_STRIDE = 13;

/** `VideoFit::code` の番号に対応する object-fit。 */
const FITS = ["contain", "cover", "fill"];

/** 失敗の種類。 */
const UNREADABLE = 0;
const CORRUPT = 1;

/**
 * 拡張子に対応する種類。ブラウザは中身からも見分けるが、要素によっては種類がないと断る。
 *
 * @type {Record<string, string>}
 */
const TYPES = {
	aac: "audio/aac",
	m4a: "audio/mp4",
	mp3: "audio/mpeg",
	mp4: "video/mp4",
	wav: "audio/wav",
};

/**
 * @typedef {object} Item 開いている再生
 * @property {HTMLMediaElement} element ブラウザの要素
 * @property {string} blob 一時的な URL。https の URL を直接読むなら空文字列
 */

/** Engine が付けた番号で再生を持つ。 */
class Media {
	/**
	 * 通知先を決める。
	 *
	 * @param {(id: number, kind: number, value?: number, width?: number, height?: number) => void} send
	 *     変化の通知
	 */
	constructor(send) {
		this.send = send;
		/** @type {Map<number, Item>} */
		this.items = new Map();
	}

	/**
	 * 読み込みを始める。
	 *
	 * @param {number} id 番号
	 * @param {boolean} isVideo 動画なら true
	 * @param {string} url 読み込む場所
	 * @param {string} [blob] 閉じるときに無効にする URL
	 */
	open(id, isVideo, url, blob = "") {
		const element = isVideo ? createVideo() : new Audio();
		/** @type {(name: string, handler: () => void) => void} */
		const listen = (name, handler) => {
			element.addEventListener(name, () => {
				// 閉じた後に届いたイベントは捨てる。
				if (this.items.get(id)?.element === element) {
					handler();
				}
			});
		};
		const sendReady = () => {
			const width = element instanceof HTMLVideoElement ? element.videoWidth : 0;
			const height = element instanceof HTMLVideoElement ? element.videoHeight : 0;

			this.send(id, READY, element.duration, width, height);
		};

		listen("loadedmetadata", sendReady);
		listen("playing", () => this.send(id, PLAYING));
		listen("timeupdate", () => {
			if (!element.paused) {
				this.send(id, TIME, element.currentTime);
			}
		});
		listen("pause", () => {
			// 最後まで再生したときも届くので、終了の通知だけにする。
			if (!element.ended) {
				this.send(id, PAUSED);
			}
		});
		listen("ended", () => this.send(id, ENDED));
		listen("error", () => {
			const isNetwork = element.error?.code === MediaError.MEDIA_ERR_NETWORK;

			this.send(id, FAILED, blob && !isNetwork ? CORRUPT : UNREADABLE);
		});
		this.items.set(id, { element, blob });
		element.preload = "auto";
		element.src = url;
	}

	/**
	 * アプリに含まれるファイルを開く。
	 *
	 * @param {number} id 番号
	 * @param {boolean} isVideo 動画なら true
	 * @param {string} extension 小文字の拡張子
	 * @param {Uint8Array<ArrayBuffer>} bytes ファイルの中身
	 */
	openData(id, isVideo, extension, bytes) {
		const url = URL.createObjectURL(new Blob([bytes], { type: TYPES[extension] ?? "" }));

		this.open(id, isVideo, url, url);
	}

	/**
	 * 再生を始める。利用者がまだ操作していないページでは、ブラウザが断ることがある。
	 *
	 * @param {number} id 番号
	 * @param {HTMLMediaElement} element ブラウザの要素
	 */
	async play(id, element) {
		try {
			await element.play();
		} catch (error) {
			const isBlocked = error instanceof DOMException && error.name === "NotAllowedError";

			// 中断は停止の指示で、読み込みの失敗は error イベントで知らせる。
			if (isBlocked && this.items.get(id)?.element === element) {
				this.send(id, BLOCKED);
			}
		}
	}

	/**
	 * 開いた再生に指示する。
	 *
	 * @param {number} id 番号
	 * @param {number} command 指示の番号
	 * @param {number} value 指示の値
	 */
	control(id, command, value) {
		const item = this.items.get(id);

		if (!item) {
			return;
		}

		const { element } = item;

		switch (command) {
			case 0:
				this.play(id, element);
				break;
			case 1:
				element.pause();
				break;
			case 2:
				// 読み込み前なら、ブラウザが最初の位置として覚える。
				element.currentTime = value;
				break;
			case 3:
				element.volume = value;
				break;
			case 4:
				element.loop = value !== 0;
				break;
			case 5:
				element.muted = value !== 0;
				break;
			case 6:
				this.close(id, item);
				break;
			case 7:
				// 読み込みで戻らないように、既定の速さも変える。
				element.defaultPlaybackRate = value;
				element.playbackRate = value;
				break;
		}
	}

	/**
	 * 止めて、読み込みと一時的な URL を手放す。
	 *
	 * @param {number} id 番号
	 * @param {Item} item 開いている再生
	 */
	close(id, { element, blob }) {
		this.items.delete(id);
		element.remove();
		element.pause();
		element.removeAttribute("src");
		element.load();

		if (blob) {
			URL.revokeObjectURL(blob);
		}
	}
}

/**
 * 描画面に重ねる動画の要素を作る。描画面の操作を妨げないよう、操作部品を出すまで入力を受けない。
 *
 * @returns {HTMLVideoElement} 要素
 */
function createVideo() {
	const element = document.createElement("video");

	// iPhone の Safari が全画面に切り替えないようにする。
	element.playsInline = true;
	element.disablePictureInPicture = true;
	element.style.position = "absolute";
	element.style.pointerEvents = "none";
	return element;
}

/**
 * @typedef {object} Clip 要素ごとの、見える範囲で切り抜く箱
 * @property {HTMLDivElement} box 箱
 * @property {HTMLVideoElement | null} video 中に置いた動画
 */

/** 描画面の上に、Engine が決めた位置で動画の要素を重ねる。 */
class Overlays {
	/**
	 * 重ねる層を描画面の直後に置く。
	 *
	 * @param {Media} media 開いている再生
	 */
	constructor(media) {
		this.media = media;
		this.layer = document.createElement("div");
		this.layer.id = "ruvo-overlays";
		/** @type {Map<number, Clip>} */
		this.clips = new Map();
		document.getElementById("ruvo-surface")?.after(this.layer);
	}

	/**
	 * 一覧に合わせて箱を作り、動かし、外す。
	 *
	 * @param {Float64Array} values `Overlay::encode` を並べた数
	 */
	update(values) {
		/** @type {Map<number, Clip>} */
		const next = new Map();

		for (let start = 0; start + OVERLAY_STRIDE <= values.length; start += OVERLAY_STRIDE) {
			const [node, id, fit, controls, visible, x, y, width, height, cx, cy, cw, ch] =
				values.subarray(start, start + OVERLAY_STRIDE);
			const clip = this.clips.get(node) ?? this.createClip();
			const element = this.media.items.get(id)?.element;
			const video = element instanceof HTMLVideoElement ? element : null;

			this.clips.delete(node);
			next.set(node, clip);

			if (clip.video !== video) {
				clip.video?.remove();
				clip.video = video;

				if (video) {
					clip.box.append(video);
				}
			}

			place(clip.box.style, cx, cy, cw, ch);
			clip.box.hidden = visible === 0;

			if (video) {
				place(video.style, x - cx, y - cy, width, height);
				video.style.objectFit = FITS[fit] ?? "contain";
				video.controls = controls !== 0;
				video.style.pointerEvents = controls !== 0 ? "auto" : "none";
			}
		}

		for (const clip of this.clips.values()) {
			clip.video?.remove();
			clip.box.remove();
		}

		this.clips = next;
	}

	/**
	 * 見える範囲で切り抜く箱を作る。
	 *
	 * @returns {Clip} 箱
	 */
	createClip() {
		const box = document.createElement("div");

		box.className = "ruvo-overlay";
		this.layer.append(box);
		return { box, video: null };
	}
}

/**
 * CSS のピクセルで位置と大きさを決める。
 *
 * @param {CSSStyleDeclaration} style 書き込む先
 * @param {number} x 左
 * @param {number} y 上
 * @param {number} width 幅
 * @param {number} height 高さ
 */
function place(style, x, y, width, height) {
	style.left = `${x}px`;
	style.top = `${y}px`;
	style.width = `${width}px`;
	style.height = `${height}px`;
}

/**
 * 再生を使う wasm に渡す関数を作る。
 *
 * @param {WasmHost} host 動作中の Engine
 * @returns {ImportTable} 関数の一覧
 */
export function createMediaImports(host) {
	const media = new Media((id, kind, value = 0, width = 0, height = 0) => {
		host.run("ruvo_media_event", id, kind, value, width, height);
	});
	/** @type {Overlays | null} 動画を初めて重ねるときに作る。 */
	let overlays = null;

	host.signal.addEventListener("abort", () => {
		for (const [id, item] of media.items) {
			media.close(id, item);
		}

		overlays?.layer.remove();
		overlays = null;
	}, { once: true });

	return {
		media_open(id, video, url, length) {
			media.open(id, video !== 0, host.memory.readString(url, length));
		},
		media_open_data(id, video, extension, extensionLength, data, length) {
			const bytes = host.memory.copyBytes(data, length);
			const extensionText = host.memory.readString(extension, extensionLength);

			media.openData(id, video !== 0, extensionText, bytes);
		},
		media_control: (id, command, value) => media.control(id, command, value),
		media_overlays(values, count) {
			overlays ??= new Overlays(media);
			overlays.update(host.memory.copyDoubles(values, count));
		},
	};
}
