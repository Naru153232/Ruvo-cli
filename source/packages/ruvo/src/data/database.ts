// ruvo/database。アプリ内に JSON の行を保存し、キーの取り出しと簡単な検索をする。
// 表ごとに一つのファイルを使うので、`FileSystem` が使える環境で動く。
import { FileSystem } from "ruvo/files";
import type { TextFileSystem } from "ruvo/files";
import { DeviceError } from "ruvo/operation";

export type Query<T> = {
	/** 残す行。 */
	where?: (row: T, id: string) => boolean;
	/** 並べ替える項目。省略すると追加した順。 */
	orderBy?: keyof T & string;
	descending?: boolean;
	offset?: number;
	limit?: number;
};

export type Row<T> = { id: string; value: T };

export type Table<T> = {
	/** なければ null。返す値は毎回新しい複製。 */
	get(id: string): Promise<T | null>;
	/** 追加するか置き換える。 */
	put(id: string, value: T): Promise<void>;
	/** 消した行があれば true。 */
	delete(id: string): Promise<boolean>;
	find(query?: Query<T>): Promise<Row<T>[]>;
	count(where?: Query<T>["where"]): Promise<number>;
	clear(): Promise<void>;
};

export type Database = {
	/** 同じ名前には同じ表を返す。 */
	table<T>(name: string): Table<T>;
};

const NAME = /^[A-Za-z0-9_-]{1,40}$/;

/** 保存先ごとの表。同じファイルを二つの写しで書き換えないようにする。 */
const tables = new WeakMap<TextFileSystem, Map<string, Table<unknown>>>();

/** 行の ID を確かめる。 */
function checkId(id: string): void {
	if (typeof id !== "string" || !id) {
		throw new DeviceError("invalid");
	}
}

/** 項目の値を比べる。値がない行は後ろに置く。 */
function compare(a: unknown, b: unknown): number {
	if (a === b) {
		return 0;
	}

	if (a === undefined || a === null) {
		return 1;
	}

	if (b === undefined || b === null) {
		return -1;
	}

	return (a as number | string) < (b as number | string) ? -1 : 1;
}

/** 一つのファイルを読み書きする表を作る。 */
function createTable<T>(file: string, files: TextFileSystem): Table<T> {
	/** 行ごとの JSON。呼び出し側の変更が保存内容に混ざらないようにする。 */
	let rows: Map<string, string> | undefined;
	/** 操作は一つずつ順番に行う。 */
	let queue: Promise<unknown> = Promise.resolve();

	/** 初回だけファイルを読む。 */
	async function load(): Promise<Map<string, string>> {
		if (rows) {
			return rows;
		}

		const text = await files.readText(file);
		const next = new Map<string, string>();

		if (text !== null) {
			let data: unknown;

			try {
				data = JSON.parse(text);
			} catch {
				throw new DeviceError("corrupt");
			}

			if (!Array.isArray(data)) {
				throw new DeviceError("corrupt");
			}

			for (const item of data) {
				if (!Array.isArray(item) || typeof item[0] !== "string") {
					throw new DeviceError("corrupt");
				}

				next.set(item[0], JSON.stringify(item[1]));
			}
		}

		rows = next;
		return next;
	}

	/** 保存に成功してから、手元の行を差し替える。 */
	async function save(next: Map<string, string>): Promise<void> {
		const body = [...next].map(([id, json]) => `[${JSON.stringify(id)},${json}]`);

		await files.writeText(file, `[${body.join(",")}]`, { overwrite: true });
		rows = next;
	}

	/** 前の操作の成否に関係なく、順番に実行する。 */
	function run<R>(work: (current: Map<string, string>) => R | Promise<R>): Promise<R> {
		const result = queue.then(async () => work(await load()));

		queue = result.catch(() => {});
		return result;
	}

	/** 条件に合う行を、指定の順に返す。 */
	function select(current: Map<string, string>, query: Query<T>): Row<T>[] {
		let found = [...current].map(([id, json]) => ({ id, value: JSON.parse(json) as T }));
		const { where, orderBy, descending, offset = 0, limit } = query;

		if (where) {
			found = found.filter((row) => where(row.value, row.id));
		}

		if (orderBy !== undefined) {
			found.sort((a, b) => compare(a.value?.[orderBy], b.value?.[orderBy]));
		}

		if (descending) {
			found.reverse();
		}

		if (descending && orderBy !== undefined) {
			// 逆順にしても、値のない行は後ろに置く。
			const missing = (row: Row<T>) => row.value?.[orderBy] === undefined || row.value[orderBy] === null;

			found = [...found.filter((row) => !missing(row)), ...found.filter(missing)];
		}

		return found.slice(offset, limit === undefined ? undefined : offset + limit);
	}

	return {
		get(id) {
			return run((current) => {
				checkId(id);
				const json = current.get(id);

				return json === undefined ? null : (JSON.parse(json) as T);
			});
		},
		put(id, value) {
			// 呼び出した時点の内容を固定する。
			const json = JSON.stringify(value) as string | undefined;

			return run(async (current) => {
				checkId(id);

				if (json === undefined) {
					throw new DeviceError("invalid");
				}

				await save(new Map(current).set(id, json));
			});
		},
		delete(id) {
			return run(async (current) => {
				checkId(id);

				if (!current.has(id)) {
					return false;
				}

				const next = new Map(current);

				next.delete(id);
				await save(next);
				return true;
			});
		},
		find(query = {}) {
			return run((current) => select(current, query));
		},
		count(where) {
			return run((current) => (where ? select(current, { where }).length : current.size));
		},
		clear() {
			return run(() => save(new Map()));
		},
	};
}

/**
 * データベースを開く。`files` を省くとアプリの保存領域を使う。
 * 表一つの上限は `FileSystem` の文字列の上限(256 KiB)。秘密の値は保存しない。
 */
export function openDatabase(name: string, files: TextFileSystem = FileSystem): Database {
	if (!NAME.test(name)) {
		throw new DeviceError("invalid");
	}

	return {
		table<T>(table: string): Table<T> {
			if (!NAME.test(table)) {
				throw new DeviceError("invalid");
			}

			let open = tables.get(files);

			if (!open) {
				tables.set(files, (open = new Map()));
			}

			const file = `db-${name}.${table}.json`;
			let found = open.get(file) as Table<T> | undefined;

			if (!found) {
				found = createTable<T>(file, files);
				open.set(file, found as Table<unknown>);
			}

			return found;
		},
	};
}
