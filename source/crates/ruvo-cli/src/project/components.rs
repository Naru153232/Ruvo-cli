//! アプリが使う部品の移行先と、対象 OS で表示できない場合の代替案を案内する。

use ruvo_compiler::{Compiler, Component, ComponentUse, Diagnostic};

use crate::platform::Platform;

const BOTTOM_TABS: &str = r#"BottomTabs (ruvo/bottom-tabs, appearance="glass")"#;
const BOTTOM_TAB: &str = r#"BottomTab.View (options={{ appearance: "glass" }}) + BottomTab.Item"#;

/// 他の SDK とよく似た名前や、別の窓口で公開する部品の移行先。単純な綴りは tsc も提案する。
fn alternative(name: &str) -> Option<&'static str> {
	Some(match name {
		"NativeBottomTabs" => BOTTOM_TABS,
		"NativeBottomTab" => BOTTOM_TAB,
		"BottomTabs" => r#"import { BottomTabs } from "ruvo/bottom-tabs""#,
		"WebView" => r#"import { WebView } from "ruvo/web-view""#,
		"PdfView" => r#"import { PdfView } from "ruvo/pdf-view""#,
		"MapView" => r#"import { MapView } from "ruvo/map""#,
		"AppleSignInButton" => r#"import { AppleSignInButton } from "ruvo/apple-sign-in""#,
		"TextInput" => "Input",
		"ActivityIndicator" => "Spinner",
		"FlatList" => "VirtualList",
		_ => return None,
	})
}

/// 同じソースで該当する名前に型エラーが出たときだけ案内する。型の拡張や別のエラーを尊重する。
fn missing(errors: &[Diagnostic], file: &str, name: &str, line: u32) -> bool {
	let quoted = format!("'{name}'");

	errors.iter().any(|error| {
		error.file == file
			&& error.message.contains(&quoted)
			&& match error.message.split_once(' ').map(|(code, _)| code) {
				Some("TS2305" | "TS2724") => error.message.contains("\"ruvo\""),
				Some("TS2339" | "TS2551") => error.line == Some(line),
				_ => false,
			}
	})
}

/// どの対象でも使えない部品だけを知らせ、複数 OS の使い分けを誤検出しない。
fn unavailable(
	targets: &[Platform],
	supported: &[Platform],
	name: &str,
	fallback: &str,
) -> Option<String> {
	if targets.is_empty() || targets.iter().any(|os| supported.contains(os)) {
		return None;
	}

	let platforms = targets
		.iter()
		.map(|os| os.name())
		.collect::<Vec<_>>()
		.join(", ");

	Some(format!(
		"RUVO-UI-002 {name} is unavailable on {platforms}. Provide {fallback}."
	))
}

/// 判定に必要な OS と型エラーは、キャッシュの作成後に変わることがある。
fn warning(
	file: &str,
	usage: &ComponentUse,
	targets: &[Platform],
	errors: &[Diagnostic],
) -> Option<String> {
	use Platform::{Android, Ios, Macos, Web};

	let (name, replacement) = match &usage.component {
		Component::NativeBottomTabs => ("NativeBottomTabs", BOTTOM_TABS),
		Component::NativeBottomTab => ("NativeBottomTab.View", BOTTOM_TAB),
		Component::Tabs => ("Tabs", "Tab.View + Tab.Item"),
		Component::GlassPanel => ("GlassPanel", "GlassView + Text"),
		Component::SymbolView => {
			return unavailable(
				targets,
				&[Ios, Macos],
				"SymbolView",
				"fallback={...} (Icon / Image)",
			);
		}
		Component::AppleSignInButton => {
			return unavailable(
				targets,
				&[Ios],
				"AppleSignInButton",
				"fallback={...} (Button)",
			);
		}
		Component::WebView => {
			return unavailable(
				targets,
				&[Ios, Macos, Android, Web],
				"WebView",
				"fallback={...} (Link / Text)",
			);
		}
		Component::PdfView => {
			return unavailable(
				targets,
				&[Ios, Macos, Android, Web],
				"PdfView",
				"fallback={...} (Link / Text)",
			);
		}
		Component::Missing(name) => {
			let replacement = alternative(name)?;

			return missing(errors, file, name, usage.line).then(|| {
				format!("RUVO-UI-003 {name} is not exported by ruvo. Try {replacement}.")
			});
		}
	};

	Some(format!(
		"RUVO-UI-001 {name} is deprecated. Use {replacement}."
	))
}

/// JSON は標準出力だけを使用する。警告は CSS と同様に標準エラーへ出し、終了コードは変えない。
pub(super) fn report(compiler: &Compiler, targets: Option<&[Platform]>, errors: &[Diagnostic]) {
	for (file, usage) in compiler.component_uses() {
		if let Some(message) = warning(file, usage, targets.unwrap_or_default(), errors) {
			eprintln!("Warning {file}:{}:{} {message}", usage.line, usage.column);
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use Platform::{Android, Headless, Ios, Linux, Macos, Web, Windows};

	/// OS を指定しない場合、対応する OS も指定した場合、全対象が非対応の場合を分ける。
	#[test]
	fn warns_only_on_explicit_unsupported_platforms() {
		let cases: &[(Component, &[Platform], &[Platform], &str)] = &[
			(
				Component::SymbolView,
				&[Ios, Macos],
				&[Web, Android],
				"Icon",
			),
			(
				Component::AppleSignInButton,
				&[Ios],
				&[Macos, Web],
				"Button",
			),
			(
				Component::WebView,
				&[Ios, Macos, Android, Web],
				&[Linux, Windows],
				"Link",
			),
			(
				Component::PdfView,
				&[Ios, Macos, Android, Web],
				&[Windows, Headless],
				"Link",
			),
		];

		for (component, supported, unsupported, fallback) in cases {
			let usage = ComponentUse {
				component: component.clone(),
				line: 1,
				column: 1,
			};
			let check = |targets: &[Platform]| warning("app.tsx", &usage, targets, &[]);

			assert_eq!(check(&[]), None);

			for target in *supported {
				assert_eq!(check(&[*target, unsupported[0]]), None);
			}

			let text = check(unsupported).unwrap();

			assert!(text.contains("RUVO-UI-002") && text.contains(fallback));

			for target in *unsupported {
				assert!(text.contains(target.name()));
			}
		}
	}

	/// 存在しない名前の提案は、同名の別モジュールや別ファイルのエラーでは出さない。
	#[test]
	fn missing_export_requires_a_matching_type_error() {
		let usage = ComponentUse {
			component: Component::Missing("TextInput".into()),
			line: 3,
			column: 8,
		};
		let check = |file: &str, message: &str| {
			let error = Diagnostic {
				file: file.to_string(),
				message: message.to_string(),
				line: Some(1),
				column: Some(9),
			};

			warning("app.tsx", &usage, &[], &[error])
		};
		let message = r#"TS2305 Module '"ruvo"' has no exported member 'TextInput'."#;

		assert_eq!(check("other.tsx", message), None);
		assert_eq!(check("app.tsx", &message.replace("ruvo", "another")), None);
		assert_eq!(
			check("app.tsx", &message.replace("TextInput", "Other")),
			None
		);
		assert!(check("app.tsx", message).unwrap().contains("Try Input"));
		assert!(warning("app.tsx", &usage, &[], &[]).is_none());
	}
}
