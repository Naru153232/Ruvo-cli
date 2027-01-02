// ruvo を使うアプリ全体で有効になる型。index.ts と jsx-runtime.ts から読み込む。

// *.module.css はスコープ化したクラス名を、通常の CSS は副作用だけを提供する。
declare module "*.module.css" {
	const classes: Readonly<Record<string, string>>;
	export default classes;
}

declare module "*.css" {}

// import した画像とフォントなどは Engine の識別子を文字列として返す。
declare module "*.png" {
	const source: string;
	export default source;
}
declare module "*.jpg" {
	const source: string;
	export default source;
}
declare module "*.jpeg" {
	const source: string;
	export default source;
}
declare module "*.webp" {
	const source: string;
	export default source;
}
declare module "*.gif" {
	const source: string;
	export default source;
}
declare module "*.svg" {
	const source: string;
	export default source;
}
declare module "*.ttf" {
	const source: string;
	export default source;
}
declare module "*.otf" {
	const source: string;
	export default source;
}
declare module "*.ttc" {
	const source: string;
	export default source;
}
declare module "*.mp3" {
	const source: string;
	export default source;
}
declare module "*.m4a" {
	const source: string;
	export default source;
}
declare module "*.aac" {
	const source: string;
	export default source;
}
declare module "*.wav" {
	const source: string;
	export default source;
}
declare module "*.pdf" {
	const source: string;
	export default source;
}
declare module "*.mp4" {
	const source: string;
	export default source;
}

// React Native の開発用の目印。compiler が `false` にする。
declare const __DEV__: boolean;

// ブラウザ以外でも共通して使える記録と時計。DOM の型を読み込む必要はない。
interface Console {
	/** 追加の診断情報を出力する。 */
	debug(...values: unknown[]): void;
	/** 一般のメッセージを出力する。 */
	log(...values: unknown[]): void;
	/** 通知を出力する。 */
	info(...values: unknown[]): void;
	/** 警告を出力する。 */
	warn(...values: unknown[]): void;
	/** エラーを出力する。 */
	error(...values: unknown[]): void;
	/** 呼び出しの経路を付けて出力する。 */
	trace(...values: unknown[]): void;
	/** 条件が成り立たないときだけ、エラーを出力する。 */
	assert(condition?: boolean, ...values: unknown[]): void;
	/** 名前ごとに、呼び出した回数を出力する。 */
	count(label?: string): void;
	/** 時間を計り始める。 */
	time(label?: string): void;
	/** `time` からの時間を出力する。 */
	timeEnd(label?: string): void;
}
declare var console: Console;


/** 遅延後に一度呼び出す。 */
declare function setTimeout<T extends unknown[]>(
	callback: (...values: T) => void,
	delay?: number,
	...values: Partial<T>
): number;
/** 繰り返しの呼び出しを予約する。 */
declare function setInterval<T extends unknown[]>(
	callback: (...values: T) => void,
	delay?: number,
	...values: Partial<T>
): number;
/** タイマーを停止する。 */
declare function clearTimeout(id: number | undefined): void;
/** 繰り返しを停止する。 */
declare function clearInterval(id: number): void;
/** 次の描画機会に時刻を受け取る。 */
declare function requestAnimationFrame(callback: (ms: number) => void): number;
/** 描画前の予約を解除する。 */
declare function cancelAnimationFrame(id: number): void;
/** 現在の同期処理の後に呼び出す。 */
declare function queueMicrotask(callback: () => void): void;

// アプリに埋め込む設定を読む `import.meta.env`。値がない名前は、コンパイラがエラーにする。
interface ImportMetaEnv {
	readonly [name: `RUVO_PUBLIC_${string}`]: string;
}
interface ImportMeta {
	readonly env: ImportMetaEnv;
}
