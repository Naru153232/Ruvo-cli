// Node.js の stream。読み書きの流れ、つなぎ合わせ、終わりの通知を用意する。
"use strict";
const { Buffer } = require("ruvo-node:buffer");
const EventEmitter = require("ruvo-node:events");
const { StringDecoder } = require("ruvo-node:string_decoder");

const later = (work) => queueMicrotask(work);

/** 古い書き方の `Stream.call(this)` でも継承できる、共通の土台。 */
function Stream() {
	EventEmitter.call(this);
}

Object.setPrototypeOf(Stream.prototype, EventEmitter.prototype);

/** 届いた値を `target` に書く。書き切れなければ、空くまで読むのを止める。 */
Stream.prototype.pipe = function (target, options) {
	const source = this;
	const write = (chunk) => {
		if (target.write(chunk) === false) {
			source.pause?.();
		}
	};
	const resume = () => source.resume?.();
	const end = () => target.end();

	source.on("data", write);
	target.on("drain", resume);

	if (options?.end !== false) {
		source.on("end", end);
	}

	(source._pipes ??= []).push({ target, stop() {
		source.removeListener("data", write);
		source.removeListener("end", end);
		target.removeListener("drain", resume);
	} });
	target.emit("pipe", source);
	return target;
};

/** 一度だけ片付け、`error` と `close` を知らせる。 */
function destroy(error, callback) {
	if (this.destroyed) {
		return this;
	}

	this.destroyed = true;
	this.errored = error ?? null;
	const finish = (failure) => later(() => {
		const reason = failure ?? error;

		callback?.(reason);

		if (reason && !callback) {
			this.emit("error", reason);
		}

		this.closed = true;
		this.emit("close");
	});

	this._destroy(error ?? null, finish);
	return this;
}

/** 読む側の初期値を置く。 */
function initReadable(stream, options = {}) {
	stream._readable = {
		queue: [], flowing: null, ended: false, finished: false, reading: false, scheduled: false,
		decoder: null, encoding: null,
		objectMode: Boolean(options.objectMode || options.readableObjectMode),
		limit: options.readableHighWaterMark ?? options.highWaterMark
			?? (options.objectMode || options.readableObjectMode ? 16 : 65536),
	};
	stream.readable = true;
	stream.destroyed ??= false;

	if (typeof options.read === "function") {
		stream._read = options.read;
	}

	if (options.encoding) {
		stream.setEncoding(options.encoding);
	}

	shared(stream, options);
}

/** 読む側と書く側に共通の指定を反映する。 */
function shared(stream, options) {
	if (typeof options.destroy === "function") {
		stream._destroy = options.destroy;
	}

	options.signal?.addEventListener("abort", () => stream.destroy(options.signal.reason), { once: true });

	if (typeof options.construct === "function") {
		options.construct.call(stream, (error) => error && stream.destroy(error));
	}
}

function Readable(options) {
	if (!(this instanceof Readable)) {
		return new Readable(options);
	}

	Stream.call(this);
	initReadable(this, options);
}

Object.setPrototypeOf(Readable.prototype, Stream.prototype);
Object.setPrototypeOf(Readable, Stream);

/** たまっている量。オブジェクトは件数で数える。 */
function amount(state) {
	return state.objectMode ? state.queue.length
		: state.queue.reduce((sum, chunk) => sum + chunk.length, 0);
}

/** 余裕があれば、次の値を頼む。 */
function fill(stream) {
	const state = stream._readable;

	if (!state.reading && !state.ended && !stream.destroyed && amount(state) < state.limit) {
		state.reading = true;

		try {
			stream._read(state.limit);
		} catch (error) {
			stream.destroy(error);
		}
	}
}

/** 流している間は `data`、そうでなければ `readable` を知らせる。 */
function flow(stream) {
	const state = stream._readable;

	if (state.scheduled) {
		return;
	}

	state.scheduled = true;
	later(() => {
		state.scheduled = false;

		while (state.flowing && state.queue.length && !stream.destroyed) {
			stream.emit("data", state.queue.shift());
		}

		if (stream.destroyed) {
			return;
		}

		if (!state.flowing && (state.queue.length || state.ended) && !state.finished) {
			stream.emit("readable");
		}

		finishReading(stream);

		if (state.flowing || stream.listenerCount("readable")) {
			fill(stream);
		}
	});
}

/** 最後まで渡したら `end` を一度だけ知らせる。 */
function finishReading(stream) {
	const state = stream._readable;

	if (state.ended && !state.queue.length && !state.finished && (state.flowing || state.asked)) {
		state.finished = true;
		stream.readable = false;
		stream.readableEnded = true;
		stream.emit("end");

		if (stream.autoDestroy !== false && (!stream._writable || stream._writable.finished)) {
			stream.destroy();
		}
	}
}

const readable = {
	_read() {
		throw new Error("The _read() method is not implemented");
	},
	_destroy(error, callback) {
		callback(error);
	},
	destroy,
	/** 値を一つ送る。null は終わりを表す。 */
	push(chunk, encoding) {
		return add(this, chunk, encoding, false);
	},
	unshift(chunk, encoding) {
		return add(this, chunk, encoding, true);
	},
	/** 流れていないときに、たまった値を取り出す。 */
	read(size) {
		const state = this._readable;

		state.asked = true;

		if (size === 0 || !state.queue.length) {
			fill(this);

			if (state.ended && !state.queue.length) {
				later(() => finishReading(this));
			}

			return null;
		}

		let chunk;

		if (state.objectMode) {
			chunk = state.queue.shift();
		} else {
			const all = typeof state.queue[0] === "string" ? state.queue.join("") : Buffer.concat(state.queue);

			if (size > all.length && !state.ended) {
				fill(this);
				return null;
			}

			chunk = size === undefined ? all : all.slice(0, size);
			state.queue = chunk.length < all.length ? [all.slice(chunk.length)] : [];
		}

		flow(this);
		return chunk;
	},
	on(name, listener) {
		EventEmitter.prototype.on.call(this, name, listener);

		if (name === "data" && this._readable.flowing !== false) {
			this.resume();
		} else if (name === "readable") {
			this._readable.flowing = false;
			flow(this);
			fill(this);
		}

		return this;
	},
	resume() {
		this._readable.flowing = true;
		flow(this);
		return this;
	},
	pause() {
		this._readable.flowing = false;
		return this;
	},
	isPaused() {
		return this._readable.flowing === false;
	},
	setEncoding(encoding) {
		this._readable.decoder = new StringDecoder(encoding);
		this._readable.encoding = encoding;
		return this;
	},
	unpipe(target) {
		this._pipes = (this._pipes ?? []).filter((pipe) => {
			if (target && pipe.target !== target) {
				return true;
			}

			pipe.stop();
			pipe.target.emit("unpipe", this);
			return false;
		});
		return this;
	},
	/** 古い形のストリームの値を取り込む。 */
	wrap(source) {
		source.on("data", (chunk) => {
			if (!this.push(chunk)) {
				source.pause?.();
			}
		});
		source.on("end", () => this.push(null));
		source.on("error", (error) => this.destroy(error));
		this._read = () => source.resume?.();
		return this;
	},
	async *[Symbol.asyncIterator]() {
		let wake = () => {};
		let failure = null;
		const notify = () => wake();

		this.on("readable", notify);
		this.on("end", notify);
		this.on("close", notify);
		this.on("error", (error) => {
			failure = error;
			notify();
		});

		try {
			for (;;) {
				const chunk = this.destroyed && !this._readable.queue.length ? null : this.read();

				if (chunk !== null) {
					yield chunk;
				} else if (failure) {
					throw failure;
				} else if (this._readable.finished || this.destroyed) {
					return;
				} else {
					await new Promise((resolve) => { wake = resolve; });
				}
			}
		} finally {
			this.destroy();
		}
	},
};

/** `push` と `unshift` の共通部分。続けて送ってよければ true。 */
function add(stream, value, encoding, first) {
	const state = stream._readable;

	state.reading = false;

	if (value === null) {
		const rest = state.decoder?.end();

		if (rest) {
			state.queue.push(rest);
		}

		state.ended = true;
		flow(stream);
		return false;
	}

	if (state.ended && !first) {
		stream.destroy(new Error("stream.push() after EOF"));
		return false;
	}

	let chunk = value;

	if (!state.objectMode) {
		chunk = typeof chunk === "string" ? Buffer.from(chunk, encoding) : Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
		chunk = state.decoder ? state.decoder.write(chunk) : chunk;
	}

	if (state.objectMode || chunk.length) {
		state.queue[first ? "unshift" : "push"](chunk);
	}

	flow(stream);
	return amount(state) < state.limit;
}

const readableGetters = {
	readableFlowing: (stream) => stream._readable?.flowing ?? null,
	readableObjectMode: (stream) => stream._readable?.objectMode ?? false,
	readableHighWaterMark: (stream) => stream._readable?.limit,
	readableLength: (stream) => (stream._readable ? amount(stream._readable) : 0),
	readableEncoding: (stream) => stream._readable?.encoding ?? null,
};

/** 書く側の初期値を置く。 */
function initWritable(stream, options = {}) {
	stream._writable = {
		queue: [], busy: false, ending: false, finished: false, corked: 0, size: 0, waiting: false,
		objectMode: Boolean(options.objectMode || options.writableObjectMode),
		decode: options.decodeStrings !== false,
		encoding: options.defaultEncoding ?? "utf8",
		limit: options.writableHighWaterMark ?? options.highWaterMark
			?? (options.objectMode || options.writableObjectMode ? 16 : 65536),
	};
	stream.writable = true;
	stream.destroyed ??= false;

	for (const name of ["write", "writev", "final"]) {
		if (typeof options[name] === "function") {
			stream[`_${name}`] = options[name];
		}
	}

	shared(stream, options);
}

function Writable(options) {
	if (!(this instanceof Writable)) {
		return new Writable(options);
	}

	Stream.call(this);
	initWritable(this, options);
}

Object.setPrototypeOf(Writable.prototype, Stream.prototype);
Object.setPrototypeOf(Writable, Stream);
// Duplex も書く側として扱う。
Object.defineProperty(Writable, Symbol.hasInstance, {
	value(value) {
		return Function.prototype[Symbol.hasInstance].call(this, value)
			|| (this === Writable && Boolean(value?._writable));
	},
});

/** 一件ずつ順に書く。 */
function drain(stream) {
	const state = stream._writable;

	if (state.busy || state.corked || stream.destroyed) {
		return;
	}

	const item = state.queue.shift();

	if (!item) {
		finishWriting(stream);
		return;
	}

	state.busy = true;
	let called = false;
	const done = (error) => later(() => {
		if (called) {
			return;
		}

		called = true;
		state.busy = false;
		state.size -= item.size;
		item.callback?.(error ?? null);

		if (error) {
			stream.destroy(error);
			return;
		}

		if (state.waiting && state.size === 0) {
			state.waiting = false;
			stream.emit("drain");
		}

		drain(stream);
	});

	try {
		if (stream._write) {
			stream._write(item.chunk, item.encoding, done);
		} else {
			stream._writev([{ chunk: item.chunk, encoding: item.encoding }], done);
		}
	} catch (error) {
		done(error);
	}
}

/** すべて書き終えたら `finish` を一度だけ知らせる。 */
function finishWriting(stream) {
	const state = stream._writable;

	if (!state.ending || state.finished || state.finalizing) {
		return;
	}

	state.finalizing = true;
	const done = (error) => later(() => {
		if (error) {
			stream.destroy(error);
			return;
		}

		state.finished = true;
		stream.writableFinished = true;
		stream.emit("finish");

		if (stream.autoDestroy !== false && (!stream._readable || stream._readable.finished)) {
			stream.destroy();
		}
	});

	if (stream._final) {
		stream._final(done);
	} else {
		done();
	}
}

const writable = {
	_destroy(error, callback) {
		callback(error);
	},
	destroy,
	write(value, encoding, callback) {
		const state = this._writable;
		const done = typeof encoding === "function" ? encoding : callback;
		let name = typeof encoding === "string" ? encoding : state.encoding;

		if (value === null) {
			throw new TypeError("May not write null values to stream");
		}

		if (state.ending || this.destroyed) {
			const error = Object.assign(new Error("write after end"), { code: "ERR_STREAM_WRITE_AFTER_END" });

			later(() => done?.(error));
			this.destroy(error);
			return false;
		}

		let chunk = value;

		if (!state.objectMode && typeof chunk === "string" && state.decode) {
			chunk = Buffer.from(chunk, name);
			name = "buffer";
		} else if (!state.objectMode && typeof chunk !== "string" && !Buffer.isBuffer(chunk)) {
			chunk = Buffer.from(chunk);
			name = "buffer";
		} else if (!state.objectMode && typeof chunk !== "string") {
			name = "buffer";
		}

		const size = state.objectMode ? 1 : chunk.length;

		state.size += size;
		state.queue.push({ chunk, encoding: name, callback: done, size });
		drain(this);
		const more = state.size < state.limit;

		state.waiting ||= !more;
		return more;
	},
	end(chunk, encoding, callback) {
		const done = [chunk, encoding, callback].find((value) => typeof value === "function");
		const state = this._writable;

		if (chunk !== null && chunk !== undefined && typeof chunk !== "function") {
			this.write(chunk, typeof encoding === "string" ? encoding : undefined);
		}

		if (done) {
			if (state.finished) {
				later(done);
			} else {
				this.once("finish", done);
			}
		}

		if (!state.ending) {
			state.ending = true;
			state.corked = 0;
			this.writable = false;
			this.writableEnded = true;
			drain(this);
		}

		return this;
	},
	cork() {
		this._writable.corked++;
	},
	uncork() {
		this._writable.corked = Math.max(0, this._writable.corked - 1);
		drain(this);
	},
	setDefaultEncoding(encoding) {
		this._writable.encoding = encoding;
		return this;
	},
};

const writableGetters = {
	writableObjectMode: (stream) => stream._writable?.objectMode ?? false,
	writableHighWaterMark: (stream) => stream._writable?.limit,
	writableLength: (stream) => stream._writable?.size ?? 0,
	writableNeedDrain: (stream) => stream._writable?.waiting ?? false,
	writableCorked: (stream) => stream._writable?.corked ?? 0,
};

/** 列挙されない形で、手続きと調べるための値を足す。 */
function extend(prototype, methods, getters) {
	for (const name of Reflect.ownKeys(methods)) {
		Object.defineProperty(prototype, name, { value: methods[name], writable: true, configurable: true });
	}

	for (const [name, get] of Object.entries(getters)) {
		Object.defineProperty(prototype, name, {
			get() {
				return get(this);
			},
			configurable: true,
		});
	}
}

extend(Readable.prototype, { ...readable, addListener: readable.on }, readableGetters);
extend(Writable.prototype, writable, writableGetters);
/** 書くだけのストリームからは読めない。 */
Writable.prototype.pipe = function () {
	this.emit("error", new Error("Cannot pipe, not readable"));
};

function Duplex(options) {
	if (!(this instanceof Duplex)) {
		return new Duplex(options);
	}

	Stream.call(this);
	initReadable(this, options);
	initWritable(this, options);
	this.allowHalfOpen = options?.allowHalfOpen !== false;

	if (!this.allowHalfOpen) {
		this.once("end", () => this.end());
	}
}

Object.setPrototypeOf(Duplex.prototype, Readable.prototype);
Object.setPrototypeOf(Duplex, Readable);
extend(Duplex.prototype, writable, writableGetters);

function Transform(options) {
	if (!(this instanceof Transform)) {
		return new Transform(options);
	}

	Duplex.call(this, options);

	for (const name of ["transform", "flush"]) {
		if (typeof options?.[name] === "function") {
			this[`_${name}`] = options[name];
		}
	}
}

Object.setPrototypeOf(Transform.prototype, Duplex.prototype);
Object.setPrototypeOf(Transform, Duplex);
Object.assign(Transform.prototype, {
	_transform() {
		throw new Error("The _transform() method is not implemented");
	},
	/** 読む側が受け取るまで、次の書き込みを待たせる。 */
	_write(chunk, encoding, callback) {
		this._transform(chunk, encoding, (error, value) => {
			if (error) {
				callback(error);
				return;
			}

			if (value !== null && value !== undefined) {
				this.push(value);
			}

			if (amount(this._readable) < this._readable.limit) {
				callback();
			} else {
				this._held = callback;
			}
		});
	},
	_read() {
		const held = this._held;

		this._readable.reading = false;
		this._held = null;
		held?.();
	},
	_final(callback) {
		const done = (error, value) => {
			if (error) {
				callback(error);
				return;
			}

			if (value !== null && value !== undefined) {
				this.push(value);
			}

			this.push(null);
			callback();
		};

		if (this._flush) {
			this._flush(done);
		} else {
			done();
		}
	},
});

function PassThrough(options) {
	if (!(this instanceof PassThrough)) {
		return new PassThrough(options);
	}

	Transform.call(this, options);
}

Object.setPrototypeOf(PassThrough.prototype, Transform.prototype);
Object.setPrototypeOf(PassThrough, Transform);
/** 値を変えずに通す。 */
PassThrough.prototype._transform = function (chunk, _encoding, callback) {
	callback(null, chunk);
};

/** 読み書きのどちらも終わるか、失敗したら一度だけ知らせる。監視をやめる関数を返す。 */
function finished(stream, options, callback) {
	const done = typeof options === "function" ? options : callback;
	const { readable: reads = true, writable: writes = true } = typeof options === "object" && options ? options : {};
	let reading = reads && Boolean(stream._readable) && !stream._readable.finished;
	let writing = writes && Boolean(stream._writable) && !stream._writable.finished;
	let told = false;
	const tell = (error) => {
		if (!told) {
			told = true;
			stop();
			done.call(stream, error);
		}
	};
	const check = () => {
		if (!reading && !writing) {
			tell();
		}
	};
	const handlers = {
		end() {
			reading = false;
			check();
		},
		finish() {
			writing = false;
			check();
		},
		error: tell,
		close() {
			const early = Object.assign(new Error("Premature close"), { code: "ERR_STREAM_PREMATURE_CLOSE" });

			tell(reading || writing ? (stream.errored ?? early) : undefined);
		},
	};
	const stop = () => {
		for (const [name, handler] of Object.entries(handlers)) {
			stream.removeListener(name, handler);
		}
	};

	for (const [name, handler] of Object.entries(handlers)) {
		stream.on(name, handler);
	}

	if ((stream._readable || stream._writable) && !reading && !writing) {
		later(() => tell());
	}

	return stop;
}

/** 値の並びや関数も含めて順につなぎ、失敗したらすべてを片付ける。 */
function pipeline(...args) {
	const callback = typeof args[args.length - 1] === "function" && args.length > 1 ? args.pop() : () => {};
	const list = (args.length === 1 && Array.isArray(args[0]) ? args[0] : args)
		.filter((item) => typeof item.pipe === "function" || typeof item.write === "function"
			|| typeof item === "function" || typeof item[Symbol.asyncIterator] === "function"
			|| typeof item[Symbol.iterator] === "function");
	const streams = [];

	for (const item of list) {
		if (typeof item === "function") {
			const input = streams[streams.length - 1];

			streams.push(Readable.from(input ? item(input) : item()));
		} else {
			const isStream = typeof item.pipe === "function" || typeof item.write === "function";
			const stream = isStream ? item : Readable.from(item);

			streams[streams.length - 1]?.pipe(stream);
			streams.push(stream);
		}
	}

	let left = streams.length;
	let failure = null;

	for (const [index, stream] of streams.entries()) {
		finished(stream, { readable: index < streams.length - 1, writable: index > 0 }, (error) => {
			left--;

			if (error && !failure) {
				failure = error;
				// 片付けで届く失敗は、既に知らせるものと同じなので無視する。
				streams.forEach((other) => {
					other.on("error", () => {});
					other.destroy?.();
				});
				callback(error);
			} else if (!left && !failure) {
				callback();
			}
		});
	}

	return streams[streams.length - 1];
}

/** 配列、非同期の並び、文字列から作る。 */
Readable.from = (source, options) => {
	const whole = typeof source === "string" || source instanceof Uint8Array;
	const items = whole ? [source][Symbol.iterator]()
		: (source[Symbol.asyncIterator] ?? source[Symbol.iterator]).call(source);

	return new Readable({
		objectMode: !whole,
		...options,
		async read() {
			try {
				const { done, value } = await items.next();

				this.push(done ? null : await value);
			} catch (error) {
				this.destroy(error);
			}
		},
		destroy(error, callback) {
			Promise.resolve(items.return?.()).then(() => callback(error), callback);
		},
	});
};
/** ブラウザの形のストリームを読む。 */
Readable.fromWeb = (stream, options) => Readable.from(stream, { objectMode: false, ...options });

Object.assign(Stream, {
	Stream, Readable, Writable, Duplex, Transform, PassThrough, finished, pipeline,
	isReadable: (stream) => Boolean(stream?._readable && !stream._readable.finished && !stream.destroyed),
	promises: {
		pipeline: (...args) => new Promise((resolve, reject) => {
			const hasOptions = args.length > 1 && Object.getPrototypeOf(args[args.length - 1]) === Object.prototype;

			pipeline(...(hasOptions ? args.slice(0, -1) : args), (error) => (error ? reject(error) : resolve()));
		}),
		finished: (stream, options) => new Promise((resolve, reject) => {
			finished(stream, options ?? {}, (error) => (error ? reject(error) : resolve()));
		}),
	},
});

module.exports = Stream;
