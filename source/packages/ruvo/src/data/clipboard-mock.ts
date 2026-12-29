// テスト用のクリップボード。端末の内容を読み書きしない。
import { task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";

/** 作るたびに独立した内容を持つ。文字列と画像は、後から書いた方だけが残る。 */
export function createClipboardMock() {
	let text: string | null = null;
	let image: Uint8Array | null = null;

	return {
		/** 代役はいつでも使える。 */
		isAvailable: (): boolean => true,
		isReadable: (): boolean => true,
		/** 文字列を置く。 */
		writeText(value: string): DeviceTask<void> {
			return task<void>((finish) => {
				text = value;
				image = null;
				finish();
			});
		},
		/** 画像を置く。呼び出した時点の内容を写す。 */
		writeImage(png: Uint8Array): DeviceTask<void> {
			const copy = png.slice();

			return task<void>((finish) => {
				image = copy;
				text = null;
				finish();
			});
		},
		readText: (): DeviceTask<string | null> => task((finish) => finish(text)),
		readImage: (): DeviceTask<Uint8Array | null> =>
			task((finish) => finish(image && image.slice())),
	};
}
