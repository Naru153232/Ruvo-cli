// Web の写真の選択と保存。選択は input type=file、縮小と JPEG への変換は canvas、保存はダウンロード。
import { DeviceError, deviceError } from "ruvo/operation";
import type { Fail, Finish } from "ruvo/operation";
import { decodeBase64 } from "ruvo/file-data";
import type { PickedPhoto } from "ruvo/photos";

/** 一度に返す画像の base64 の合計の上限。iOS の実装と同じ値。 */
const TOTAL_LENGTH = Math.floor(2_800_000 * 4 / 3);

type Picture = { width: number; height: number; close?(): void };
type Picked = { name: string };
type Input = {
	type: string;
	accept: string;
	multiple: boolean;
	files: ArrayLike<Picked> | null;
	onchange: (() => void) | null;
	oncancel: (() => void) | null;
	click(): void;
};
type Canvas = {
	width: number;
	height: number;
	getContext(name: "2d"): {
		fillStyle: string;
		fillRect(x: number, y: number, width: number, height: number): void;
		drawImage(image: Picture, x: number, y: number, width: number, height: number): void;
	} | null;
	toDataURL(type: string, quality: number): string;
};
type Anchor = { href: string; download: string; click(): void };
type Browser = {
	document?: { createElement(name: string): unknown };
	createImageBitmap?(file: Picked, options: { imageOrientation: "from-image" }): Promise<Picture>;
	Blob: new (parts: Uint8Array[]) => unknown;
	URL: { createObjectURL(blob: unknown): string; revokeObjectURL(url: string): void };
	setTimeout(run: () => void, delay: number): unknown;
};

const web = globalThis as unknown as Browser;

/** 画面があるブラウザで、画像を展開できる。 */
export function webPhotosAvailable(): boolean {
	return !!web.document && typeof web.createImageBitmap === "function";
}

/** 範囲に収める。数でなければ既定の値。 */
function clamp(value: number | undefined, min: number, max: number, initial: number): number {
	return Math.min(Math.max(Number.isFinite(value) ? value! : initial, min), max);
}

/** 画像一枚を長辺 limit 以下の JPEG にする。 */
async function convert(file: Picked, limit: number, quality: number): Promise<PickedPhoto> {
	let picture: Picture;

	try {
		picture = await web.createImageBitmap!(file, { imageOrientation: "from-image" });
	} catch {
		throw new DeviceError("corrupt");
	}

	const scale = Math.min(1, limit / Math.max(picture.width, picture.height));
	const canvas = web.document!.createElement("canvas") as Canvas;
	const context = canvas.getContext("2d");

	canvas.width = Math.max(1, Math.round(picture.width * scale));
	canvas.height = Math.max(1, Math.round(picture.height * scale));

	if (!context) {
		throw new DeviceError("io");
	}

	// JPEG は透明を持てないので、白の上に重ねる。
	context.fillStyle = "#fff";
	context.fillRect(0, 0, canvas.width, canvas.height);
	context.drawImage(picture, 0, 0, canvas.width, canvas.height);
	const url = canvas.toDataURL("image/jpeg", quality);
	const photo: PickedPhoto = {
		name: file.name.replace(/\.[^.]*$/, "") || "image",
		type: "image/jpeg",
		originalWidth: picture.width,
		originalHeight: picture.height,
		data: url.slice(url.indexOf(",") + 1),
	};

	picture.close?.();
	return photo;
}

/** 順に変換し、合計が上限を超えたら too_large にする。 */
async function convertAll(files: Picked[], limit: number, quality: number): Promise<PickedPhoto[]> {
	const photos: PickedPhoto[] = [];
	let total = 0;

	for (const file of files) {
		const photo = await convert(file, limit, quality);

		total += photo.data.length;

		if (total > TOTAL_LENGTH) {
			throw new DeviceError("too_large");
		}

		photos.push(photo);
	}

	return photos;
}

/** ブラウザの選ぶ画面を開く。押下の処理の中で呼ぶ。 */
export function webPick(
	options: { limit?: number; maxDimension?: number; quality?: number },
	finish: Finish<PickedPhoto[]>, fail: Fail,
): () => void {
	const count = Math.trunc(clamp(options.limit, 0, 10, 1));
	const limit = clamp(options.maxDimension, 64, 4096, 2048);
	const quality = clamp(options.quality, 0.1, 1, 0.85);
	const input = web.document!.createElement("input") as Input;
	let cancelled = false;

	input.type = "file";
	input.accept = "image/*";
	input.multiple = count !== 1;
	input.oncancel = () => fail(new DeviceError("cancelled"));
	input.onchange = () => {
		let files = Array.from(input.files ?? []);

		if (count > 0) {
			files = files.slice(0, count);
		}

		if (files.length === 0) {
			return fail(new DeviceError("cancelled"));
		}

		convertAll(files, limit, quality).then((photos) => {
			if (!cancelled) {
				finish(photos);
			}
		}, (error: unknown) => fail(deviceError(error)));
	};
	input.click();
	return () => { cancelled = true; };
}

/** base64 の画像か動画をダウンロードにする。保存されたかどうかは分からないので、id は null。 */
export function webSave(data: string, options: { kind?: "image" | "video"; extension?: string }): { id: null } {
	let bytes: Uint8Array;

	try {
		bytes = decodeBase64(data);
	} catch {
		throw new DeviceError("invalid");
	}

	if (bytes.length === 0) {
		throw new DeviceError("invalid");
	}

	const extension = options.kind === "video"
		? options.extension?.replace(/[^A-Za-z0-9]/g, "") || "mp4"
		: imageExtension(bytes);
	const link = web.document!.createElement("a") as Anchor;
	const url = web.URL.createObjectURL(new web.Blob([bytes]));

	link.href = url;
	link.download = `ruvo-${Date.now()}.${extension}`;
	link.click();
	web.setTimeout(() => web.URL.revokeObjectURL(url), 60_000);
	return { id: null };
}

/** 中身の先頭から、画像の形式の拡張子を決める。分からなければ invalid。 */
function imageExtension(bytes: Uint8Array): string {
	const starts = (...head: number[]) => head.every((byte, index) => bytes[index] === byte);

	if (starts(0x89, 0x50, 0x4e, 0x47)) {
		return "png";
	}

	if (starts(0xff, 0xd8, 0xff)) {
		return "jpg";
	}

	if (starts(0x47, 0x49, 0x46, 0x38)) {
		return "gif";
	}

	if (starts(0x52, 0x49, 0x46, 0x46) && bytes[8] === 0x57 && bytes[9] === 0x45) {
		return "webp";
	}

	throw new DeviceError("invalid");
}
