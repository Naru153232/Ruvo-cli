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

/** 一度の操作で使い切る写しを作る。行を欠いた表や重複した ID は上書きしない。 */
function readRows<T>(text: string | null): Map<string, T> {
	const rows = new Map<string, T>();

	if (text === null) {
		return rows;
	}

	let data: unknown;

	try {
		// 桁あふれした数値は再保存時に null へ変わるので、入れ子でも受け付けない。
		data = JSON.parse(text, (_key, value: unknown): unknown => {
			if (typeof value === "number" && !Number.isFinite(value)) {
				throw new DeviceError("corrupt");
			}

			return value;
		});
	} catch {
		throw new DeviceError("corrupt");
	}

	if (!Array.isArray(data)) {
		throw new DeviceError("corrupt");
	}

	for (const row of data) {
		if (!Array.isArray(row) || row.length !== 2 || typeof row[0] !== "string" || !row[0]
			|| rows.has(row[0])) {
			throw new DeviceError("corrupt");
		}

		rows.set(row[0], row[1] as T);
	}

	return rows;
}

/** 順番待ちの Promise から前の結果やエラーへの参照を外す。 */
function release(): void {
	// 成功値も失敗理由も次の処理に渡さない。
}

/** 一つのファイルを読み書きする表を作る。 */
function createTable<T>(file: string, files: TextFileSystem): Table<T> {
	let queue = Promise.resolve();

	/** 同じ実行環境の依頼を直列化し、読み取りにもほかの実行環境の更新を反映する。 */
	function run<R>(work: (rows: Map<string, T>) => R, write = false): Promise<R> {
		const result = queue.then(async () => {
			// 再試行するのは行の追加・削除・消去だけ。利用者の検索関数は一度しか呼ばない。
			for (let attempt = 0; attempt < 16; attempt++) {
				const before = await files.readText(file);
				const rows = readRows<T>(before);
				const value = work(rows);

				if (!write) {
					return value;
				}

				const text = JSON.stringify([...rows]);

				if (before === text || (before === null && rows.size === 0)) {
					return value;
				}

				if (!files.compareAndSwapText) {
					// 以前からある独自の保存先には、同じ表からの書き込みを直列化して渡す。
					await files.writeText(file, text, { overwrite: true });
					return value;
				}

				if (await files.compareAndSwapText(file, before, text)) {
					return value;
				}
			}

			throw new DeviceError("busy");
		});

		queue = result.then(release, release);
		return result;
	}

	/** 条件に合う行を、指定の順に返す。 */
	function select(current: Map<string, T>, query: Query<T>): Row<T>[] {
		let found = [...current].map(([id, value]) => ({ id, value }));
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
				return current.get(id) ?? null;
			});
		},
		put(id, value) {
			// 呼び出した時点の内容を固定する。
			const json = JSON.stringify(value) as string | undefined;

			return run((current) => {
				checkId(id);

				if (json === undefined) {
					throw new DeviceError("invalid");
				}

				current.set(id, JSON.parse(json) as T);
			}, true);
		},
		delete(id) {
			return run((current) => {
				checkId(id);

				return current.delete(id);
			}, true);
		},
		find(query = {}) {
			return run((current) => select(current, query));
		},
		count(where) {
			return run((current) => (where ? select(current, { where }).length : current.size));
		},
		clear() {
			return run((current) => current.clear(), true);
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
