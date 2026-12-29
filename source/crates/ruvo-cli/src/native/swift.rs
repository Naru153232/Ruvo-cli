//! アプリの Swift の関数を呼ぶ受け口を作る。iOS と macOS で共用する。
//!
//! 引数と戻り値の変換は、ruvo-native-apple の Ruvo.swift が受け持つ。

use ruvo_compiler::{NativeFunction, NativeLanguage, NativeParameter};

use super::{NativeCode, guarded};

/// ライブラリのモジュール名。クラスの外の関数を、同じ名前のメソッドと区別して呼ぶ。
pub const MODULE: &str = "RuvoNativeBridge";

/// 受け口のクラス名。
fn class_name(unit: &str) -> String {
	format!("RuvoUser_{unit}")
}

/// `ruvoModules()` の一覧に書く、受け口を作る式。
pub fn constructors(code: &NativeCode) -> Vec<String> {
	code.sources(&[NativeLanguage::Swift])
		.iter()
		.filter(|(_, source)| !source.view)
		.map(|(unit, _)| format!("{}()", class_name(&unit.name)))
		.collect()
}

/// `ruvoViews()` の辞書に書く、部品を作る式。
pub fn views(code: &NativeCode) -> Vec<String> {
	code.sources(&[NativeLanguage::Swift])
		.iter()
		.filter(|(_, source)| source.view)
		.map(|(unit, _)| {
			format!(
				"\"{}\": {{ ComponentBox<{}>(unit: \"{}\") }}",
				unit.module(),
				unit.name,
				unit.name
			)
		})
		.collect()
}

/// `Any` を含む型は Codable ではないので、JSON の値をそのまま渡す。
fn is_loose(kind: &str) -> bool {
	kind.split(|letter: char| !(letter.is_alphanumeric() || letter == '_'))
		.any(|word| word == "Any")
}

/// TS のコールバックを、値をイベントで送るクロージャにする。
fn callback(unit: &str, index: usize, parameter: &NativeParameter) -> String {
	let kind = parameter.source_type.replace("@escaping", "");
	let kind = kind.trim();
	let send = if parameter.ts.starts_with("()") {
		format!("Ruvo.emit(\"cb\\(c{index})\", from: \"{unit}\")")
	} else {
		format!("value in Ruvo.emit(\"cb\\(c{index})\", value, from: \"{unit}\")")
	};

	format!(
		"\t\t\t\t\tlet c{index} = try list.callback({index})\n\
		 \t\t\t\t\tlet a{index}: {kind} = {{ {send} }}\n"
	)
}

/// 関数一つを呼ぶ `case`。
fn case(unit: &str, function: &NativeFunction) -> String {
	let name = &function.name;
	let mut text = format!("\t\t\t\tcase \"{name}\":\n");
	let mut arguments = Vec::new();

	for (index, parameter) in function.parameters.iter().enumerate() {
		let kind = &parameter.source_type;
		let read = if is_loose(kind) { "cast" } else { "decode" };
		let label = match &parameter.label {
			Some(label) => format!("{label}: "),
			None => String::new(),
		};

		if parameter.ts.contains("=> void") {
			text.push_str(&callback(unit, index, parameter));
		} else {
			text.push_str(&format!(
				"\t\t\t\t\tlet a{index}: {kind} = try list.{read}({index})\n"
			));
		}

		arguments.push(format!("{label}a{index}"));
	}

	let target = if function.top_level {
		MODULE.to_owned()
	} else if function.is_static {
		unit.to_owned()
	} else {
		"Self.target".to_owned()
	};
	let call = format!("try await {target}.{name}({})", arguments.join(", "));

	match &function.result {
		Some(kind) => {
			let reply = if is_loose(kind) {
				"answer(any:"
			} else {
				"answer("
			};

			text.push_str(&format!(
				"\t\t\t\t\tlet result: {kind} = {call}\n\t\t\t\t\treply.{reply}result)\n"
			));
		}
		None => text.push_str(&format!("\t\t\t\t\t{call}\n\t\t\t\t\treply.answer()\n")),
	}

	text
}

/// アプリのクラスのインスタンスを持つ行。状態を持てるように、アプリの終了まで一つだけ使う。
fn target(name: &str, methods: &[&NativeFunction]) -> String {
	let line = format!("\t@MainActor private static var target = {name}()\n");
	let conditions: Option<Vec<String>> = methods
		.iter()
		.map(|function| Some(format!("({})", function.condition.as_ref()?)))
		.collect();

	match conditions {
		_ if methods.is_empty() => String::new(),
		// どの関数もない OS では、クラスもないことがある。
		Some(conditions) => format!("#if {}\n{line}#endif\n", conditions.join(" || ")),
		None => line,
	}
}

/// import された Swift のファイルごとに、受け口のクラスを作る。
pub fn adapters(code: &NativeCode) -> String {
	let mut text =
		String::from("// アプリの Swift の関数を呼ぶ受け口。CLI が作る。\nimport Foundation\n");

	for (unit, source) in code.sources(&[NativeLanguage::Swift]) {
		// 部品は ComponentBox が受け持つので、関数の受け口は要らない。
		if source.view {
			continue;
		}

		let name = &unit.name;
		let methods: Vec<&NativeFunction> = source
			.functions
			.iter()
			.filter(|function| !function.top_level && !function.is_static)
			.collect();

		let cases: String = source
			.functions
			.iter()
			.map(|function| guarded(function, case(name, function)))
			.collect();

		text.push_str(&format!(
			"\nfinal class {class}: NativeModule {{\n\
			 \tlet name = \"{module}\"\n{target}\n\
			 \tfunc call(_ method: String, _ args: Args, _ reply: Reply) {{\n\
			 \t\tlet list = Arguments(args)\n\
			 \t\tlet work = Task {{ @MainActor in\n\
			 \t\t\tdo {{\n\t\t\t\tswitch method {{\n{cases}\
			 \t\t\t\tdefault:\n\t\t\t\t\treply.fail(.unavailable)\n\t\t\t\t}}\n\
			 \t\t\t}} catch {{\n\t\t\t\treply.answer(error)\n\t\t\t}}\n\t\t}}\n\n\
			 \t\treply.onCancel = {{ work.cancel() }}\n\t}}\n}}\n",
			class = class_name(name),
			target = target(name, &methods),
			module = unit.module(),
		));
	}

	text
}
