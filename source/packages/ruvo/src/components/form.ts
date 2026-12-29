// 仕様書6.2章のフォーム管理。値、初期値、変更の有無、検証エラー、送信中の状態を持つ。
// 画面の部品には依存せず、`value` や `checked` と変更の通知でつなぐ。
import { untracked } from "ruvo/reactive";
import { state } from "ruvo/state";

/** 項目名ごとの検証エラー。問題のない項目は持たない。 */
export type FormErrors<V> = Partial<Record<keyof V, string>>;

export type FormOptions<V> = {
	/** 最初の値。項目の集まりを表すオブジェクトを渡す。 */
	initial: V;
	/** 全項目を調べ、問題のある項目だけに説明を返す。 */
	validate?: (values: Readonly<V>) => FormErrors<V>;
	/** 検証に通った値を受け取る。Promise を返すと、完了まで送信中になる。 */
	onSubmit?: (values: Readonly<V>) => void | Promise<void>;
};

export type Form<V> = {
	readonly values: Readonly<V>;
	/** 変更の有無を調べる基準の値。 */
	readonly initial: Readonly<V>;
	readonly errors: Readonly<FormErrors<V>>;
	/** どれかの項目が基準の値と違う。 */
	readonly dirty: boolean;
	readonly submitting: boolean;
	/** 直前の送信で投げられた値。失敗していなければ undefined。 */
	readonly submitError: unknown;
	/** 一つの項目を変える。 */
	set<K extends keyof V>(name: K, value: V[K]): void;
	/** 複数の項目をまとめて変える。 */
	setValues(values: Partial<V>): void;
	/** 項目のエラーを置き換える。サーバーの検証の結果などに使う。省くと消す。 */
	setError<K extends keyof V>(name: K, message?: string): void;
	/** 利用者が一度でも入力を終えた項目。 */
	readonly touched: Readonly<Partial<Record<keyof V, boolean>>>;
	/** 文字の項目を `Input` と `TextArea` につなぐ属性を作る。`<Input {...form.field("name")} />`。 */
	field<K extends keyof V>(name: K): FormField;
	/** 基準の値に戻し、エラーと送信の状態を消す。引数を渡すと基準の値を置き換える。 */
	reset(initial?: V): void;
	/** 今の値を調べてエラーを更新する。問題がなければ true。 */
	validate(): boolean;
	/** 検証して送信する。送信できたら true。検証の失敗、送信の失敗、送信中は false。 */
	submit(): Promise<boolean>;
};

/** `field` が返す、入力欄の属性。 */
export type FormField = {
	value: string;
	onChangeText: (text: string) => void;
	onEndEditing: () => void;
};

type FormData<V> = {
	/** 基準の値。最初の呼び出しか、直前の `reset` で決まる。 */
	initial: V;
	/** `reset` で基準の値を置き換えた。以後は最初の指定で項目を補わない。 */
	replaced: boolean;
	/** 利用者が変えた項目だけを持つ。 */
	changes: Partial<V>;
	errors: FormErrors<V>;
	touched: Partial<Record<keyof V, boolean>>;
	/** 一度検証した後は、入力のたびに調べ直す。 */
	validated: boolean;
	submitting: boolean;
	submitError: unknown;
	/** `reset` より前に始めた送信の結果を捨てるための番号。 */
	generation: number;
};

/** 何も変えていない状態を作る。 */
function emptyData<V>(initial: V, replaced: boolean, generation: number): FormData<V> {
	return {
		initial,
		replaced,
		changes: {},
		errors: {},
		touched: {},
		validated: false,
		submitting: false,
		submitError: undefined,
		generation,
	};
}

/**
 * フォームの状態を作る。コンポーネント内では `state` と同じく描画をまたいで値を保つため、
 * 毎回同じ順序で呼ぶ。
 */
export function createForm<V extends object>(options: FormOptions<V>): Form<V> {
	const data = state<FormData<V>>(emptyData<V>(options.initial, false, 0));

	/** 基準の値。編集後の再読み込みで増えた項目は、置き換える前なら指定の値で補う。 */
	function initialValues(): V {
		const { initial, replaced } = data.value;

		return replaced ? initial : { ...options.initial, ...initial };
	}

	/** 基準の値に変更を重ねた今の値。 */
	function currentValues(): V {
		return { ...initialValues(), ...data.value.changes };
	}

	/** 保存している状態の一部を置き換える。 */
	function update(next: Partial<FormData<V>>): void {
		data.value = { ...data.value, ...next };
	}

	/** 値を調べる。検証の指定がなければ、問題はないものとする。 */
	function check(values: V): FormErrors<V> {
		return options.validate?.(values) ?? {};
	}

	/** エラーを更新し、問題がないかを返す。 */
	function validate(): boolean {
		const errors = check(currentValues());

		update({ errors, validated: true });

		return !Object.values(errors).some(Boolean);
	}

	/** 検証と送信を行う。失敗は投げずに `submitError` に残す。 */
	async function submit(): Promise<boolean> {
		if (data.value.submitting) {
			return false;
		}

		const { generation } = data.value;

		try {
			if (!validate()) {
				return false;
			}

			update({ submitting: true, submitError: undefined });
			await options.onSubmit?.(currentValues());
		} catch (error) {
			if (data.value.generation === generation) {
				update({ submitting: false, submitError: error });
			}

			return false;
		}

		if (data.value.generation === generation) {
			update({ submitting: false });
		}

		return true;
	}

	/** 項目を変える。一度検証した後は、エラーも調べ直す。 */
	function setValues(values: Partial<V>): void {
		untracked(() => {
			// 検証が例外を投げても、入力した値は残す。
			update({ changes: { ...data.value.changes, ...values } });

			if (data.value.validated) {
				update({ errors: check(currentValues()) });
			}
		});
	}

	return {
		/** 今の値。 */
		get values() {
			return currentValues();
		},
		/** 基準の値。 */
		get initial() {
			return initialValues();
		},
		/** 検証エラー。 */
		get errors() {
			return data.value.errors;
		},
		/** 値は `Object.is` で比べる。配列やオブジェクトは、別のものなら変更とみなす。 */
		get dirty() {
			const initial = initialValues();
			const values = currentValues();

			return (Object.keys(values) as Array<keyof V>).some(
				(name) => !Object.is(values[name], initial[name]),
			);
		},
		/** 送信中かどうか。 */
		get submitting() {
			return data.value.submitting;
		},
		/** 直前の送信の失敗。 */
		get submitError() {
			return data.value.submitError;
		},
		/** 入力を終えた項目。 */
		get touched() {
			return data.value.touched;
		},
		set: (name, value) => setValues({ [name]: value } as unknown as Partial<V>),
		setValues,
		setError: (name, message) => untracked(() => {
			const errors = { ...data.value.errors };

			if (message) {
				errors[name] = message;
			} else {
				delete errors[name];
			}

			update({ errors });
		}),
		field: (name) => ({
			/** 今の値を文字にする。値がなければ空にする。 */
			get value() {
				return String(currentValues()[name] ?? "");
			},
			onChangeText: (text) => setValues({ [name]: text } as unknown as Partial<V>),
			onEndEditing: () => untracked(() => {
				update({ touched: { ...data.value.touched, [name]: true } });
			}),
		}),
		reset: (initial) => untracked(() => {
			const { replaced, generation } = data.value;
			const next = initial ?? initialValues();

			data.value = emptyData(next, replaced || initial !== undefined, generation + 1);
		}),
		// 最初の await より前の読み取りも、呼び出し元に購読させない。
		validate: () => untracked(validate),
		submit: () => untracked(submit),
	};
}
