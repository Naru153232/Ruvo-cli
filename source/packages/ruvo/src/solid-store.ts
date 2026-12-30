// npm の部品とアプリが `solid-js/store` から読む名前を、Ruvo の機能で用意する。
// Solid の実装は含まない。更新のたびに変わった所を写した新しい値を作る。
// 入れ子の値を変数に取り出すと、その時点の値のままになる。
import { untracked } from "ruvo/reactive";
import * as hooks from "ruvo/state";

type Container = Record<PropertyKey, any>;

/** 中をたどって写せる、配列か普通のオブジェクトか。 */
function isPlain(value: unknown): value is Container {
	if (Array.isArray(value)) {
		return true;
	}

	if (typeof value !== "object" || value === null) {
		return false;
	}

	const prototype = Object.getPrototypeOf(value);

	return prototype === Object.prototype || prototype === null;
}

/** 浅い写しを作る。 */
function copy<T extends Container>(value: T): T {
	return (Array.isArray(value) ? [...value] : { ...value }) as T;
}

/** 深い写しを作る。`produce` が書き換えてよい値にする。 */
function deepCopy(value: any): any {
	if (!isPlain(value)) {
		return value;
	}

	const result = copy(value);

	for (const name of Object.keys(result)) {
		result[name] = deepCopy(result[name]);
	}

	return result;
}

/** 新しい値を作る。オブジェクトを同じ形の値に入れるときは、重ねる。 */
function assign(previous: unknown, next: unknown, path: unknown[]): unknown {
	const value = typeof next === "function" ? next(previous, path) : next;

	if (isPlain(previous) && isPlain(value) && !Array.isArray(value) && value !== previous) {
		const merged = copy(previous);

		for (const [name, item] of Object.entries(value)) {
			if (item === undefined) {
				delete merged[name];
			} else {
				merged[name] = item;
			}
		}

		return merged;
	}

	return value;
}

/** 道筋の一区切りが指す名前の一覧。 */
function keysOf(target: Container, part: any): PropertyKey[] {
	if (Array.isArray(part)) {
		return part;
	}

	if (typeof part === "function") {
		return Object.keys(target)
			.map((name) => Array.isArray(target) ? Number(name) : name)
			.filter((name) => part(target[name], name));
	}

	if (Array.isArray(target) && typeof part === "object" && part !== null) {
		const { from = 0, to = target.length - 1, by = 1 } = part;
		const found: number[] = [];

		for (let index = from; index <= to; index += by) {
			found.push(index);
		}

		return found;
	}

	return [part];
}

/** 道筋の先を更新した値を返す。 */
function update(current: any, parts: any[], path: unknown[]): any {
	const [part, ...rest] = parts;

	if (parts.length === 1) {
		return assign(current, part, path);
	}

	if (!isPlain(current)) {
		return current;
	}

	const result = copy(current);

	for (const name of keysOf(current, part)) {
		result[name as string] = update(current[name as string], rest, [...path, name]);
	}

	return result;
}

/** いつも最新の値を読む、読み取り専用の見た目。 */
function view<T extends Container>(initial: T, latest: () => T): T {
	const target = (Array.isArray(initial) ? [] : {}) as T;

	return new Proxy(target, {
		get: (_, name) => latest()[name as string],
		has: (_, name) => name in latest(),
		ownKeys: () => Reflect.ownKeys(latest()),
		getOwnPropertyDescriptor: (_, name) => {
			const found = Reflect.getOwnPropertyDescriptor(latest(), name);

			// 配列の `length` は、元の入れ物と同じ指定にする必要がある。
			if (found && !(Array.isArray(target) && name === "length")) {
				found.configurable = true;
			}

			return found;
		},
		set: () => false,
		deleteProperty: () => false,
	});
}

export type SetStoreFunction = (...path: any[]) => void;

/** 値と、その一部を更新する関数を返す。 */
export function createStore<T extends Container>(initial: T): [T, SetStoreFunction] {
	const cell = hooks.state(initial);
	const set: SetStoreFunction = (...parts) => untracked(() => {
		cell.value = update(cell.value, parts, []) as T;
	});

	return [view(initial, () => cell.value), set];
}

/** 値を直接書き換える形で、次の値を作る。 */
export function produce<T>(change: (draft: T) => void): (value: T) => T {
	return (value) => {
		const draft = deepCopy(value) as T;

		change(draft);

		return draft;
	};
}

/** 受け取った値で丸ごと置き換える。 */
export function reconcile<T>(next: T): () => T {
	return () => next;
}

/** `store` の今の値を、普通のオブジェクトとして取り出す。 */
export function unwrap<T>(value: T): T {
	return deepCopy(value) as T;
}
