// Web の写真選択で元画像をデコードする前に、形式と展開後の大きさを制限する。
import { DeviceError } from "ruvo/operation";

const png = [137, 80, 78, 71, 13, 10, 26, 10];
type Size = { width: number; height: number };

/** 縦横の上限と総画素数の両方を確認し、異常な寸法でのメモリ確保を避ける。 */
export function dimensions(width: number, height: number): Size {
	if (!Number.isInteger(width) || !Number.isInteger(height) || width < 1 || height < 1) {
		throw new DeviceError("corrupt");
	}

	if (width > 8192 || height > 8192 || width * height > 24_000_000) {
		throw new DeviceError("too_large");
	}

	return { width, height };
}

/** SOF までの区間の長さを調べる。画像の符号データや EXIF の内容は解釈しない。 */
function jpeg(view: DataView): Size {
	/** マーカーを符号なしの一バイトとして取得する。 */
	const byte = (i: number): number => view.getUint8(i);
	let offset = 2;

	while (offset + 4 <= view.byteLength && byte(offset) === 0xff) {
		while (offset < view.byteLength && byte(offset) === 0xff) {
			offset++;
		}

		if (offset + 3 > view.byteLength) {
			break;
		}

		const marker = byte(offset++);

		if (marker === 0xda || marker === 0xd9 || marker === 0) {
			break;
		}

		const length = view.getUint16(offset);

		if (length < 2 || offset + length > view.byteLength) {
			break;
		}

		if (marker === 0xc0 || marker === 0xc1 || marker === 0xc2) {
			if (length < 8 || byte(offset + 2) !== 8) {
				break;
			}

			return dimensions(view.getUint16(offset + 5), view.getUint16(offset + 3));
		}

		offset += length;
	}

	throw new DeviceError("corrupt");
}

/** MIME 型とヘッダーが一致する PNG または JPEG だけを扱う。 */
export function imageDimensions(type: string, header: ArrayBuffer): Size {
	const data = new DataView(header);

	if (type === "image/png" && data.byteLength >= 24
		&& png.every((value, index) => data.getUint8(index) === value)
		&& data.getUint32(8) === 13 && data.getUint32(12) === 0x49484452) {
		return dimensions(data.getUint32(16), data.getUint32(20));
	}

	if (type === "image/jpeg" && data.byteLength >= 4 && data.getUint16(0) === 0xffd8) {
		return jpeg(data);
	}

	throw new DeviceError("corrupt");
}
