//! アプリの Java と Kotlin の関数の一覧を作る。呼び出しは RuvoBridge.java が行う。

use ruvo_compiler::{NativeLanguage, NativeSource};

use super::NativeCode;

/// Android の実装を探す順。
pub const LANGUAGES: [NativeLanguage; 2] = [NativeLanguage::Kotlin, NativeLanguage::Java];

/// パッケージを付けたクラス名。Kotlin のクラスの外の関数は、
/// `@file:JvmName` の名前か、`ファイル名Kt` に入る。
fn class_name(source: &NativeSource, unit: &str, top_level: bool) -> String {
	let name = match &source.file_class {
		_ if !top_level => unit.to_owned(),
		Some(name) => name.clone(),
		// Kotlin は、ファイル名の先頭を大文字にしてクラス名を作る。
		None => format!("{}{}Kt", unit[..1].to_ascii_uppercase(), &unit[1..]),
	};

	match &source.package {
		Some(package) => format!("{package}.{name}"),
		None => name,
	}
}

/// 機能の名前に続けて、関数名、クラス名、引数の数を並べた表。
pub fn table(code: &NativeCode) -> String {
	let mut rows = String::new();

	let mut views = String::new();

	for (unit, source) in code.sources(&LANGUAGES) {
		if source.view {
			views.push_str(&format!(
				"\t\t{{\"{}\", \"{}\"}},\n",
				unit.module(),
				class_name(source, &unit.name, false)
			));
			continue;
		}

		rows.push_str(&format!("\t\t{{\"{}\"", unit.module()));

		for function in &source.functions {
			rows.push_str(&format!(
				", \"{}\", \"{}\", \"{}\"",
				function.name,
				class_name(source, &unit.name, function.top_level),
				function.parameters.len()
			));
		}

		rows.push_str("},\n");
	}

	format!(
		"// アプリの関数の一覧。CLI が作る。\npackage dev.ruvo;\n\n\
		 final class NativeTable {{\n\
		 \t/** 機能の名前に続けて、関数名、クラス名、引数の数。 */\n\
		 \tstatic final String[][] MODULES = {{\n{rows}\t}};\n\
		 \t/** UI 部品の機能の名前とクラス名。 */\n\
		 \tstatic final String[][] VIEWS = {{\n{views}\t}};\n}}\n"
	)
}

/// ソースに書かれた `Manifest.permission.名前` を、マニフェストに書く権限の名前にする。
pub fn permissions(texts: &[String]) -> Vec<String> {
	const MARK: &str = "Manifest.permission.";
	let mut found = Vec::new();

	for text in texts {
		for (start, _) in text.match_indices(MARK) {
			let name: String = text[start + MARK.len()..]
				.chars()
				.take_while(|letter| {
					letter.is_ascii_uppercase() || matches!(letter, '_' | '0'..='9')
				})
				.collect();
			let name = format!("android.permission.{name}");

			if !name.ends_with('.') && !found.contains(&name) {
				found.push(name);
			}
		}
	}

	found
}
