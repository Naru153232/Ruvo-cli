// テスト用の通信。検査と応答の形は実際と同じで、外部には一切接続しない。
import { DeviceError, deviceError, task } from "ruvo/operation";
import type { DeviceErrorCode, DeviceTask } from "ruvo/operation";
import { prepare, response } from "ruvo/network-data";
import type {
	NetworkOptions, NetworkResponse, NetworkService, Prepared,
} from "ruvo/network-data";

/** 代役が返す応答。省略した項目は空になる。 */
export type MockResponse = Readonly<{
	status?: number;
	headers?: Readonly<Record<string, string>>;
	body?: string;
}>;

/** 検査を通った依頼を受け取り、応答か、再現したいエラーの名前を返す関数を渡す。 */
export function createNetworkMock(
	answer: (request: Readonly<Prepared>) => MockResponse | DeviceErrorCode,
): NetworkService {
	return {
		/** 代役はいつでも使える。 */
		isAvailable(): boolean {
			return true;
		},
		/** 完了前の中止と、引数の誤りも実際と同じように扱う。 */
		request(url: string, options?: NetworkOptions): DeviceTask<NetworkResponse> {
			let prepared: Prepared;

			try {
				prepared = prepare(url, options);
			} catch (error) {
				return task(() => { throw deviceError(error); });
			}

			return task((finish) => {
				const result = answer(prepared);

				if (typeof result === "string") {
					throw new DeviceError(result);
				}

				const { status = 200, headers = {}, body = "" } = result;

				finish(response({ status, headers, body }));
			});
		},
	};
}
