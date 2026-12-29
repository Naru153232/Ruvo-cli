// 通信の公開窓口。検査と中止を共通にし、送信はブラウザかホストの OS に任せる。
import { bounded } from "ruvo/deadline";
import { DeviceError, deviceError, host, submit, task, whenSettled } from "ruvo/operation";
import type { DeviceTask, Fail, Finish } from "ruvo/operation";
import { prepare, response } from "ruvo/network-data";
import type {
	NetworkOptions, NetworkResponse, NetworkService, Prepared,
} from "ruvo/network-data";
import { send, supportsFetch } from "ruvo/network-web";

export type {
	NetworkMethod, NetworkOptions, NetworkResponse, NetworkService,
} from "ruvo/network-data";

const LIMIT = 16;
const active = new Set<DeviceTask<NetworkResponse>>();

/** ホストの申告だけを調べ、通信を始めない。 */
function available(): boolean {
	try {
		const info = host()?.hostInfo;

		return info?.name === "web" ? supportsFetch() : info?.network === true;
	} catch {
		return false;
	}
}

/** 応答の形が違っても待機を残さず、内容をエラーに含めない。 */
function native(request: Prepared, finish: Finish<NetworkResponse>, fail: Fail): () => void {
	const engine = host();
	const { method, url, headers, body } = request;

	if (!engine) {
		throw new DeviceError("unavailable");
	}

	return submit(engine, "service", ["network", JSON.stringify({ method, url, headers, body })], {
		/** Engine が検査した応答を、Web と同じ形に直す。 */
		finish(value) {
			try {
				finish(response(JSON.parse(value ?? "null")));
			} catch {
				fail(new DeviceError("io"));
			}
		},
		fail,
	});
}

/** 送信中の数を数え、終わった依頼と中止した依頼の枠をすぐに空ける。 */
function request(url: string, options?: NetworkOptions): DeviceTask<NetworkResponse> {
	let prepared: Prepared;

	try {
		if (active.size >= LIMIT) {
			throw new DeviceError("busy");
		}

		prepared = prepare(url, options);
	} catch (error) {
		return task(() => { throw deviceError(error); });
	}

	const job = bounded<NetworkResponse>(prepared.timeout, (finish, fail) => {
		if (!available()) {
			throw new DeviceError("unavailable");
		}

		if (host()?.hostInfo?.name === "web") {
			return send(prepared, finish, fail);
		}

		return native(prepared, finish, fail);
	});

	active.add(job);
	return whenSettled(job, () => { active.delete(job); });
}

/** 開発中のモジュール差し替えで、古い画面への応答を残さない。 */
function cleanup(): void {
	for (const job of [...active]) {
		job.cancel();
	}
}
host()?.onDispose?.(cleanup);

export const Network: NetworkService = { isAvailable: available, request };
