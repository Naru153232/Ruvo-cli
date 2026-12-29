// タブごとの履歴、モーダルの境界、画面の同一性と復元を管理する。
import { message } from "ruvo/messages";
import { match } from "ruvo/routes";
import type { Definition } from "ruvo/routes";

type SavedEntry = { path: string; modal: boolean };
export type Entry = SavedEntry & { key: number };
type Tab<T> = { name: string; stack: T[] };
export type Navigation = { selected: number; tabs: Tab<Entry>[] };
export type NavigationSnapshot = { version: 1; selected: number; tabs: Tab<SavedEntry>[] };
export type Action = "push" | "replace" | "present" | "select";

// バックグラウンドに残すツリーの数を、外から与えた履歴を含めて制限する。
const MAX_SCREENS = 128;
let nextKey = 1;

/** 同じパスを複数回開いても各画面の state を別々に保つ。 */
function entry(path: string, modal = false): Entry {
	return { path, modal, key: nextKey++ };
}

/** 最初のタブを開く。 */
export function start(path: string): Navigation {
	return { selected: 0, tabs: [{ name: path, stack: [entry(path)] }] };
}

/** 表示中のタブに属する画面を順番に返す。 */
export function stack(nav: Navigation): Entry[] {
	return nav.tabs[nav.selected].stack;
}

/** いま最前面にある画面を返す。 */
export function top(nav: Navigation): Entry {
	const screens = stack(nav);

	return screens[screens.length - 1];
}

/** 表示中のタブだけを差し替える。 */
function withStack(nav: Navigation, screens: Entry[]): Navigation {
	const tabs = nav.tabs.slice();

	tabs[nav.selected] = { ...tabs[nav.selected], stack: screens };
	return { ...nav, tabs };
}

/** これ以上画面を追加できないかを返す。 */
export function isFull(nav: Navigation): boolean {
	return nav.tabs.reduce((n, tab) => n + tab.stack.length, 0) >= MAX_SCREENS;
}

/** 新しい画面を追加できるか調べる。戻る操作と置き換えは上限にかかわらず可能。 */
function checkCapacity(nav: Navigation): void {
	if (isFull(nav)) {
		throw new RangeError(message("navigation.limit"));
	}
}

/** 追加、置換、モーダル表示またはタブ切り替え後の履歴を作る。 */
export function navigate(nav: Navigation, action: Action, path: string): Navigation {
	if (action === "select") {
		const selected = nav.tabs.findIndex((tab) => tab.name === path);

		if (selected === nav.selected) {
			return nav;
		}

		if (selected >= 0) {
			return { ...nav, selected };
		}

		checkCapacity(nav);
		return { selected: nav.tabs.length, tabs: [...nav.tabs, ...start(path).tabs] };
	}

	const screens = stack(nav);

	if (action === "replace") {
		// 直接リンクから本来の開始画面に置き換えた場合、タブの名前も合わせる。
		if (screens.length === 1 && !nav.tabs.some((tab) => tab.name === path)) {
			const tabs = nav.tabs.slice();

			tabs[nav.selected] = { name: path, stack: [entry(path)] };
			return { ...nav, tabs };
		}

		return withStack(nav, [...screens.slice(0, -1), entry(path, top(nav).modal)]);
	}

	checkCapacity(nav);
	return withStack(nav, [...screens, entry(path, action === "present")]);
}

/** モーダルからさらに進んだ場合も、直近のモーダルを開いた場所に戻る。 */
export function modalSteps(nav: Navigation): number {
	const screens = stack(nav);

	for (let i = screens.length - 1; i > 0; i--) {
		if (screens[i].modal) {
			return screens.length - i;
		}
	}

	return 0;
}

/** 開始画面は残して、指定した枚数だけ戻る。 */
export function back(nav: Navigation, steps: number): Navigation {
	const screens = stack(nav);

	if (steps < 1 || steps >= screens.length) {
		return nav;
	}

	return withStack(nav, screens.slice(0, -steps));
}

/** 履歴の複製を返す。画面内部の入力値やランタイムの識別子は保存しない。 */
export function snapshot(nav: Navigation): NavigationSnapshot {
	const tabs = nav.tabs.map(({ name, stack }) => ({
		name,
		stack: stack.map(({ path, modal }) => ({ path, modal })),
	}));

	return { version: 1, selected: nav.selected, tabs };
}

/** 保存データの各階層に対し、配列以外のオブジェクトであることを確認する。 */
function record(value: unknown): value is Record<string, unknown> {
	return !!value && typeof value === "object" && !Array.isArray(value);
}

/** 古い履歴、異なるバージョン、重複するタブや未登録のパスは一括で拒否する。 */
export function restore(
	source: unknown,
	routes: Definition[],
	previous?: Navigation,
): Navigation | undefined {
	if (!record(source) || source.version !== 1 || !Array.isArray(source.tabs)) {
		return;
	}

	const { selected, tabs } = source;

	if (typeof selected !== "number" || !Number.isInteger(selected)
		|| selected < 0 || selected >= tabs.length || tabs.length > MAX_SCREENS) {
		return;
	}

	const result: Tab<Entry>[] = [];
	let remaining = MAX_SCREENS;

	for (const tab of tabs) {
		if (!record(tab) || typeof tab.name !== "string" || !Array.isArray(tab.stack)) {
			return;
		}

		const name = match(routes, tab.name)?.path;

		if (!name || result.some((item) => item.name === name)) {
			return;
		}

		if (!tab.stack.length || tab.stack.length > remaining) {
			return;
		}

		remaining -= tab.stack.length;
		const saved = previous?.tabs.find((item) => item.name === name);
		const screens = readStack(tab.stack, routes, saved?.stack);

		if (!screens) {
			return;
		}

		result.push({ name, stack: screens });
	}

	return { selected, tabs: result };
}

/** 戻る・進むで共有する接頭部分の画面だけは同じインスタンスを再利用する。 */
function readStack(
	source: unknown[],
	routes: Definition[],
	previous?: Entry[],
): Entry[] | undefined {
	const result: Entry[] = [];
	let shared = true;

	for (const item of source) {
		if (!record(item) || typeof item.path !== "string" || typeof item.modal !== "boolean") {
			return;
		}

		if (!result.length && item.modal) {
			return;
		}

		const path = match(routes, item.path)?.path;

		if (!path) {
			return;
		}

		const old = shared ? previous?.[result.length] : undefined;

		if (old && old.path === path && old.modal === item.modal) {
			result.push(old);
		} else {
			shared = false;
			result.push(entry(path, item.modal));
		}
	}

	return result;
}
