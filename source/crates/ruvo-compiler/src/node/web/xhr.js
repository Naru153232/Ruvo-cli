// fetch の上に作った XMLHttpRequest。同期の通信はできない。
import "ruvo-web:fetch";
import { failure, install } from "ruvo-web:install";

class XMLHttpRequestEventTarget extends EventTarget {}
class XMLHttpRequestUpload extends XMLHttpRequestEventTarget {}

class XMLHttpRequest extends XMLHttpRequestEventTarget {
	static UNSENT = 0;
	static OPENED = 1;
	static HEADERS_RECEIVED = 2;
	static LOADING = 3;
	static DONE = 4;

	UNSENT = 0;
	OPENED = 1;
	HEADERS_RECEIVED = 2;
	LOADING = 3;
	DONE = 4;
	readyState = 0;
	status = 0;
	statusText = "";
	response = "";
	responseType = "";
	responseURL = "";
	timeout = 0;
	withCredentials = false;
	upload = new XMLHttpRequestUpload();
	#request = null;
	#headers = null;
	#received = null;
	#controller = null;
	#type = null;

	get responseText() {
		if (this.responseType !== "" && this.responseType !== "text") {
			throw failure("responseText needs the text response type", "InvalidStateError");
		}

		return this.response ?? "";
	}

	/** XML の文書を作る機能はない。 */
	get responseXML() {
		return null;
	}

	open(method, url, async = true) {
		if (!async) {
			throw failure("Synchronous requests are not supported", "InvalidAccessError");
		}

		this.#controller?.abort();
		this.#controller = null;
		this.#request = { method: String(method).toUpperCase(), url: new URL(String(url)).href };
		this.#headers = new Headers();
		this.#reset();
		this.#move(1);
	}

	/** 前の応答を消す。 */
	#reset() {
		this.status = 0;
		this.responseURL = "";
		this.response = this.responseType === "" || this.responseType === "text" ? "" : null;
		this.#received = null;
	}

	#move(state) {
		this.readyState = state;
		this.dispatchEvent(new Event("readystatechange"));
	}

	#tell(type, loaded = 0, total = 0) {
		this.dispatchEvent(new ProgressEvent(type, { loaded, total, lengthComputable: total > 0 }));
	}

	setRequestHeader(name, value) {
		if (this.readyState !== 1 || this.#controller) {
			throw failure("The request is not open", "InvalidStateError");
		}

		this.#headers.append(name, value);
	}

	getResponseHeader(name) {
		return this.#received?.get(name) ?? null;
	}

	getAllResponseHeaders() {
		return [...(this.#received ?? [])].map(([name, value]) => `${name}: ${value}\r\n`).join("");
	}

	overrideMimeType(type) {
		this.#type = String(type);
	}

	abort() {
		const controller = this.#controller;

		this.#controller = null;
		controller?.abort();

		if (controller && this.readyState !== 4) {
			this.#stop("abort");
		}

		this.readyState = 0;
	}

	/** 失敗か中止を知らせて終える。 */
	#stop(type) {
		this.#controller = null;
		this.#reset();
		this.#move(4);
		this.#tell(type);
		this.#tell("loadend");
	}

	send(body = null) {
		if (this.readyState !== 1 || this.#controller) {
			throw failure("The request is not open", "InvalidStateError");
		}

		const controller = new AbortController();
		let timer;

		this.#controller = controller;

		if (this.timeout > 0) {
			timer = setTimeout(() => {
				if (this.#controller === controller) {
					this.#stop("timeout");
					controller.abort();
				}
			}, this.timeout);
		}

		this.#tell("loadstart");
		this.#exchange(controller, body).catch(() => {
			if (this.#controller === controller) {
				this.#stop("error");
			}
		}).finally(() => clearTimeout(timer));
	}

	/** 応答を読み、`responseType` の形にする。途中で中止したら何も知らせない。 */
	async #exchange(controller, body) {
		const { method, url } = this.#request;
		const hasBody = body !== null && method !== "GET" && method !== "HEAD";
		const answer = await fetch(url, {
			method, headers: this.#headers, signal: controller.signal, ...(hasBody ? { body } : {}),
		});
		const bytes = await answer.bytes();

		if (this.#controller !== controller) {
			return;
		}

		if (hasBody) {
			this.upload.dispatchEvent(new ProgressEvent("load"));
			this.upload.dispatchEvent(new ProgressEvent("loadend"));
		}

		this.status = answer.status;
		this.responseURL = answer.url;
		this.#received = answer.headers;
		this.#move(2);

		if (this.#controller !== controller) {
			return;
		}

		this.response = this.#convert(bytes);
		this.#move(3);

		if (this.#controller !== controller) {
			return;
		}

		this.#tell("progress", bytes.length, bytes.length);
		this.#controller = null;
		this.#move(4);
		this.#tell("load", bytes.length, bytes.length);
		this.#tell("loadend", bytes.length, bytes.length);
	}

	#convert(bytes) {
		const type = this.#type ?? this.#received.get("content-type") ?? "";

		switch (this.responseType) {
			case "arraybuffer":
				return bytes.slice().buffer;
			case "blob":
				return new Blob([bytes], { type });
			case "json":
				try {
					return JSON.parse(new TextDecoder().decode(bytes));
				} catch {
					return null;
				}
			default: {
				const label = /charset="?([^";\s]+)/i.exec(type)?.[1];

				try {
					return new TextDecoder(label).decode(bytes);
				} catch {
					return new TextDecoder().decode(bytes);
				}
			}
		}
	}
}

install({ XMLHttpRequest, XMLHttpRequestUpload, XMLHttpRequestEventTarget });
