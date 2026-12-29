// ruvo/websocket の上に作った WebSocket。wss と ws の文字列だけを送受信する。
import { Socket } from "ruvo/websocket";
import "ruvo-web:events";
import "ruvo-web:url";
import { failure, install } from "ruvo-web:install";

class WebSocket extends EventTarget {
	static CONNECTING = 0;
	static OPEN = 1;
	static CLOSING = 2;
	static CLOSED = 3;

	CONNECTING = 0;
	OPEN = 1;
	CLOSING = 2;
	CLOSED = 3;
	readyState = 0;
	bufferedAmount = 0;
	extensions = "";
	protocol = "";
	binaryType = "blob";
	#connection = null;

	/** 接続を始める。接続できないことは、error と close で知らせる。 */
	constructor(url, protocols = []) {
		super();
		const target = new URL(String(url));

		target.protocol = target.protocol.replace("http", "ws");

		if (!/^wss?:$/.test(target.protocol) || target.hash) {
			throw failure("Only wss and ws URLs without a fragment are supported", "SyntaxError");
		}

		if ([protocols].flat().length) {
			console.warn("WebSocket: subprotocols are not sent in Ruvo");
		}

		this.url = target.href;

		try {
			this.#connection = Socket.connect(this.url, {
				onOpen: () => this.#open(),
				onMessage: (data) =>
					this.dispatchEvent(new MessageEvent("message", { data, origin: target.origin })),
				onError: () => this.dispatchEvent(new Event("error")),
				onClose: (code, reason) => this.#finish(code, reason),
			});
		} catch {
			setTimeout(() => {
				this.dispatchEvent(new Event("error"));
				this.#finish(1006, "");
			}, 0);
		}
	}

	#open() {
		if (this.readyState === 0) {
			this.readyState = 1;
			this.dispatchEvent(new Event("open"));
		}
	}

	#finish(code, reason) {
		if (this.readyState !== 3) {
			this.readyState = 3;
			this.dispatchEvent(new CloseEvent("close", { code, reason, wasClean: code !== 1006 }));
		}
	}

	send(data) {
		if (this.readyState === 0) {
			throw failure("The connection is not open", "InvalidStateError");
		}

		if (typeof data === "object" && data !== null) {
			throw failure("WebSocket in Ruvo can only send text", "NotSupportedError");
		}

		if (this.readyState === 1) {
			this.#connection.send(String(data));
		}
	}

	close(code = 1000) {
		if (code !== 1000 && !(code >= 3000 && code <= 4999)) {
			throw failure("The code must be 1000 or from 3000 to 4999", "InvalidAccessError");
		}

		if (this.readyState < 2) {
			this.readyState = 2;
			this.#connection?.close(code);
		}
	}
}

install({ WebSocket });
