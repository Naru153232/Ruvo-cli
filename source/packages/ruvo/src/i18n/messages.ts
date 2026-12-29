// SDK が投げる例外の文。ID で引いて端末の言語にする。日本語の端末には日本語、ほかには英語。
import { builtinLanguage } from "ruvo/locale";

/** ID ごとの日本語と英語。`{}` は値が入る場所。 */
const MESSAGES = {
	"animation.disposed": [
		"破棄されたモジュールからは補間を始められません",
		"Cannot start an interpolation from a disposed module",
	],
	"animation.duration": [
		"duration は 0 以上の有限のミリ秒で指定してください",
		"duration must be a finite number of milliseconds, 0 or more",
	],
	"animation.easing": [
		"未対応の easing です",
		"Unsupported easing",
	],
	"animation.environment": [
		"アニメーションには Ruvo の描画環境が必要です",
		"Animations need the Ruvo rendering environment",
	],
	"animation.finite": [
		"アニメーションには有限の数値を指定してください",
		"Animation values must be finite numbers",
	],
	"animation.spring": [
		"ばねの強さ、減衰、質量には正の有限値を指定してください",
		"Spring stiffness, damping and mass must be positive finite numbers",
	],
	"device.busy": [
		"処理が混み合っています",
		"Too many pending operations",
	],
	"device.cancelled": [
		"操作を中止しました",
		"Cancelled",
	],
	"device.corrupt": [
		"保存されたデータの形式が不正です",
		"Stored data is corrupted",
	],
	"device.denied": [
		"利用が許可されていません",
		"Permission denied",
	],
	"device.exists": [
		"同じ名前のファイルが既にあります",
		"A file with the same name already exists",
	],
	"device.invalid": [
		"指定した引数が不正です",
		"Invalid argument",
	],
	"device.io": [
		"端末の処理に失敗しました",
		"The device operation failed",
	],
	"device.timeout": [
		"待ち時間を超えました",
		"Timed out",
	],
	"device.too_large": [
		"扱えるデータ量を超えました",
		"Too much data",
	],
	"device.unavailable": [
		"この環境では利用できません",
		"Not available in this environment",
	],
	"format.currency": [
		"ruvo: style が currency のときは currency を指定してください",
		"ruvo: currency is required when style is currency",
	],
	"layout.tracks": [
		"ruvo: Grid の {} には 1 以上の整数か文字列を指定してください",
		"ruvo: Grid {} must be an integer of 1 or more, or a string",
	],
	"list.columns": [
		"ruvo: numColumns には 1 以上の整数を指定してください",
		"ruvo: numColumns must be an integer of 1 or more",
	],
	"list.horizontal_columns": [
		"ruvo: 横向きの VirtualList には numColumns を指定できません",
		"ruvo: a horizontal VirtualList cannot use numColumns",
	],
	"list.size": [
		"ruvo: VirtualList の行の大きさには 0 より大きい数を指定してください",
		"ruvo: the VirtualList row size must be greater than 0",
	],
	"navigation.limit": [
		"保持できる画面数を超えました",
		"Too many screens to keep",
	],
	"react.only": [
		"ruvo: Children.only には要素を一つだけ渡してください",
		"ruvo: pass exactly one element to Children.only",
	],
	"reactive.cycle": [
		"Ruvo: computed に循環依存があります",
		"Ruvo: computed has a circular dependency",
	],
	"render.duplicate_key": [
		"Ruvo: 同じ親の中で key が重複しています",
		"Ruvo: duplicate key under the same parent",
	],
	"render.element_type": [
		"ruvo: 要素の種類が {} です。部品の import と export の名前を確認してください",
		"ruvo: the element type is {}. Check the import and export names of the component",
	],
	"render.function": [
		"ruvo: 関数 {} は子に置けません。部品なら <{} />、値なら {}() と書いてください",
		"ruvo: the function {} cannot be a child. Write <{} /> for a component or {}() for a value",
	],
	"render.object": [
		"ruvo: オブジェクト ({}) は子に置けません。文字列にするか、表示する項目を選んでください",
		"ruvo: an object ({}) cannot be a child. Convert it to a string or pick the field to show",
	],
	"render.object_keys": [
		"項目: {}",
		"keys: {}",
	],
	"render.object_none": [
		"なし",
		"none",
	],
	"render.primitive": [
		"ruvo: {} の値は子に置けません",
		"ruvo: a {} value cannot be a child",
	],
	"resource.outside": [
		"ruvo: read() は useResource を呼んだ部品より下の部品で呼びます",
		"ruvo: call read() in a component below the one that called useResource",
	],
	"stack.back": [
		"戻る",
		"Back",
	],
	"router.none": [
		"表示中の Router がありません",
		"No Router is shown",
	],
	"router.single": [
		"同時に表示できる Router は一つです",
		"Only one Router can be shown at a time",
	],
	"router.unknown": [
		"登録されていない画面か不正なパスです",
		"Unknown screen or invalid path",
	],
	"routes.character": [
		"パスに使用できない文字があります",
		"The path has a character that is not allowed",
	],
	"routes.child": [
		"Router の子は Screen にしてください",
		"The children of Router must be Screen",
	],
	"routes.duplicate": [
		"重複した画面です {}",
		"Duplicate screen: {}",
	],
	"routes.empty": [
		"Router には画面が必要です",
		"Router needs at least one screen",
	],
	"routes.extra": [
		"余分なパス引数があります",
		"There are extra path parameters",
	],
	"routes.invalid": [
		"パスが不正です",
		"Invalid path",
	],
	"routes.missing_param": [
		"必要なパス引数がありません {}",
		"A required path parameter is missing: {}",
	],
	"routes.no_params": [
		"パス引数がありません",
		"Path parameters are missing",
	],
	"routes.outside": [
		"Screen は Router の中に置いてください",
		"Put Screen inside Router",
	],
	"routes.param_name": [
		"パスの引数名が不正または重複しています",
		"A path parameter name is invalid or duplicated",
	],
	"routes.props": [
		"Screen には path と component が必要です",
		"Screen needs path and component",
	],
	"routes.segment": [
		"空の区間、. と .. は使えません",
		"Empty segments, . and .. are not allowed",
	],
	"suspense.boundary": [
		"ruvo: 読み込みを待つ部品は <Suspense> の中に置いてください",
		"ruvo: put a component that waits for loading inside <Suspense>",
	],
	"suspense.lazy": [
		"ruvo: lazy() のモジュールには default export の部品が必要です",
		"ruvo: the module for lazy() needs a default export component",
	],
	"tabs.name": [
		"ruvo: タブの項目には name か title が必要です",
		"ruvo: a tab item needs name or title",
	],
} as const;

export type MessageId = keyof typeof MESSAGES;

/** `id` の文の `{}` に、順に値を入れて返す。 */
export function message(id: MessageId, ...values: unknown[]): string {
	const text = MESSAGES[id][builtinLanguage() === "ja" ? 0 : 1];
	let index = 0;

	return text.replace(/\{\}/g, () => String(values[index++] ?? ""));
}
