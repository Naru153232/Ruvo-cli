// ホーム画面などのウィジェットを登録し、文字と色だけの要素を送る。
import { Fragment, Suspended, jsx } from "ruvo/jsx-runtime";
import type { Child, Component, ElementProps, VNode } from "ruvo/jsx-runtime";
import { DeviceError, byteLength, host, submit, task } from "ruvo/operation";
import type { DeviceTask } from "ruvo/operation";
import { diffProps } from "ruvo/props";
import { runAll, untracked } from "ruvo/reactive";
import type { Provided, Scope } from "ruvo/reactive";
import type { Hooks, Pass, Phases } from "ruvo/runtime";
import { effect, releaseEffect, runComponent } from "ruvo/state";

const MAX_BYTES = 64 * 1024;

/** 評価をまたいで残す、部品1つ分の状態。 */
type Mounted = { type: unknown; hooks: Hooks; scope: Scope };

/** 部品の木の中での場所と、その部品。 */
type Tree = Map<string, Mounted>;

/** 要素を作る命令と、この依頼の中だけで使う番号。 */
type Snapshot = {
	ops: unknown[][];
	nextId: number;
	/** 前の評価と今の評価の部品。 */
	before: Tree;
	after: Tree;
	/** 中身が決まった後に行う処理。 */
	phases: Phases;
	providers: Map<Scope, Provided>;
	/** `<WidgetElement>` ごとの名前と中身。置けない所では持たない。 */
	widgets?: Map<string, string>;
};

/** 空の記録を作る。`before` を渡すと、同じ場所の部品の state と effect を引き継ぐ。 */
function createSnapshot(
	before: Tree = new Map(), providers: Map<Scope, Provided> = new Map(),
): Snapshot {
	const phases: Phases = { publish: [], detach: [], attach: [], cleanups: [], effects: [] };

	return { ops: [], nextId: 1, before, after: new Map(), phases, providers };
}

/** 部品を呼び出して中身の番号を集める。画面の状態や描画には触れない。 */
function append(snapshot: Snapshot, child: Child, scope: Scope | null, place: string): number[] {
	if (child === null || child === undefined || typeof child === "boolean") {
		return [];
	}

	if (Array.isArray(child)) {
		return child.flatMap((item, index) => {
			// キーがあれば、並べ替えても同じ部品の state を使う。
			const key = typeof item === "object" && item !== null && "key" in item ? item.key : null;
			const name = key === null || key === undefined ? index : `${typeof key}:${key}`;

			return append(snapshot, item, scope, `${place}/${name}`);
		});
	}

	if (typeof child !== "object") {
		const id = snapshot.nextId++;

		snapshot.ops.push(["text", id, String(child)]);
		return [id];
	}

	if ((child.type as unknown) === Fragment) {
		return append(snapshot, child.props.children, scope, `${place}/f`);
	}

	if ((child.type as unknown) === WidgetElement) {
		appendWidget(snapshot, child, scope, place);
		return [];
	}

	if (typeof child.type === "function") {
		return appendComponent(snapshot, child, scope, place);
	}

	return [appendElement(snapshot, child, scope, place)];
}

/** 部品を呼び出す。同じ場所に同じ部品があれば、前の state と effect を使う。 */
function appendComponent(
	snapshot: Snapshot, node: VNode, parent: Scope | null, place: string,
): number[] {
	const here = `${place}/c`;
	const found = snapshot.before.get(here);
	const previous = found?.type === node.type ? found : undefined;
	// Provider の値を子孫が読めるよう、部品ごとに範囲を作る。
	const scope: Scope = previous?.scope.parent === parent
		? previous.scope : { parent, dependencies: new Map() };
	const work: Array<[keyof Phases, () => void]> = [];
	const component = node.type as unknown as Component<any>;
	const { rendered, hooks } = runComponent(
		component, node.props, previous?.hooks ?? new Map(), false, work, scope, snapshot.providers,
	);

	snapshot.after.set(here, { type: node.type, hooks, scope });
	const ids = append(snapshot, rendered, scope, here);

	// 画面と同じく、子の effect の後に親の effect を実行する。
	for (const [phase, run] of work) {
		snapshot.phases[phase].push(run);
	}

	return ids;
}

/** 組み込みの要素を作り、属性と子を加える。 */
function appendElement(
	snapshot: Snapshot, node: VNode, scope: Scope | null, place: string,
): number {
	const id = snapshot.nextId++;

	snapshot.ops.push(["create", id, node.type]);
	// 普段の画面と同じ変換を使う。ここで使われるのは命令の配列だけ。
	diffProps({ ops: snapshot.ops } as unknown as Pass, id, {}, node.props);

	for (const child of append(snapshot, node.props.children, scope, `${place}/${node.type}`)) {
		snapshot.ops.push(["insert", id, child, null]);
	}

	return id;
}

/** 1 つのウィジェットを作る。失敗しても、ほかのウィジェットは更新する。 */
function appendWidget(
	snapshot: Snapshot, node: VNode, scope: Scope | null, place: string,
): void {
	const { name, children } = node.props as unknown as WidgetElementProps;
	const { widgets } = snapshot;

	if (!widgets) {
		throw new Error("<WidgetElement> cannot be inside another <WidgetElement>");
	}

	const here = `${place}/w:${name}`;
	const inner = createSnapshot(snapshot.before, snapshot.providers);

	try {
		if (widgets.has(name)) {
			throw new Error("The same name is used by another <WidgetElement>");
		}

		widgets.set(name, encode(inner, children, scope, here));
	} catch (error) {
		fail(`Widget ${name}`, error);

		// 失敗した評価は捨て、前の中身と state、effect を残す。
		for (const [key, mounted] of snapshot.before) {
			if (key.startsWith(`${here}/`)) {
				snapshot.after.set(key, mounted);
			}
		}

		return;
	}

	inner.after.forEach((mounted, key) => snapshot.after.set(key, mounted));

	for (const phase of Object.keys(inner.phases) as Array<keyof Phases>) {
		snapshot.phases[phase].push(...inner.phases[phase]);
	}
}

/** 中身を、Engine に渡す文字列にする。 */
function encode(
	snapshot: Snapshot, content: Child, scope: Scope | null = null, place = "",
): string {
	const input = JSON.stringify(build(snapshot, content, scope, place));

	if (byteLength(input, MAX_BYTES) > MAX_BYTES) {
		throw new DeviceError("too_large");
	}

	return input;
}

/** 中身を、一番外側の番号と命令の列にする。 */
function build(
	snapshot: Snapshot, content: Child, scope: Scope | null = null, place = "",
): { root: number; ops: unknown[][] } {
	const roots = append(snapshot, content, scope, place);

	if (roots.length !== 1) {
		throw new DeviceError("invalid");
	}

	return { root: roots[0]!, ops: snapshot.ops };
}

/** 日時ごとの中身の上限。Engine と合わせる。 */
const MAX_STEPS = 64;
const MAX_TIMELINE_BYTES = 256 * 1024;

/** 日時ごとの中身を、日時の順の一つの依頼にする。 */
function encodeTimeline(entries: WidgetTimelineEntry[]): string {
	if (entries.length === 0) {
		throw new DeviceError("invalid");
	}

	if (entries.length > MAX_STEPS) {
		throw new DeviceError("too_large");
	}

	const sorted = entries.map(({ date, content }) => {
		const time = date instanceof Date ? date.getTime() : date;

		if (!Number.isFinite(time)) {
			throw new DeviceError("invalid");
		}

		return { date: time, ...build(createSnapshot(), content) };
	}).sort((a, b) => a.date - b.date);
	const now = Date.now();
	const current = Math.max(0, sorted.filter((entry) => entry.date <= now).length - 1);
	const input = JSON.stringify({ current, entries: sorted });

	if (byteLength(input, MAX_TIMELINE_BYTES) > MAX_TIMELINE_BYTES) {
		throw new DeviceError("too_large");
	}

	return input;
}

/** 組み立てた中身を保存し、置かれているものを描き直す。 */
function send(
	name: string, encoded: () => string, method: "update" | "timeline" = "update",
): DeviceTask<void> {
	return task<void>((finish, fail) => {
		const engine = host();

		if (!engine?.hostInfo?.widgets) {
			throw new DeviceError("unavailable");
		}

		if (typeof name !== "string") {
			throw new DeviceError("invalid");
		}

		return submit(engine, "widget", [method, name, encoded()], { finish: () => finish(), fail });
	});
}

/** その日時から出す中身。 */
export type WidgetTimelineEntry = { date: Date | number; content: Child };

export type WidgetLinkProps = ElementProps["view"] & { href: string; children?: Child };

/**
 * 押すと `href` でアプリを開く枠 (iOS と macOS)。小さいウィジェットでは、
 * 一番外側に置いたものだけが効く。
 */
export const WidgetLink: Component<WidgetLinkProps> = ({ href, ...props }) =>
	jsx("view", { ...props, ruvoHref: href } as ElementProps["view"]);

export const Widgets = {
	/** このアプリがウィジェットを持ち、端末も対応しているか。開発版は iOS だけ対応する。 */
	isAvailable(): boolean {
		return !!host()?.hostInfo?.widgets;
	},
	/**
	 * 名前を指定して中身を差し替える。アプリを閉じても最後の中身が残る。
	 * 使えるのは View と Text、それらを組み合わせた部品。押すとアプリが開く。
	 */
	update(name: string, content: Child): DeviceTask<void> {
		return send(name, () => encode(createSnapshot(), content));
	},
	/**
	 * 日時ごとの中身をまとめて送る。iOS と macOS では、アプリを閉じていても
	 * その日時に OS が切り替える。Android は、送った時点の中身を出し続ける。
	 */
	updateTimeline(name: string, entries: WidgetTimelineEntry[]): DeviceTask<void> {
		return send(name, () => encodeTimeline(entries), "timeline");
	},
};

/** ビルドのときに OS へ登録するので、`name`、`kind`、`title`、`size` は固定の文字列で書く。 */
export type WidgetElementProps = {
	/** 英小文字で始まる 40 文字以内の英小文字、数字、ハイフン。公開後は変えない。 */
	name: string;
	/** WidgetKit の種類。同じ種類を複数の大きさで登録できる。省略時は name。 */
	kind?: string;
	/** ウィジェットを選ぶ画面に出る名前。60 文字まで。 */
	title: string;
	/** 最初の大きさ。既定は `small`。 */
	size?: "small" | "medium" | "large";
	/** 表示する中身。一番外側の要素は1つにする。 */
	children?: Child;
};

/** ホーム画面のウィジェット1つ。`registerWidget()` に渡す部品から、必要な数だけ返す。 */
export const WidgetElement: Component<WidgetElementProps> = () => {
	// 登録した部品の中では呼び出さずに読み取る。ここに来るのは画面に置いたときだけ。
	throw new Error("Use <WidgetElement> in a component passed to registerWidget()");
};

/** 画面を止めずに、ウィジェットだけの失敗を知らせる。 */
function report(source: string, error: unknown): void {
	console.error(`${source}:`, error);
}

/** 評価の失敗を扱う。読み込み待ちなら、終わったときに評価し直す。 */
function fail(source: string, error: unknown): void {
	if (error instanceof Suspended) {
		error.wait();
	} else {
		report(source, error);
	}
}

/** 同時に頼む数。残りの受付枠は、ほかの端末の機能に空けておく。 */
const MAX_SENDING = 32;

/** まだ送っていない中身。同じ名前は新しいものだけを残す。 */
const waiting = new Map<string, string>();
let sending = 0;

/**
 * 変わったものを、前の結果を待たずにまとめて送る。一つずつ待つと、Engine が一度の処理で
 * 受け取る回数を超えた分が、次の操作まで残ってしまう。
 */
function sendAll(): void {
	for (const [name, input] of waiting) {
		if (sending >= MAX_SENDING) {
			return;
		}

		waiting.delete(name);
		sending++;
		void send(name, () => input)
			.catch((error) => report(`Widget ${name}`, error))
			.then(() => {
				sending--;
				sendAll();
			});
	}
}

/** なくなった部品と入れ替わった部品の、effect の後片付けを予約する。 */
function unmount(snapshot: Snapshot): void {
	for (const [place, { hooks }] of snapshot.before) {
		const kept = snapshot.after.get(place)?.hooks;

		for (const [name, hook] of hooks) {
			if (hook.kind === "effect" && kept?.get(name) !== hook) {
				releaseEffect(snapshot.phases, hook);
			}
		}
	}
}

/** 部品を動かし続け、読んだ state が変わるたびに、中身が変わったウィジェットだけを送る。 */
function start(component: Component): void {
	const sent = new Map<string, string>();
	let mounted: Tree = new Map();

	effect(() => {
		const widgets = new Map<string, string>();
		const snapshot = { ...createSnapshot(mounted), widgets };

		try {
			const root = { type: component as never, props: {}, key: null };

			if (append(snapshot, root, null, "").length > 0) {
				throw new Error("Write every element inside <WidgetElement>");
			}
		} catch (error) {
			// 失敗した評価は捨て、前の中身と effect を残す。
			fail("registerWidget()", error);
			return;
		}

		unmount(snapshot);
		mounted = snapshot.after;

		for (const [name, input] of widgets) {
			if (input !== sent.get(name)) {
				sent.set(name, input);
				waiting.set(name, input);
			}
		}

		sendAll();
		const { publish, detach, attach, cleanups, effects } = snapshot.phases;
		const errors: unknown[] = [];

		// effect が読む state で、中身まで作り直さない。
		untracked(() => runAll([...publish, ...detach, ...attach, ...cleanups, ...effects], errors));
		errors.forEach((error) => report("registerWidget()", error));
	});
}

/**
 * ホーム画面のウィジェットを登録する。`render()` を呼ぶファイルの直下に書く。
 * 渡すのは `<WidgetElement>` を返す部品で、画面と別に動き続け、state の変化で送り直す。
 * ウィジェットを使えない環境では、部品を呼び出さない。
 */
export function registerWidget(component: Component): void {
	// ほかのファイルの読み込みと最初の画面を先に終わらせる。
	void Promise.resolve().then(() => {
		if (Widgets.isAvailable()) {
			start(component);
		}
	});
}
