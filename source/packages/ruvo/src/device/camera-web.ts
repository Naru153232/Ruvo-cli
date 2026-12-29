// ブラウザの画像選択。標準の入力欄を一度だけ開き、表示用の画素だけを残す。
import { DeviceError, deviceError } from "ruvo/operation";
import type { Fail, Finish } from "ruvo/operation";
import { dimensions, imageDimensions } from "ruvo/camera-size";
import type { Photo } from "ruvo/camera";

// ネイティブアプリの型検査にも使うため、ここで必要なブラウザの型だけを書く。
type Selected = {
	size: number;
	type: string;
	slice(from: number, to: number): { arrayBuffer(): Promise<ArrayBuffer> };
};
type FileInput = {
	type: string;
	accept: string;
	files: ArrayLike<Selected> | null;
	setAttribute(key: string, value: string): void;
	showPicker(): void;
	onchange: (() => void) | null;
	oncancel: (() => void) | null;
};
type Bitmap = { width: number; height: number; close(): void };
type Canvas = {
	width: number;
	height: number;
	getContext(name: "2d"): {
		drawImage(bitmap: Bitmap, x: number, y: number, width: number, height: number): void;
	} | null;
	toBlob(done: (blob: unknown) => void, mime: string): void;
};
type Browser = {
	isSecureContext?: boolean;
	navigator?: { userActivation?: { isActive: boolean } };
	document: {
		createElement(name: "input"): FileInput;
		createElement(name: "canvas"): Canvas;
	};
	createImageBitmap(file: Selected): Promise<Bitmap>;
	URL: { createObjectURL(blob: unknown): string; revokeObjectURL(url: string): void };
};
const web = globalThis as unknown as Browser;

/** ファイル選択の中止を検出できない環境では確認画面を開かない。 */
export function supportsPicker(): boolean {
	if (!web.isSecureContext || !web.document || typeof web.createImageBitmap !== "function"
		|| typeof web.URL?.createObjectURL !== "function" || typeof web.URL.revokeObjectURL !== "function") {
		return false;
	}

	const input = web.document.createElement("input");

	input.type = "file";
	return typeof input.showPicker === "function" && "oncancel" in input;
}

/** 向きを反映した画素を縮小して再出力する。元のファイルや撮影情報の URL は作らない。 */
async function preview(file: Selected, current: () => boolean): Promise<Photo | undefined> {
	if (file.size > 8 * 1024 * 1024) {
		throw new DeviceError("too_large");
	}

	if (file.size < 1 || !["image/jpeg", "image/png"].includes(file.type)) {
		throw new DeviceError("invalid");
	}

	const header = await file.slice(0, 256 * 1024).arrayBuffer();

	if (!current()) {
		return;
	}

	const original = imageDimensions(file.type, header);
	const bitmap = await web.createImageBitmap(file);

	try {
		if (!current()) {
			return;
		}

		const size = dimensions(bitmap.width, bitmap.height);
		const normal = size.width === original.width && size.height === original.height;
		const rotated = size.height === original.width && size.width === original.height;

		if (!normal && !rotated) {
			throw new DeviceError("corrupt");
		}

		const scale = Math.min(1, 640 / Math.max(size.width, size.height));
		const canvas = web.document.createElement("canvas");
		const width = canvas.width = Math.max(1, Math.round(size.width * scale));
		const height = canvas.height = Math.max(1, Math.round(size.height * scale));
		const context = canvas.getContext("2d");

		if (!context) {
			throw new DeviceError("unavailable");
		}

		context.drawImage(bitmap, 0, 0, width, height);
		const blob = await new Promise<unknown>((done) => canvas.toBlob(done, "image/png"));

		if (!current()) {
			return;
		}

		if (!blob) {
			throw new DeviceError("io");
		}

		const src = web.URL.createObjectURL(blob);

		return { src, width, height, release: () => web.URL.revokeObjectURL(src) };
	} finally {
		bitmap.close();
	}
}

/** 利用者が選んだ一枚だけを受け取る。選択中、変換中ともに中止後の結果を捨てる。 */
export function pick(finish: Finish<Photo>, fail: Fail): () => void {
	if (web.navigator?.userActivation?.isActive === false) {
		throw new DeviceError("denied");
	}

	const input = web.document.createElement("input");

	input.type = "file";
	input.accept = "image/jpeg,image/png";
	input.setAttribute("capture", "environment");
	let active = true;

	/** 一度応答を受けた入力欄から同じファイルを再度受け取らない。 */
	function detach(): void {
		input.onchange = input.oncancel = null;
	}
	input.oncancel = () => {
		detach();
		fail(new DeviceError("cancelled"));
	};
	input.onchange = () => {
		detach();
		const file = input.files?.length === 1 ? input.files[0] : undefined;

		if (!file) {
			return fail(new DeviceError("cancelled"));
		}

		preview(file, () => active).then((photo) => {
			if (!photo) {
				return;
			}

			if (active) {
				finish(photo);
			} else {
				photo.release();
			}
		}, (error) => fail(deviceError(error)));
	};

	try {
		input.showPicker();
	} catch (error) {
		detach();
		throw deviceError(error);
	}

	return () => {
		active = false;
		detach();
	};
}
