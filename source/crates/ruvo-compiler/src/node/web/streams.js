// 少しずつ読み書きする ReadableStream、WritableStream、TransformStream を用意する。
// バイト用の読み手 (BYOB) は持たず、送る側の待ちは読まれるまでの件数だけで決める。
import { install } from "ruvo-web:install";

/** 外から結果を決められる Promise。 */
function defer() {
	const result = {};

	result.promise = new Promise((resolve, reject) => Object.assign(result, { resolve, reject }));
	// 受け取る側がいないときに、未処理の失敗として記録しない。
	result.promise.catch(() => {});
	return result;
}

/** 一度でも読んだか、取りやめたストリーム。 */
const disturbed = new WeakSet();

/** 内容の一部でも、既に取り出されているか。 */
export function isDisturbed(stream) {
	return disturbed.has(stream);
}

class ReadableStream {
	/** たまった値、待っている読み手、`open`、`closed`、`errored` の状態。 */
	#queue = [];
	#waiting = [];
	#state = "open";
	#error;
	#source;
	#limit;
	#controller;
	#pulling = false;
	#again = false;
	#started = false;
	#closed = defer();
	#reader = null;

	constructor(source = {}, { highWaterMark = 1 } = {}) {
		this.#source = source;
		this.#limit = highWaterMark;
		const stream = this;

		this.#controller = {
			get desiredSize() {
				return stream.#state === "errored" ? null
					: stream.#state === "closed" ? 0 : stream.#limit - stream.#queue.length;
			},
			enqueue(value) {
				if (stream.#state !== "open" || stream.#ending) {
					throw new TypeError("The stream is closed");
				}

				if (stream.#waiting.length) {
					stream.#waiting.shift().resolve({ done: false, value });
				} else {
					stream.#queue.push(value);
				}

				stream.#pull();
			},
			close() {
				if (stream.#state !== "open" || stream.#ending) {
					throw new TypeError("The stream is closed");
				}

				stream.#ending = true;
				stream.#finish();
			},
			error(error) {
				stream.#fail(error);
			},
		};

		Promise.resolve(source.start?.(this.#controller)).then(() => {
			this.#started = true;
			this.#pull();
		}, (error) => this.#fail(error));
	}

	/** 値を残したまま、これ以上は送られないことを表す。 */
	#ending = false;

	/** たまった値がなくなったら閉じる。 */
	#finish() {
		if (this.#ending && !this.#queue.length && this.#state === "open") {
			this.#state = "closed";
			this.#closed.resolve();

			for (const waiting of this.#waiting.splice(0)) {
				waiting.resolve({ done: true, value: undefined });
			}
		}
	}

	#fail(error) {
		if (this.#state === "open") {
			this.#state = "errored";
			this.#error = error;
			this.#queue = [];
			this.#closed.reject(error);

			for (const waiting of this.#waiting.splice(0)) {
				waiting.reject(error);
			}
		}
	}

	/** 余裕があれば、送る側に次の値を頼む。頼んでいる間に状態が変われば、もう一度調べる。 */
	async #pull() {
		if (!this.#started || !this.#source.pull) {
			return;
		}

		this.#again = true;

		if (this.#pulling) {
			return;
		}

		this.#pulling = true;

		try {
			while (this.#again) {
				this.#again = false;

				if (this.#state === "open" && !this.#ending
					&& (this.#waiting.length || this.#queue.length < this.#limit)) {
					await this.#source.pull(this.#controller);
				}
			}
		} catch (error) {
			this.#fail(error);
		} finally {
			this.#pulling = false;
		}
	}

	#read() {
		disturbed.add(this);

		if (this.#state === "errored") {
			return Promise.reject(this.#error);
		}

		if (this.#queue.length) {
			const value = this.#queue.shift();

			this.#finish();
			this.#pull();
			return Promise.resolve({ done: false, value });
		}

		if (this.#state === "closed") {
			return Promise.resolve({ done: true, value: undefined });
		}

		const waiting = defer();

		this.#waiting.push(waiting);
		this.#pull();
		return waiting.promise;
	}

	async #cancel(reason) {
		disturbed.add(this);

		if (this.#state === "errored") {
			throw this.#error;
		}

		if (this.#state === "open") {
			this.#queue = [];
			this.#ending = true;
			this.#finish();
			await this.#source.cancel?.(reason);
		}
	}

	get locked() {
		return this.#reader !== null;
	}

	/** 読み手を一つだけ作る。 */
	getReader({ mode } = {}) {
		if (mode === "byob") {
			throw new TypeError("BYOB readers are not supported");
		}

		if (this.#reader) {
			throw new TypeError("The stream is locked");
		}

		const stream = this;
		const active = () => {
			if (stream.#reader !== reader) {
				throw new TypeError("The reader is released");
			}
		};
		const reader = {
			closed: this.#closed.promise,
			async read() {
				active();
				return stream.#read();
			},
			async cancel(reason) {
				active();
				return stream.#cancel(reason);
			},
			releaseLock() {
				if (stream.#reader === reader) {
					stream.#reader = null;
				}
			},
		};

		this.#reader = reader;
		return reader;
	}

	async cancel(reason) {
		if (this.#reader) {
			throw new TypeError("The stream is locked");
		}

		return this.#cancel(reason);
	}

	/** 同じ内容を二つに分ける。 */
	tee() {
		const reader = this.getReader();
		const controllers = [];
		let reading = false;
		const pull = async () => {
			if (reading) {
				return;
			}

			reading = true;

			try {
				const { done, value } = await reader.read();

				for (const controller of controllers) {
					if (done) {
						controller.close();
					} else {
						controller.enqueue(value);
					}
				}
			} catch (error) {
				controllers.forEach((controller) => controller.error(error));
			} finally {
				reading = false;
			}
		};
		const branch = () => {
			let own;

			return new ReadableStream({
				start(controller) {
					own = controller;
					controllers.push(controller);
				},
				pull,
				cancel(reason) {
					controllers.splice(controllers.indexOf(own), 1);
					return controllers.length ? undefined : reader.cancel(reason);
				},
			});
		};

		return [branch(), branch()];
	}

	/** すべてを `target` に書き、終わったら閉じる。 */
	async pipeTo(target, { preventClose, preventAbort, preventCancel, signal } = {}) {
		const reader = this.getReader();
		const writer = target.getWriter();
		const stop = defer();
		const abort = () => stop.reject(signal.reason);

		signal?.addEventListener("abort", abort);

		if (signal?.aborted) {
			abort();
		}

		try {
			for (;;) {
				const { done, value } = await Promise.race([reader.read(), stop.promise]);

				if (done) {
					break;
				}

				await writer.ready;
				await writer.write(value);
			}

			if (!preventClose) {
				await writer.close();
			}
		} catch (error) {
			await Promise.allSettled([
				preventCancel ? undefined : reader.cancel(error),
				preventAbort ? undefined : writer.abort(error),
			]);
			throw error;
		} finally {
			signal?.removeEventListener("abort", abort);
			reader.releaseLock();
			writer.releaseLock();
		}
	}

	pipeThrough({ readable, writable }, options) {
		this.pipeTo(writable, options).catch(() => {});
		return readable;
	}

	async *values({ preventCancel = false } = {}) {
		const reader = this.getReader();
		let finished = false;

		try {
			for (;;) {
				const { done, value } = await reader.read();

				if (done) {
					finished = true;
					return;
				}

				yield value;
			}
		} catch (error) {
			finished = true;
			throw error;
		} finally {
			if (!finished && !preventCancel) {
				await reader.cancel();
			}

			reader.releaseLock();
		}
	}

	[Symbol.asyncIterator](options) {
		return this.values(options);
	}

	/** 配列や非同期の並びから作る。 */
	static from(source) {
		const items = (source[Symbol.asyncIterator] ?? source[Symbol.iterator]).call(source);

		return new ReadableStream({
			async pull(controller) {
				const { done, value } = await items.next();

				if (done) {
					controller.close();
				} else {
					controller.enqueue(await value);
				}
			},
			async cancel(reason) {
				await items.return?.(reason);
			},
		});
	}
}

class WritableStream {
	#sink;
	#writer = null;
	#state = "open";
	#error;
	#closed = defer();
	/** 書き込みを順に行うための、最後の処理。 */
	#last;
	#controller;

	constructor(sink = {}) {
		this.#sink = sink;
		this.#controller = { error: (error) => this.#fail(error) };
		this.#last = Promise.resolve(sink.start?.(this.#controller)).catch((error) => this.#fail(error));
	}

	#fail(error) {
		if (this.#state !== "errored" && this.#state !== "closed") {
			this.#state = "errored";
			this.#error = error;
			this.#closed.reject(error);
		}
	}

	/** 前の処理が終わってから行い、失敗したら以後の書き込みを止める。 */
	#queue(work) {
		const result = this.#last.then(async () => {
			if (this.#state === "errored") {
				throw this.#error;
			}

			try {
				return await work();
			} catch (error) {
				this.#fail(error);
				throw error;
			}
		});

		this.#last = result.catch(() => {});
		return result;
	}

	#close() {
		if (this.#state !== "open") {
			return Promise.reject(this.#error ?? new TypeError("The stream is closed"));
		}

		this.#state = "closing";
		return this.#queue(async () => {
			await this.#sink.close?.();
			this.#state = "closed";
			this.#closed.resolve();
		});
	}

	async #abort(reason) {
		if (this.#state === "open" || this.#state === "closing") {
			this.#fail(reason);
			await this.#sink.abort?.(reason);
		}
	}

	get locked() {
		return this.#writer !== null;
	}

	getWriter() {
		if (this.#writer) {
			throw new TypeError("The stream is locked");
		}

		const stream = this;
		const writer = {
			closed: this.#closed.promise,
			desiredSize: 1,
			get ready() {
				return stream.#last;
			},
			write(value) {
				if (stream.#state !== "open") {
					return Promise.reject(stream.#error ?? new TypeError("The stream is closed"));
				}

				return stream.#queue(() => stream.#sink.write?.(value, stream.#controller));
			},
			close: () => stream.#close(),
			abort: (reason) => stream.#abort(reason),
			releaseLock() {
				if (stream.#writer === writer) {
					stream.#writer = null;
				}
			},
		};

		this.#writer = writer;
		return writer;
	}

	close() {
		return this.#close();
	}

	abort(reason) {
		return this.#abort(reason);
	}
}

class TransformStream {
	/** 書いた値を `transform` に通して、読む側に送る。 */
	constructor(transformer = {}) {
		let output;
		const wait = { current: defer() };

		this.readable = new ReadableStream({
			start(controller) {
				output = controller;
			},
			pull() {
				wait.current.resolve();
			},
			cancel: (reason) => transformer.cancel?.(reason),
		}, { highWaterMark: 0 });
		/** 変換する側の失敗を、読む側にも伝える。 */
		const guard = async (work) => {
			try {
				await work();
			} catch (error) {
				output.error(error);
				throw error;
			}
		};
		const controller = {
			enqueue: (value) => output.enqueue(value),
			error: (error) => output.error(error),
			terminate: () => output.close(),
			get desiredSize() {
				return output.desiredSize;
			},
		};

		this.writable = new WritableStream({
			start() {
				const started = transformer.start?.(controller);

				return guard(() => started);
			},
			async write(value) {
				// 読む側が求めるまで、次の値を作らない。
				if (output.desiredSize < 0) {
					await wait.current.promise;
				}

				wait.current = defer();

				await guard(() => (transformer.transform
					? transformer.transform(value, controller) : controller.enqueue(value)));
			},
			async close() {
				await guard(() => transformer.flush?.(controller));

				try {
					output.close();
				} catch {
					// flush が既に閉じている。
				}
			},
			abort: (reason) => output.error(reason),
		});
	}
}

install({ ReadableStream, WritableStream, TransformStream });
