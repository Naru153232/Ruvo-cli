// 仮想ツリーを前回と比べ、差分を commit の ops にする。
import { message } from "ruvo/messages";
import { ErrorBoundary, Fragment, Suspended, Suspense } from "ruvo/jsx-runtime";
import type { Child, ElementHandle, ElementRef, Memoized, PartTable, Style, VNode } from "ruvo/jsx-runtime";
import { observe, outdated, raise, read, retain, runAll, settle, unwatch, watch } from "ruvo/reactive";
import type { Dependencies, Reads, Scope } from "ruvo/reactive";
import { diffProps, styleText } from "ruvo/props";
import { command, runtime, setFlush } from "ruvo/runtime";
import type { EffectCell, Hooks, Instance, Pass, State, StateCell, Work } from "ruvo/runtime";
import { runComponent, state } from "ruvo/state";

/** `measure` の答え。`pageX` と `pageY` は画面の左上からの位置。 */
type MeasuredRect = {
	x: number;
	y: number;
	width: number;
	height: number;
	pageX: number;
	pageY: number;
};

type Group = Extract<Instance, { kind: "group" }>;

/** 予約された範囲と、そこへたどる祖先を集める。 */
function createPass(full: boolean): Pass {
	// 読んだ計算値の結果が変わらない範囲は、評価し直さない。
	if (!full) {
		for (const scope of [...outdated]) {
			settle(scope);
		}
	}

	const stale = new Set(outdated);
	const path = new Set<Scope>();

	for (const scope of stale) {
		let above = scope.parent;

		while (above && !path.has(above)) {
			path.add(above);
			above = above.parent;
		}
	}

	return {
		ops: [],
		detach: [],
		attach: [],
		cleanups: [],
		effects: [],
		full,
		stale,
		path,
		scope: runtime.scope,
		evaluated: [],
		released: [],
	};
}

/**
 * 差分を commit する。コンポーネントが例外を出せば何も変えない。
 * 状態の変更では依存する範囲だけを、render とコードの保存では全体を評価する。
 */
export function flush(full = true): void {
	runtime.dirty = false;
	const pass = createPass(full);

	if (!full && !pass.stale.size) {
		return;
	}

	const old = runtime.tree;
	let tree: Instance;

	if (full || !old || pass.stale.has(runtime.scope)) {
		tree = track(pass, runtime.scope, true, () => reconcile(pass, old, runtime.element));
	} else {
		tree = revisit(pass, old);
	}

	const wrapper = placeRoot(pass, old, tree);

	if (old && !sameKind(old, toVNode(runtime.element))) {
		collectCleanups(pass, old);
	}

	if (pass.ops.length) {
		runtime.engine!.commit(pass.ops);
	}

	runtime.tree = tree;
	runtime.wrapper = wrapper;
	pass.released.forEach(unwatch);

	for (const [scope, dependencies, reads] of pass.evaluated) {
		if (watch(scope, dependencies, reads)) {
			runtime.dirty = true;
		}
	}

	const errors: unknown[] = [];

	runAll([...pass.detach, ...pass.attach, ...pass.cleanups, ...pass.effects], errors);
	raise(errors);
}

/**
 * 画面の根を決める。Engine の根は要素一つなので、部品が何も返さないとき、文字列だけのとき、
 * 複数の子を返すときは `view` で囲む。囲んだ要素の番号を返す。
 */
function placeRoot(pass: Pass, old: Instance | null, tree: Instance): number | null {
	const before = old ? hostIds(old) : [];
	const next = hostIds(tree);
	const previous = runtime.wrapper ?? null;
	let wrapper: number | null = null;

	if (next.length !== 1 || hasText(tree)) {
		wrapper = previous ?? runtime.nextId++;

		if (previous === null) {
			pass.ops.push(["create", wrapper, "view"]);
		}

		placeChildren(pass, wrapper, previous === null ? [] : before, next);

		if (previous === null) {
			pass.ops.push(["root", wrapper]);
		}
	} else if (previous !== null || before[0] !== next[0]) {
		// 囲みの中にあった要素も、根にすると親から外れる。
		pass.ops.push(["root", next[0]]);
	}

	const stale = new Set(before);

	for (const id of next) {
		stale.delete(id);
	}

	if (stale.size) {
		// root を自分で差し替えたコンポーネントは、古い root を削除済み。
		for (const [op, id] of pass.ops) {
			if (op === "remove") {
				stale.delete(id as number);
			}
		}
	}

	for (const id of stale) {
		pass.ops.push(["remove", id]);
	}

	if (previous !== null && wrapper === null) {
		pass.ops.push(["remove", previous]);
	}

	return wrapper;
}

/** 要素の外側に文字列があるかを返す。 */
function hasText(instance: Instance): boolean {
	return instance.kind === "text" || (instance.kind === "group" && instance.children.some(hasText));
}

/**
 * 範囲の評価中に読んだ状態を記録する。失敗したときは、表示中の範囲の購読に加える。
 * まだ画面にない範囲の依存は、それを表示しようとした親に渡す。
 */
function track(pass: Pass, scope: Scope, shown: boolean, work: () => Instance): Instance {
	const dependencies: Dependencies = new Map();
	const reads: Reads = { direct: new Set(), derived: new Map() };

	try {
		const { value } = observe(work, dependencies, reads);

		pass.evaluated.push([scope, dependencies, reads]);

		return value;
	} catch (error) {
		if (shown) {
			retain(scope, dependencies);
		} else {
			for (const source of dependencies.keys()) {
				read(source);
			}
		}

		throw error;
	}
}

/**
 * 入力欄を含むコンポーネントを予約する。値が状態でない変数でも、変更を受け付けなかった
 * 場合でも表示を合わせられるよう、祖先をすべて評価して現在の値と比べ直す。
 */
export function recheck(id: number): void {
	/** 目的のノードを含む枝の範囲だけを予約する。 */
	function find(instance: Instance): boolean {
		if (instance.kind === "empty") {
			return false;
		}

		if (instance.kind !== "group" && instance.id === id) {
			return true;
		}

		if (instance.kind === "text" || !instance.children.some(find)) {
			return false;
		}

		if (instance.kind === "group" && instance.scope) {
			instance.scope.reads = undefined;
			outdated.add(instance.scope);
		}

		return true;
	}

	if (!runtime.tree || !find(runtime.tree)) {
		return;
	}

	runtime.scope.reads = undefined;
	outdated.add(runtime.scope);
	runtime.dirty = true;
}

/** 子の指定を要素、文字列、空のいずれかにする。 */
function toVNode(child: Child): VNode | string | null {
	if (child === null || child === undefined || typeof child === "boolean") {
		return null;
	}

	if (typeof child === "string" || typeof child === "number" || typeof child === "bigint") {
		return String(child);
	}

	// 配列は 1 つの枠として扱い、長さが変わっても兄弟がずれないようにする。
	if (Array.isArray(child)) {
		return { type: Fragment, props: { children: child }, key: null };
	}

	const type = typeof child === "object" ? typeof child.type : "";

	if (type !== "string" && type !== "function" && type !== "symbol") {
		throw new Error(invalidChild(child));
	}

	return child;
}

/** 子に置けない値について、何を渡したかと直し方を説明する。 */
function invalidChild(child: unknown): string {
	if (typeof child === "function") {
		const name = child.name || "App";

		return message("render.function", name, name, name);
	}

	if (typeof child !== "object" || child === null) {
		return message("render.primitive", typeof child);
	}

	if ("type" in child && "props" in child) {
		return message("render.element_type", child.type === null ? "null" : typeof child.type);
	}

	const kind = Object.prototype.toString.call(child).slice(8, -1);
	const keys = Object.keys(child);
	const shown = keys.slice(0, 5).join(", ") + (keys.length > 5 ? ", …" : "");
	const fields = message("render.object_keys", shown || message("render.object_none"));

	return message("render.object", kind === "Object" ? fields : kind);
}

/** モジュールが再評価されても、コンポーネントの同一性は保つ。 */
const identity = (type: unknown) =>
	(typeof type === "function" && (type as { $$ruvo?: string }).$$ruvo) || type;

/** 前回のインスタンスを再利用できるか。 */
function sameKind(previous: Instance, node: VNode | string | null): boolean {
	if (node === null) {
		return previous.kind === "empty";
	}

	if (typeof node === "string") {
		return previous.kind === "text";
	}

	return (
		(previous.kind === "host" || previous.kind === "group") &&
		identity(previous.type) === identity(node.type) &&
		previous.key === node.key
	);
}

/**
 * 同じ組み込み要素の末端だけを再利用する。オブジェクトと関数は内部の変更や
 * 購読の有無を判断できない。アクセサーも通常の差分処理で読み取る。
 */
function reuseLeaf(
	pass: Pass,
	before: Extract<Instance, { kind: "host" }>,
	props: VNode["props"],
): Instance | null {
	if (before.type === "input" || before.children.length !== 1) {
		return null;
	}

	const child = before.children[0];

	if (child.kind !== "text" && child.kind !== "empty") {
		return null;
	}

	if (Object.getPrototypeOf(props) !== Object.prototype) {
		return null;
	}

	const names = Object.getOwnPropertyNames(props);

	if (names.length !== Object.keys(before.props).length) {
		return null;
	}

	let text: string | number | undefined;

	for (const name of names) {
		const own = Object.getOwnPropertyDescriptor(props, name);

		if (!own?.enumerable || !("value" in own)) {
			return null;
		}

		const value = own.value;

		if (typeof value === "function" || (typeof value === "object" && value !== null)) {
			return null;
		}

		if (!Object.hasOwn(before.props, name)) {
			return null;
		}

		if (Object.is(value, before.props[name])) {
			continue;
		}

		if (name !== "children" || child.kind !== "text") {
			return null;
		}

		if (typeof value !== "string" && typeof value !== "number") {
			return null;
		}

		text = value;
	}

	if (text === undefined) {
		return before;
	}

	// 属性と並びは同じなので、既存のテキストノードだけを更新する。
	const children = [reconcile(pass, child, text)];

	return { ...before, props: { ...props }, children };
}

/**
 * 同じ文字や数などと、同じ参照の関数だけを渡す場合に true を返す。オブジェクトは中身の変更を
 * 判断できない。アクセサーは前回と異なる値を返し得るため、どちらにあっても評価する。
 */
function sameProps(before: VNode["props"], props: VNode["props"]): boolean {
	if (Object.getPrototypeOf(props) !== Object.prototype) {
		return false;
	}

	const names = Reflect.ownKeys(props);

	if (names.length !== Reflect.ownKeys(before).length) {
		return false;
	}

	return names.every((name) => {
		const old = Object.getOwnPropertyDescriptor(before, name);
		const own = Object.getOwnPropertyDescriptor(props, name)!;

		if (!old || !("value" in old) || !("value" in own)) {
			return false;
		}

		if (typeof own.value === "object" && own.value !== null) {
			return false;
		}

		return Object.is(own.value, old.value);
	});
}

/** `memo` の部品は指定の比べ方を使い、ほかは [`sameProps`] で比べる。 */
function unchanged(type: Memoized, before: VNode["props"], props: VNode["props"]): boolean {
	return type.$$memo ? type.$$memo(before, props) : sameProps(before, props);
}

type PartMap = NonNullable<Scope["parts"]>;

/** 部分の指定を一度でも使ったか。使わないアプリでは祖先をたどらない。 */
let styled = false;

/** 祖先の部品が指定した、部分ごとの指定。 */
function inheritedParts(scope: Scope | null): PartMap | undefined {
	for (; scope; scope = scope.parent) {
		if (scope.parts) {
			return scope.parts;
		}
	}

	return undefined;
}

/** 二つの `style` をつなぐ。後ろを優先する。 */
function joinStyle(own: Style | undefined, given: Style): Style {
	if (own === undefined) {
		return given;
	}

	if (typeof own === "object" && typeof given === "object") {
		return { ...own, ...given };
	}

	return `${styleText(own)}; ${styleText(given)}`;
}

/** クラスが一致する部分の指定を、要素の属性に足す。 */
function applyParts(props: VNode["props"], parts: PartMap): void {
	if (typeof props.class !== "string") {
		return;
	}

	for (const name of props.class.split(" ")) {
		const part = parts[name];

		if (!part) {
			continue;
		}

		if (part.class) {
			props.class = `${props.class} ${part.class}`;
		}

		if (part.style !== undefined) {
			props.style = joinStyle(props.style, part.style as Style);
		}
	}
}

/**
 * 部品の `classNames` と `styles` を範囲に記録し、部品に渡さない属性を除く。
 * 同じ部品を入れ子にしたとき、外側の指定は内側に届かない。
 */
function takeParts(pass: Pass, node: VNode, scope: Scope, shown: boolean): VNode["props"] {
	const { $$parts: table, $$native: native } = node.type as PartTable;

	if (!table) {
		return node.props;
	}

	const { classNames, styles } = node.props;
	const own: PartMap = {};

	for (const [slot, name] of Object.entries(table)) {
		if (classNames?.[slot] || styles?.[slot] !== undefined) {
			own[name] = { class: classNames?.[slot], style: styles?.[slot] };
		}
	}

	const used = Object.keys(own).length > 0;
	const key = used ? JSON.stringify(own) : undefined;

	pass.restyle ||= shown && key !== scope.partsKey;
	scope.partsKey = key;
	styled ||= used;

	const inherited = styled ? inheritedParts(scope.parent) : undefined;

	if (inherited || used) {
		const merged: PartMap = { ...inherited };

		Object.values(table).forEach((name) => delete merged[name]);
		scope.parts = Object.assign(merged, own);
	} else {
		delete scope.parts;
	}

	if (classNames === undefined && styles === undefined) {
		return node.props;
	}

	const props = Object.defineProperties({}, Object.getOwnPropertyDescriptors(node.props)) as
		VNode["props"];

	delete props.classNames;
	delete props.styles;

	// OS の部品の中には指定が届かないので、Ruvo が描く。
	if (native && used) {
		Object.defineProperty(props, "native", { value: false, enumerable: true });
	}

	return props;
}

/** コンポーネントを呼び出し、その要素の getter も含めて読んだ状態を記録する。 */
function evaluate(pass: Pass, node: VNode, before: Group | null): Instance {
	const outer = pass.scope;
	const scope: Scope = before?.scope ?? { parent: outer, dependencies: new Map() };

	pass.scope = scope;

	const restyle = pass.restyle;
	const given = takeParts(pass, node, scope, before !== null);

	const instance = track(pass, scope, before !== null, () => {
		const old: Hooks = before?.hooks ?? new Map();
		// 同じ識別子で関数が別物なら、ファイルが編集されている。
		const reloaded = before !== null && before.type !== node.type;
		const component = node.type as (props: any) => Child;
		const work: Work = [];
		const { hooks, rendered } = runComponent(component, given, old, reloaded, work, scope);
		const children = reconcileList(pass, before?.children ?? [], [rendered]);

		// なくなった、または編集前の effect を片付ける。
		for (const [name, hook] of old) {
			if (hook.kind === "effect" && hooks.get(name) !== hook) {
				stopEffect(pass, hook);
			}

			if (hook.kind === "state" && (reloaded || hooks.get(name) !== hook)) {
				const cancel = runtime.motion?.cleanup(hook);

				if (cancel) {
					pass.cleanups.push(cancel);
				}
			}
		}

		// 子の effect と `ref` が済んでから、親の effect を実行する。
		for (const [phase, run] of work) {
			pass[phase].push(run);
		}

		return { kind: "group", type: node.type, key: node.key, hooks, children, node, scope };
	});

	pass.scope = outer;
	pass.restyle = restyle;

	return instance;
}

/** 使わなくなった effect の後片付けを予約する。 */
function stopEffect(pass: Pass, cell: EffectCell): void {
	if (cell.cleanup) {
		pass[cell.layout ? "detach" : "cleanups"].push(cell.cleanup);
	}
}

type Failure = { error: unknown } | null;

/** 途中で失敗した評価が加えた操作を取り消すための位置。 */
function mark(pass: Pass): () => void {
	const { ops, detach, attach, cleanups, effects, evaluated, released, scope } = pass;
	const lists = [ops, detach, attach, cleanups, effects, evaluated, released];
	const lengths = lists.map((list) => list.length);

	return () => {
		lists.forEach((list, i) => {
			list.length = lengths[i]!;
		});
		pass.scope = scope;
	};
}

/**
 * 子の描画で例外が出たら、その子の操作を取り消して代わりの表示にする。
 * `reset` を呼ぶまで子は作り直さない。`partial` は、子の中の予約だけを評価する場合。
 */
function boundary(pass: Pass, node: VNode, before: Group | null, partial = false): Instance {
	const outer = pass.scope;
	const scope: Scope = before?.scope ?? { parent: outer, dependencies: new Map() };
	const found = before?.hooks.get("failure");
	const failure = found?.kind === "state"
		? (found as unknown as State<Failure>)
		: state<Failure>(null);
	const hooks: Hooks = new Map([["failure", failure as unknown as StateCell]]);
	const { fallback, onError, children: content } = node.props;

	/** 失敗を消して、子を最初から作り直す。 */
	const reset = (): void => {
		failure.value = null;
	};

	/** 代わりの表示を作る。ここで投げた例外は、外側の境界に届く。 */
	const recover = (error: unknown): Instance[] =>
		reconcileList(pass, before?.children ?? [], [
			{ type: Fragment, props: { children: fallback(error, reset) }, key: "ruvo-fallback" },
		]);

	/** 子を作り、失敗したら代わりの表示に切り替える。 */
	const guard = (work: () => Instance[]): Instance[] => {
		const restore = mark(pass);

		try {
			return work();
		} catch (error) {
			// 読み込み待ちは失敗ではないため、外側の Suspense に届ける。
			if (error instanceof Suspended) {
				throw error;
			}

			restore();
			failure.value = { error };
			onError?.(error);
			return recover(error);
		}
	};

	pass.scope = scope;

	let instance: Instance;

	if (partial && before) {
		const children = guard(() => before.children.map((child) => revisit(pass, child)));

		instance = children.every((child, i) => child === before.children[i])
			? before
			: { ...before, children };
	} else {
		instance = track(pass, scope, before !== null, () => {
			const failed = failure.value;
			const children = failed
				? recover(failed.error)
				: guard(() => reconcileList(pass, before?.children ?? [], [content]));

			return { kind: "group", type: node.type, key: node.key, hooks, children, node, scope };
		});
	}

	pass.scope = outer;

	return instance;
}

/**
 * 子が読み込みを待つ間は `fallback` を表示する。評価のたびに子を作り直して試すため、
 * 読み込みが終われば子に切り替わる。待つ間に外れた子の state は残らない。
 */
function suspense(pass: Pass, node: VNode, before: Group | null): Instance {
	const outer = pass.scope;
	const scope: Scope = before?.scope ?? { parent: outer, dependencies: new Map() };

	pass.scope = scope;

	const instance = track(pass, scope, before !== null, () => {
		const previous = before?.children ?? [];
		const restore = mark(pass);
		let children: Instance[];

		try {
			children = reconcileList(pass, previous, [node.props.children]);
		} catch (error) {
			if (!(error instanceof Suspended)) {
				throw error;
			}

			restore();
			pass.scope = scope;
			error.wait();
			children = reconcileList(pass, previous, [
				{ type: Fragment, props: { children: node.props.fallback }, key: "ruvo-loading" },
			]);
		}

		const hooks: Hooks = new Map();

		return { kind: "group", type: node.type, key: node.key, hooks, children, node, scope };
	});

	pass.scope = outer;

	return instance;
}

/** 要素の指定が変わらない部分から、予約された範囲だけを探して評価する。 */
function revisit(pass: Pass, instance: Instance): Instance {
	if (instance.kind === "empty" || instance.kind === "text") {
		return instance;
	}

	if (instance.kind === "group" && instance.scope) {
		if (pass.stale.has(instance.scope)) {
			return instance.node.type === ErrorBoundary
				? boundary(pass, instance.node, instance)
				: instance.node.type === Suspense
					? suspense(pass, instance.node, instance)
					: evaluate(pass, instance.node, instance);
		}

		if (!pass.path.has(instance.scope)) {
			return instance;
		}

		// 子が読み込み待ちになった通知を依存に残せるよう、Suspense は全体を比べる。
		if (instance.node.type === Suspense) {
			return suspense(pass, instance.node, instance);
		}

		// 子だけを評価する場合の例外も受け止める。
		if (instance.node.type === ErrorBoundary) {
			return boundary(pass, instance.node, instance, true);
		}
	}

	const before = instance.children;
	const children = before.map((child) => revisit(pass, child));

	if (children.every((child, i) => child === before[i])) {
		return instance;
	}

	if (instance.kind === "host" && !sameOrder(before, children)) {
		placeChildren(pass, instance.id, before.flatMap(hostIds), children.flatMap(hostIds));
	}

	return { ...instance, children };
}

/** 前回と次の指定を比べてインスタンスを作る。 */
function reconcile(pass: Pass, previous: Instance | null, child: Child): Instance {
	const node = toVNode(child);
	const old = previous && sameKind(previous, node) ? previous : null;

	if (node === null) {
		return old ?? { kind: "empty" };
	}

	if (typeof node === "string") {
		if (old?.kind === "text") {
			if (old.text === node) {
				return old;
			}

			pass.ops.push(["setText", old.id, node]);
			return { kind: "text", id: old.id, text: node };
		}

		const id = runtime.nextId++;

		pass.ops.push(["text", id, node]);
		return { kind: "text", id, text: node };
	}

	if (typeof node.type !== "string") {
		const before = old?.kind === "group" ? old : null;

		if (node.type === ErrorBoundary) {
			return boundary(pass, node, before);
		}

		if (node.type === Suspense) {
			return suspense(pass, node, before);
		}

		if (node.type === Fragment) {
			const children = reconcileList(pass, before?.children ?? [], toList(node.props.children));
			const { type, key } = node;

			return { kind: "group", type, key, hooks: new Map(), children, node, scope: null };
		}

		// 同じ要素か、変わらない値だけを渡された部品は、子孫の予約だけを処理する。
		const kept =
			before?.scope &&
			!pass.full &&
			!pass.restyle &&
			!pass.stale.has(before.scope) &&
			(before.node === node ||
				(before.type === node.type &&
					unchanged(node.type as Memoized, before.node.props, node.props)));

		return kept ? revisit(pass, before) : evaluate(pass, node, before);
	}

	const before = old?.kind === "host" ? old : null;
	const parts = styled ? inheritedParts(pass.scope) : undefined;

	if (before && !parts && !pass.restyle) {
		const reused = reuseLeaf(pass, before, node.props);

		if (reused) {
			return reused;
		}
	}

	const id = before ? before.id : runtime.nextId++;

	if (!before) {
		pass.ops.push(["create", id, node.type]);
	}

	// getter の結果を一度だけ読み、差分と次回の照合に同じ値を使う。
	const props = { ...node.props };

	if (!Object.hasOwn(props, "children") && "children" in node.props) {
		props.children = node.props.children;
	}

	if (parts) {
		applyParts(props, parts);
	}

	diffProps(pass, id, before?.props ?? {}, props);

	const children = reconcileList(pass, before?.children ?? [], toList(props.children));

	// React と同じく、子の `ref` を先に決める。
	if (props.ref !== before?.props.ref) {
		moveRef(pass, id, before?.props.ref, props.ref);
	}

	if (!before || !sameOrder(before.children, children)) {
		placeChildren(pass, id, before?.children.flatMap(hostIds) ?? [], children.flatMap(hostIds));
	}

	return { kind: "host", id, type: node.type, key: node.key, props, children };
}

/** 表示中のノードが同じ順で残る場合は、配置用の ID 配列を作らない。 */
function sameOrder(before: Instance[], next: Instance[]): boolean {
	if (before.length !== next.length) {
		return false;
	}

	for (let i = 0; i < before.length; i++) {
		const a = before[i];
		const b = next[i];

		if (a === b) {
			continue;
		}

		if (a?.kind === "group" && b?.kind === "group") {
			if (sameOrder(a.children, b.children)) {
				continue;
			}

			return false;
		}

		if (!a || !b || !("id" in a && "id" in b) || a.id !== b.id) {
			return false;
		}
	}

	return true;
}

/** 要素の位置と大きさを Engine に尋ねる。要素が消えていれば呼ばない。 */
function measure(id: number, answer: (rect: MeasuredRect) => void): void {
	const token = (runtime.measureId ?? 0) + 1;

	runtime.measureId = token;
	(runtime.measuring ??= new Map()).set(token, answer);
	command(["command", id, "measure", token]);
}

/** 要素への操作を作る。 */
function handle(id: number): ElementHandle {
	return {
		focus: () => command(["command", id, "focus"]),
		blur: () => command(["command", id, "blur"]),
		scrollTo: ({ x, y, animated }) =>
			command(["command", id, "scrollTo", x ?? null, y ?? null, animated === true]),
		scrollToEnd: (options) =>
			command(["command", id, "scrollToEnd", options?.animated === true]),
		flashScrollIndicators: () => command(["command", id, "flashScrollIndicators"]),
		measure: (callback) => measure(id, ({ x, y, width, height, pageX, pageY }) => {
			callback(x, y, width, height, pageX, pageY);
		}),
		measureInWindow: (callback) => measure(id, ({ width, height, pageX, pageY }) => {
			callback(pageX, pageY, width, height);
		}),
		measureLayout: (relativeTo, callback) => relativeTo.measureInWindow((left, top) => {
			measure(id, ({ width, height, pageX, pageY }) => {
				callback(pageX - left, pageY - top, width, height);
			});
		}),
	};
}

/** 前の `ref` を空にし、新しい `ref` に要素を渡す。 */
function moveRef(
	pass: Pass,
	id: number,
	before: ElementRef | undefined,
	after: ElementRef | undefined,
): void {
	const set = (ref: ElementRef, value: ElementHandle | null): void => {
		if (typeof ref === "function") {
			ref(value);
		} else {
			ref.current = value;
		}
	};

	if (before) {
		pass.detach.push(() => set(before, null));
	}

	if (after) {
		pass.attach.push(() => set(after, handle(id)));
	}
}

/** 子の指定を配列にする。 */
function toList(children: Child): Child[] {
	return Array.isArray(children) ? children : [children];
}

/** 子を key で対応付ける。key がなければ位置で対応付ける。 */
function reconcileList(pass: Pass, previous: Instance[], next: Child[]): Instance[] {
	// 単一の文字列や数値には key の照合も、外れるコンポーネントの後処理もない。
	if (next.length === 1 && previous.length <= 1) {
		const child = next[0];
		const old = previous[0] ?? null;

		if ((typeof child === "string" || typeof child === "number") && (!old || old.kind === "text")) {
			return [reconcile(pass, old, child)];
		}
	}

	/** key があれば key、なければ位置で枠の名前を作る。 */
	const slot = (key: unknown, index: number) =>
		key === null || key === undefined ? `#${index}` : `k${typeof key}:${key}`;
	const old = new Map<string, Instance>();
	const detachAt = pass.detach.length;
	const cleanupsAt = pass.cleanups.length;
	let prefix = 0;
	let indexed = false;

	/** 先頭から同じ順に確定した子は照合表に載せない。 */
	function indexRemaining(): void {
		indexed = true;

		for (let i = prefix; i < previous.length; i++) {
			const item = previous[i];

			if (item) {
				old.set(slot("key" in item ? item.key : null, i), item);
			}
		}
	}

	const keys = new Set<string>();
	// 同じ兄弟に同じ key が二度あると、次の描画で古い要素の所有者を見失う。
	const result: Instance[] = [];

	// map の呼び出しは要素 1 段ごとにスタックを増やし、深い画面で足りなくなるので for で回す。
	for (let i = 0; i < next.length; i++) {
		const child = next[i];
		const node = toVNode(child);
		const name = slot(node && typeof node !== "string" ? node.key : null, i);

		if (name.startsWith("k")) {
			if (keys.has(name)) {
				throw new Error(message("render.duplicate_key"));
			}

			keys.add(name);
		}

		if (!indexed) {
			const prior = previous[i];

			if (i === prefix && prior && sameKind(prior, node)) {
				prefix++;
				result.push(reconcile(pass, prior, child));
				continue;
			}

			if (prefix === previous.length) {
				result.push(reconcile(pass, null, child));
				continue;
			}

			indexRemaining();
		}

		const match = old.get(name);

		if (match && sameKind(match, node)) {
			old.delete(name);
			result.push(reconcile(pass, match, child));
			continue;
		}

		result.push(reconcile(pass, null, child));
	}

	if (!indexed && prefix < previous.length) {
		indexRemaining();
	}

	if (!old.size) {
		return result;
	}

	// React と同じく、外れる子の後片付けは、残る子の後片付けより先に行う。
	const detach = pass.detach.splice(detachAt);
	const cleanups = pass.cleanups.splice(cleanupsAt);

	for (const gone of old.values()) {
		for (const id of hostIds(gone)) {
			pass.ops.push(["remove", id]);
		}

		collectCleanups(pass, gone);
	}

	detach.forEach((run) => pass.detach.push(run));
	cleanups.forEach((run) => pass.cleanups.push(run));
	return result;
}

/** インスタンスが親に加える Engine のノード。 */
export function hostIds(instance: Instance): number[] {
	if (instance.kind === "empty") {
		return [];
	}

	if (instance.kind === "group") {
		return instance.children.flatMap(hostIds);
	}

	return [instance.id];
}

/**
 * 旧位置の最長増加部分列を求め、その順序を維持できる要素を返す。
 * 兄弟ごとに配列を繰り返し検索せず、O(n log n) で移動対象を決める。
 */
function stationary(previous: number[], next: number[]): Set<number> {
	const position = new Map<number, number>();

	previous.forEach((id, index) => position.set(id, index));
	const tails: number[] = [];
	const indices: number[] = [];
	const parent = new Int32Array(next.length);

	for (let i = 0; i < next.length; i++) {
		const old = position.get(next[i]!);

		if (old === undefined) {
			continue;
		}

		let low = 0;
		let high = tails.length;

		while (low < high) {
			const mid = (low + high) >>> 1;

			if (tails[mid]! < old) {
				low = mid + 1;
			} else {
				high = mid;
			}
		}

		tails[low] = old;
		parent[i] = low === 0 ? -1 : indices[low - 1]!;
		indices[low] = i;
	}

	const keep = new Set<number>();

	for (let i = indices.at(-1) ?? -1; i >= 0; i = parent[i]!) {
		keep.add(next[i]!);
	}

	return keep;
}

/** 末尾への追加は順番に行う。移動時は挿入先が先に確定するよう後ろから並べる。 */
function placeChildren(pass: Pass, parent: number, previous: number[], next: number[]): void {
	if (next.length === 0) {
		return;
	}

	if (previous.length <= next.length && previous.every((id, i) => next[i] === id)) {
		for (let i = previous.length; i < next.length; i++) {
			pass.ops.push(["insert", parent, next[i], null]);
		}

		return;
	}

	const keep = stationary(previous, next);

	for (let i = next.length - 1; i >= 0; i--) {
		if (!keep.has(next[i]!)) {
			pass.ops.push(["insert", parent, next[i], next[i + 1] ?? null]);
		}
	}
}

/** 外れる部分の effect の後始末を、React と同じく親から順に集める。 */
function collectCleanups(pass: Pass, instance: Instance): void {
	if (instance.kind === "empty" || instance.kind === "text") {
		return;
	}

	if (instance.kind === "host") {
		if (instance.props.ref) {
			moveRef(pass, instance.id, instance.props.ref, undefined);
		}
	} else {
		releaseGroup(pass, instance);
	}

	instance.children.forEach((child) => collectCleanups(pass, child));
}

/** 外れる部品の購読、effect、補間を片付ける。 */
function releaseGroup(pass: Pass, instance: Group): void {
	if (instance.scope) {
		pass.released.push(instance.scope);
	}

	for (const hook of instance.hooks.values()) {
		if (hook.kind === "effect") {
			stopEffect(pass, hook);
		}

		if (hook.kind === "state") {
			const cancel = runtime.motion?.cleanup(hook);

			if (cancel) {
				pass.cleanups.push(cancel);
			}
		}
	}
}

setFlush(() => flush(false));
