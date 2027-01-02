// SDK 全体で共有する状態と、再描画をまとめる仕組み。
import { cancelEffects, hasEffects, raise, runAll, runEffects } from "ruvo/reactive";
import type { Dependencies, Provided, Reads, Scope } from "ruvo/reactive";
import type { Child, VNode } from "ruvo/jsx-runtime";
import type { Measurement, RefOwner } from "ruvo/references";

/** Engine が `globalThis` に置くオブジェクト。 */
export type Engine = {
	commit(ops: unknown[][]): void;
	/** ホストが起動時に知らせる機能。端末のパスや識別番号は含まない。 */
	hostInfo?: Readonly<{
		name: string;
		/** 端末の言語のタグ。分からないホストでは省く。 */
		locale?: string | null;
		storage: boolean;
		files?: boolean;
		/** 自身と子孫の CSS の動きが終わったときに通知を受け取れる。 */
		motionEnd?: boolean;
		clipboardWrite?: boolean;
		haptics?: boolean;
		notifications?: boolean;
		camera?: boolean;
		location?: boolean;
		screen?: Readonly<{ statusBar: boolean; orientation: boolean; keepAwake: boolean }>;
		window?: boolean;
		menu?: boolean;
		/** OS の警告、操作の一覧、メニューのうち、使える種類。 */
		dialogs?: Readonly<{
			alert: boolean; sheet: boolean; menu: boolean; date?: boolean; time?: boolean; month?: boolean;
			/** 時刻の選択で、分の刻みを指定できる。 */
			steps?: boolean;
			popover?: boolean;
			color?: boolean;
			/** 1 つの文字列の UTF-8 バイト数と、キャンセルを含むボタン数の上限。 */
			maxTextBytes?: number;
			maxButtons?: number;
		}>;
		network?: boolean;
		websocket?: boolean;
		secrets?: boolean;
		biometrics?: boolean;
		share?: boolean;
		openUrl?: boolean;
		picker?: boolean;
		clipboardRead?: boolean;
		audio?: boolean;
		video?: boolean;
		widgets?: boolean;
		/** 使える OS 固有の機能の名前。 */
		native?: readonly string[];
		/** OS の部品で見せられる操作部品の、標準の大きさと変えられる色。見せ方があるものは `date:graphical` の名前。 */
		controls?: Readonly<Record<string, {
			width: number;
			height: number;
			options: readonly string[];
		}>>;
	}>;
	deviceId?: number;
	/** 警告、操作の一覧、メニューに最後に付けた番号。 */
	dialogId?: number;
	/** 音声と動画の再生に最後に付けた番号。 */
	mediaId?: number;
	storageScope?: string;
	deviceResult?(payload: { id: number; value: string | null; error?: string }): void;
	/** 開いている音声と動画の変化を受け取る。 */
	mediaEvent?(payload: { id: number; type: string; [name: string]: unknown }): void;
	onEvent(handler: (id: number, type: string, payload: any) => unknown): void;
	/** 起動時の viewport。以後の変化は `viewport` イベントで届く。 */
	viewport?: Partial<Viewport>;
	/** requestAnimationFrame で受け取る時刻と同じ起点の現在時刻。 */
	frameTime?(): number;
	/** 次の Engine 描画で、配置を決める直前に1回実行する。戻り値で取り消せる。 */
	beforeFrame?(callback: (time: number) => void): () => void;
	/** 開発時だけ、モジュール直下で作成された購読と状態を記録する。 */
	onDispose?(cleanup: () => void): void;
	useStateKey?(key: string): void;
};

export type PropValue = string | number | boolean | null;

export type Insets = { top: number; right: number; bottom: number; left: number };

export type Viewport = {
	width: number;
	height: number;
	scale: number;
	orientation: "portrait" | "landscape";
	safeArea: Insets;
	/** ソフトウェアキーボードが覆う高さ。 */
	keyboardHeight: number;
	/** OS またはブラウザで視覚的な動きを減らす設定が有効か。 */
	reducedMotion: boolean;
	/** OS またはブラウザが選択している配色。 */
	colorScheme?: "light" | "dark";
	/** OS の文字サイズの倍率。標準は 1。文字の拡大は Engine が行うため、大きさに掛けない。 */
	fontScale?: number;
	/** OS で高コントラストの表示が有効か。 */
	highContrast?: boolean;
	/** 折りたたみ端末の折り目。なければ null。 */
	fold?: Fold | null;
};

/** ウィンドウを横切る折り目かヒンジ。位置はウィンドウの左上を原点とする論理ピクセル。 */
export type Fold = {
	x: number;
	y: number;
	/** 折り目に幅がなければ、`width` か `height` が 0 になる。 */
	width: number;
	height: number;
	/** 平らに開いているか、途中まで開いて止まっているか。 */
	posture: "flat" | "half-opened";
	/** 折り目の両側を、別の領域として扱うべきか。 */
	separating: boolean;
};

export type AppEvent =
	| "pause" | "resume" | "viewport" | "memorywarning" | "keydown" | "keyup" | "menu" | "dialog" | "link" | "notification"
	| "native"
	// 部品だけが使う。触れた要素から根までの並びが届く。
	| "touchstart";

export type Cleanup = void | (() => void);

/** 代入するとアプリを描き直す値。 */
export type State<T> = { value: T };

export type StateCell = State<unknown> & {
	kind: "state";
	/** 初期値の種類。再読み込みで変わったら初期化し直す。 */
	initial: string;
	set: (next: unknown) => void;
};
export type EffectCell = {
	kind: "effect";
	ran: boolean;
	deps: unknown[] | undefined;
	cleanup: Cleanup;
	/** 最後に確定した開始処理の印。入れ子の描画で別の処理が始まるか、外れたら無効にする。 */
	owner?: symbol;
	/** 依存配列のない useEffect が、次の再実行で呼ぶ最新の関数。 */
	latest?: () => Cleanup;
	/** useLayoutEffect の入れ物か。後片付けも、ほかの effect より先に行う。 */
	layout?: boolean;
};
export type Hooks = Map<string, StateCell | EffectCell>;

export type Instance =
	| { kind: "empty" }
	| { kind: "text"; id: number; text: string }
	| {
			kind: "host";
			id: number;
			type: string;
			key: unknown;
			props: Record<string, any>;
			children: Instance[];
	  }
	| {
			kind: "group";
			type: unknown;
			key: unknown;
			hooks: Hooks;
			children: Instance[];
			/** 評価に使った要素。状態だけが変わったときに同じ属性で評価し直す。 */
			node: VNode;
			/** 単独で評価できる範囲。Fragment は持たない。 */
			scope: Scope | null;
	  };

export type Runtime = {
	/** 今配っている OS のメニューの選択の番号。配り終えるまで持つ。 */
	traced?: number;
	nextId: number;
	/** 値が変わるとルート以下を破棄し、全コンポーネントを作り直す。 */
	rootKey?: number;
	element: Child;
	tree: Instance | null;
	/** ルートの部品が要素一つを返さない間、全体を囲む要素の番号。 */
	wrapper?: number | null;
	/** 最後に番号で探した要素。スクロール中に毎回ツリー全体をたどらない。 */
	found?: Extract<Instance, { kind: "host" }> | null;
	/** コンポーネントの外側で読んだ状態を受け持つ範囲。 */
	scope: Scope;
	dirty: boolean;
	busy: boolean;
	listeners: Map<string, Set<(payload: any) => void>>;
	viewport: Viewport;
	/** 背面で補間を初めて読み込んでも、復帰までフレームを開始しない。 */
	background: boolean;
	/** 補間を使うアプリだけが、ライフサイクルと状態の解放を受け取る。 */
	motion?: {
		event(type: string): void;
		cleanup(value: State<unknown>): (() => void) | undefined;
	};
	/** 押下を処理する間に呼ばれた端末操作だけを受け付ける。 */
	gesture?: { copy?: boolean; impact?: boolean; prompt?: boolean };
	/** コンポーネント外で宣言した state。キーは compiler が付ける。 */
	states: Map<string, StateCell>;
	engine: Engine | null;
	/** OS から届き、まだどの画面も開いていないリンク。最後の一件だけを保つ。 */
	link?: string;
	/** 押されたが、まだ購読先のない通知。最後の一件だけを保つ。 */
	pressed?: { id?: string | null; link?: string | null };
	/** 保存した画面履歴を読み終えたか。再評価では読み直さない。 */
	historyRead?: boolean;
	flush?: () => void;
	/** 描き直しの後に Engine へ送る、要素への操作。 */
	commands?: unknown[][];
	/** 表示中の要素の参照と、`measure` の答えを待つ関数。 */
	refs?: Map<number, RefOwner>;
	measuring?: Map<number, Measurement>;
	/** `measure` に最後に付けた番号。 */
	measureId?: number;
};

const NO_INSETS: Insets = { top: 0, right: 0, bottom: 0, left: 0 };

// globalThis に置き、このモジュールが再評価されても id を再利用せず、画面も忘れない。
const host = globalThis as typeof globalThis & { __ruvoRuntime?: Runtime };
/** 記録する関数がある開発版の iOS か。ほかでは、記録のための状態を持たない。 */
export function tracing(): boolean {
	return typeof (globalThis as { __ruvoTrace?: unknown }).__ruvoTrace === "function";
}

/**
 * メニュー操作の段階を記録する。時刻は、記録する関数を置いた開発版の iOS が付ける。
 * 操作の番号がないときと、ほかの環境では何もしない。
 */
export function trace(operation: number | undefined, step: string): void {
	if (operation === undefined) {
		return;
	}

	(globalThis as { __ruvoTrace?: (line: string) => void }).__ruvoTrace?.(`op=${operation} js ${step}`);
}

export const runtime: Runtime = (host.__ruvoRuntime ??= {
	nextId: 1,
	element: null,
	tree: null,
	scope: { parent: null, dependencies: new Map() },
	dirty: false,
	busy: false,
	background: false,
	listeners: new Map(),
	viewport: {
		width: 0,
		height: 0,
		scale: 1,
		orientation: "portrait",
		safeArea: NO_INSETS,
		keyboardHeight: 0,
		reducedMotion: false,
		colorScheme: "light",
		fontScale: 1,
		highContrast: false,
		fold: null,
	},
	engine: null,
	states: new Map(),
});

/** 描画の後に行う処理の段階。React と同じく、この順に一段階ずつ終わらせる。 */
export type Phases = {
	/** 描画に成功した値と購読関数を、利用者の処理を呼ぶ前に反映する。 */
	publish: Array<() => void>;
	/** 前の `ref` を空にする処理と、useLayoutEffect の後片付け。 */
	detach: Array<() => void>;
	/** `ref` に要素を渡す処理と、useLayoutEffect。 */
	attach: Array<() => void>;
	/** effect の後片付け。 */
	cleanups: Array<() => void>;
	effects: Array<() => void>;
};

/** 一つの部品が予約した処理。子の処理の後ろに並べるために、分けて集める。 */
export type Work = Array<[phase: keyof Phases, run: () => void]>;

/** 1 回の描画で集めるもの。描画に成功するまで、購読と画面には反映しない。 */
export type Pass = Phases & {
	ops: unknown[][];
	/** 依存にかかわらず、すべてのコンポーネントを評価する。 */
	full: boolean;
	/** 部分の指定が変わった範囲の中では、同じ指定の子も評価し直す。 */
	restyle?: boolean;
	/** 予約された範囲とその祖先。Provider の値が変わったら、その参照先も加える。 */
	stale: Set<Scope>;
	path: Set<Scope>;
	/** この描画で子からだけ見える Provider の新しい値。 */
	providers: Map<Scope, Provided>;
	/** 評価中の範囲。 */
	scope: Scope;
	evaluated: Array<[Scope, Dependencies, Reads]>;
	released: Scope[];
};

/** 描き直す処理を登録する。 */
export function setFlush(next: () => void): void {
	runtime.flush = next;
}

/** 再描画を予約し、処理中でなければすぐ描く。 */
export function schedule(): void {
	// 最初の評価中はまだ画面に何もない。
	if (!runtime.tree) {
		return;
	}

	runtime.dirty = true;

	if (!runtime.busy) {
		batch(() => {});
	}
}

/** 予約がなくなるまで描画と副作用を繰り返す。失敗した処理があっても残りを続ける。 */
function settle(errors: unknown[]): void {
	for (let round = 0; runtime.dirty || hasEffects(); round++) {
		if (round === 50) {
			runtime.dirty = false;
			cancelEffects();
			errors.push(new Error("ruvo: too many re-renders; is state set during every render?"));
			return;
		}

		if (runtime.dirty) {
			trace(runtime.traced, "render begin");
			runAll([() => runtime.flush?.()], errors);
			trace(runtime.traced, "render end");
		}

		runEffects(errors);
	}

	sendCommands();
}

/** 破棄した評価や送信できなかった命令の計測を待たない。 */
function releaseCommands(commands: unknown[][]): void {
	for (const [, , name, token] of commands) {
		if (name === "measure") {
			runtime.measuring?.get(token as number)?.cancel();
		}
	}
}

/** 失敗した評価中に増えた要素への操作だけを取り消す。 */
export function discardCommands(start: number): void {
	if (runtime.commands && runtime.commands.length > start) {
		releaseCommands(runtime.commands.splice(start));
	}
}

/** ためた要素への操作を送る。 */
function sendCommands(): void {
	const commands = runtime.commands;

	if (commands?.length) {
		runtime.commands = [];

		try {
			runtime.engine!.commit(commands);
		} catch (error) {
			releaseCommands(commands);
			throw error;
		}
	}
}

/**
 * 要素への操作を頼む。state の変更で増える要素にも届くよう、処理中は描き直した後に送る。
 */
export function command(op: unknown[]): void {
	(runtime.commands ??= []).push(op);

	if (!runtime.busy) {
		sendCommands();
	}
}

/** `work` を実行し、その中の state 変更をまとめて 1 回描画する。 */
export function batch<T>(work: () => T): T {
	if (runtime.busy) {
		return work();
	}

	const errors: unknown[] = [];
	let result: T | undefined;

	runtime.busy = true;

	try {
		runAll([() => { result = work(); }], errors);
		settle(errors);
	} finally {
		runtime.busy = false;

		// 例外でも番号を残さず、後の無関係な処理を記録しない。
		if (runtime.traced !== undefined) {
			trace(runtime.traced, errors.length ? "batch failed" : "batch end");
			runtime.traced = undefined;
		}
	}

	raise(errors);

	return result as T;
}
