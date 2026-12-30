/**
 * 開発サーバーとの WebSocket 接続を保つ。中身のメッセージは解釈しない。
 *
 * 主な機能
 * - 接続と、間隔を広げながらの再接続
 * - 接続のたびの接続先の確認。開発サーバーを起動し直すと、番号が変わるため
 * - タブの復帰時の即時再接続
 * - 接続状態の通知
 */

const FIRST_DELAY_MS = 250;
const MAX_DELAY_MS = 5000;

/**
 * @typedef {object} ConnectionHandlers
 * @property {() => void} onOpen 接続した。最初のメッセージを送ってよい
 * @property {(text: string) => void} onMessage テキストを受け取った
 * @property {(failures: number) => void} onClose 切れた。failures は連続して失敗した回数
 */

/** 切断されても自動でつなぎ直す接続。 */
export class Connection {
	/**
	 * 接続を準備する。`connect` を呼ぶまで通信しない。
	 *
	 * @param {() => Promise<string | null>} findUrl 今の接続先を調べる。なければ null
	 * @param {ConnectionHandlers} handlers 通知先
	 */
	constructor(findUrl, handlers) {
		this.findUrl = findUrl;
		this.handlers = handlers;
		/** @type {WebSocket | null} */
		this.socket = null;
		this.isPreparing = false;
		this.failures = 0;
		this.timer = 0;
		this.stopped = false;
	}

	/** ホストの停止後は、接続先の確認が遅れて終わってもつなぎ直さない。 */
	stop() {
		this.stopped = true;
		clearTimeout(this.timer);
		const socket = this.socket;

		this.socket = null;

		if (socket) {
			socket.onopen = socket.onmessage = socket.onclose = null;
			socket.close();
		}
	}

	/** まだつながっていなければ接続する。待機中の再接続は取り消してすぐに試す。 */
	async connect() {
		clearTimeout(this.timer);

		if (this.stopped || this.socket || this.isPreparing) {
			return;
		}

		this.isPreparing = true;
		// サーバーが止まっている間は調べることもできない。切断と同じように待って試し直す。
		const url = await this.findUrl().catch(() => null);

		this.isPreparing = false;

		if (this.stopped) {
			return;
		}

		if (url) {
			this.open(url);
		} else {
			this.handleClose();
		}
	}

	/**
	 * 接続先につなぎ、届いた内容を通知する。
	 *
	 * @param {string} url 接続先
	 */
	open(url) {
		const socket = new WebSocket(url);

		this.socket = socket;
		socket.onopen = () => this.handlers.onOpen();
		// メッセージが届くまでは成功とみなさない。トークン違いは接続直後に切られるため。
		socket.onmessage = (event) => {
			this.failures = 0;

			if (typeof event.data === "string") {
				this.handlers.onMessage(event.data);
			}
		};
		socket.onclose = () => this.handleClose();
	}

	/** 切断を通知し、次の接続を予約する。 */
	handleClose() {
		this.socket = null;
		this.failures += 1;
		this.handlers.onClose(this.failures);
		const delay = Math.min(FIRST_DELAY_MS * 2 ** (this.failures - 1), MAX_DELAY_MS);

		this.timer = setTimeout(() => this.connect(), delay);
	}

	/**
	 * テキストを送る。つながっていなければ捨てる。
	 *
	 * 再接続すると全件が届き直すため、古い応答を溜めておく必要はない。
	 *
	 * @param {string} text 送る内容
	 */
	send(text) {
		if (this.socket?.readyState === WebSocket.OPEN) {
			this.socket.send(text);
		}
	}
}
