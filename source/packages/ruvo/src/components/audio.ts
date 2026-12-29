// 音声の公開窓口。再生と停止、位置と音量の変更を、対応するすべての環境で同じ形にする。
import { openMedia, supportsMedia } from "ruvo/media";
import type { MediaOptions, MediaPlayer } from "ruvo/media";

export type { MediaStatus } from "ruvo/media";

export type AudioOptions = MediaOptions;
export type AudioPlayer = MediaPlayer;

export const Audio = {
	/** この環境で音声を再生できるか。 */
	isAvailable(): boolean {
		return supportsMedia("audio");
	},
	/**
	 * import した音声ファイルか https の URL を開く。準備だけを始め、`play()` まで音を出さない。
	 *
	 * ファイルの直下か `useEffect` の中で呼ぶ。部品の本体で呼ぶと、描画のたびに開いてしまう。
	 */
	load(src: string, options?: AudioOptions): AudioPlayer {
		return openMedia("audio", src, options).player;
	},
};
