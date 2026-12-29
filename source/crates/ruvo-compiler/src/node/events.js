// Node.js の events のうち、npm の部品が使う範囲を用意する。
"use strict";

/** 名前ごとの受け取り手を持つ。関数なので、古い継承の書き方からも呼べる。 */
function EventEmitter() {
	this._events = Object.create(null);
}

/** 名前の受け取り手の一覧を返す。継承先が初期化を呼ばなくても使える。 */
function listOf(emitter, name) {
	if (!Object.prototype.hasOwnProperty.call(emitter, "_events") || !emitter._events) {
		emitter._events = Object.create(null);
	}

	return emitter._events[name] ?? [];
}

/** 受け取り手を足す。足す前に、`newListener` の受け取り手に知らせる。 */
function add(emitter, name, listener, first) {
	if (typeof listener !== "function") {
		throw new TypeError("The \"listener\" argument must be of type function");
	}

	if (listOf(emitter, "newListener").length) {
		emitter.emit("newListener", name, listener.listener ?? listener);
	}

	const list = listOf(emitter, name);

	emitter._events[name] = first ? [listener, ...list] : [...list, listener];
	return emitter;
}

/** 一度だけ呼ぶ関数で包む。 */
function wrapOnce(emitter, name, listener) {
	function wrapper(...args) {
		emitter.removeListener(name, wrapper);
		return listener.apply(emitter, args);
	}

	wrapper.listener = listener;
	return wrapper;
}

Object.assign(EventEmitter.prototype, {
	_events: undefined,
	on(name, listener) {
		return add(this, name, listener, false);
	},
	addListener(name, listener) {
		return add(this, name, listener, false);
	},
	prependListener(name, listener) {
		return add(this, name, listener, true);
	},
	once(name, listener) {
		return this.on(name, wrapOnce(this, name, listener));
	},
	prependOnceListener(name, listener) {
		return add(this, name, wrapOnce(this, name, listener), true);
	},
	off(name, listener) {
		return this.removeListener(name, listener);
	},
	/** 最後に足したものから、一つだけ外す。 */
	removeListener(name, listener) {
		const list = listOf(this, name);
		let at = list.length - 1;

		while (at >= 0 && list[at] !== listener && list[at].listener !== listener) {
			at--;
		}

		if (at >= 0) {
			this._events[name] = list.filter((_, index) => index !== at);

			if (!this._events[name].length) {
				delete this._events[name];
			}

			if (listOf(this, "removeListener").length) {
				this.emit("removeListener", name, listener);
			}
		}

		return this;
	},
	/** 名前を指定しなければ、すべての受け取り手を外す。 */
	removeAllListeners(name) {
		listOf(this, "");

		if (name === undefined) {
			this._events = Object.create(null);
		} else {
			delete this._events[name];
		}

		return this;
	},
	/** 受け取り手を順に呼ぶ。受け手のいない error は例外にする。 */
	emit(name, ...args) {
		const list = listOf(this, name);

		if (name === "error" && !list.length) {
			throw args[0] instanceof Error ? args[0] : new Error(`Unhandled error. (${args[0]})`);
		}

		for (const listener of list) {
			listener.apply(this, args);
		}

		return list.length > 0;
	},
	listeners(name) {
		return listOf(this, name).map((item) => item.listener ?? item);
	},
	rawListeners(name) {
		return [...listOf(this, name)];
	},
	listenerCount(name) {
		return listOf(this, name).length;
	},
	eventNames() {
		listOf(this, "");
		return Reflect.ownKeys(this._events);
	},
	/** 上限の警告は出さないので、指定は受け付けるだけにする。 */
	setMaxListeners() {
		return this;
	},
	getMaxListeners() {
		return EventEmitter.defaultMaxListeners;
	},
});

EventEmitter.EventEmitter = EventEmitter;
EventEmitter.defaultMaxListeners = 10;
EventEmitter.setMaxListeners = () => {};
EventEmitter.listenerCount = (emitter, name) => emitter.listenerCount(name);
/** 次の一回を待つ。待つ間の error は失敗にする。 */
EventEmitter.once = (emitter, name) => new Promise((resolve, reject) => {
	if (typeof emitter.addEventListener === "function") {
		emitter.addEventListener(name, (...args) => resolve(args), { once: true });
		return;
	}

	const fail = (error) => {
		emitter.removeListener(name, done);
		reject(error);
	};
	const done = (...args) => {
		emitter.removeListener("error", fail);
		resolve(args);
	};

	emitter.once(name, done);

	if (name !== "error") {
		emitter.once("error", fail);
	}
});

module.exports = EventEmitter;
