//! 入力欄の属性から、OS の入力の補助への希望を読み取る。
//!
//! 知らない値は、書いていないものとして扱う。

use std::fmt::Write;

use ruvo_platform::{AutoFill, Capitalize, EnterKey, InputHints};
use serde_json::Value;

use crate::css::sheet::{Declaration, parse_inline};
use crate::tree::ElementData;

/// 4つの属性をまとめて読む。
pub fn input_hints(element: &ElementData) -> InputHints {
	InputHints {
		// `returnKeyType` と `textContentType` は React Native の名前。HTML の名前が勝つ。
		enter_key: (element
			.text("enterKeyHint")
			.or(element.text("returnKeyType")))
		.and_then(enter_key),
		capitalize: element.text("autoCapitalize").and_then(capitalize),
		autocorrect: element.props.get("autoCorrect").and_then(autocorrect),
		fill: (element.text("autoComplete").and_then(fill))
			.or_else(|| element.text("textContentType").and_then(content_type)),
	}
}

/// 文字を隠す欄かを返す。
pub fn is_secure(element: &ElementData) -> bool {
	element.text("type") == Some("password")
		|| element
			.props
			.get("secureTextEntry")
			.and_then(Value::as_bool)
			== Some(true)
}

/// React Native の `textContentType` を、`autoComplete` と同じ種類にする。
fn content_type(name: &str) -> Option<AutoFill> {
	Some(match name {
		"none" => AutoFill::Off,
		"username" => AutoFill::Username,
		"password" => AutoFill::CurrentPassword,
		"newPassword" => AutoFill::NewPassword,
		"oneTimeCode" => AutoFill::OneTimeCode,
		"name" => AutoFill::Name,
		"givenName" => AutoFill::GivenName,
		"familyName" => AutoFill::FamilyName,
		"emailAddress" => AutoFill::Email,
		"telephoneNumber" => AutoFill::Phone,
		"URL" => AutoFill::Url,
		"organizationName" => AutoFill::Organization,
		"fullStreetAddress" => AutoFill::StreetAddress,
		"addressState" => AutoFill::Region,
		"addressCity" => AutoFill::City,
		"postalCode" => AutoFill::PostalCode,
		"countryName" => AutoFill::Country,
		"creditCardNumber" => AutoFill::CardNumber,
		_ => return None,
	})
}

/// 文字の部品の属性を、CSS より弱い宣言にする。
pub fn style_hints(element: &ElementData) -> Vec<Declaration> {
	let text = &*element.tag == "text";

	if !text && !matches!(&*element.tag, "input" | "textarea") {
		return Vec::new();
	}

	let flag = |name| element.props.get(name).and_then(Value::as_bool);
	// 宣言を足して書けないように、区切りを含む値は使わない。
	let color = |name| (element.text(name)).filter(|value| !value.contains([';', '{', '}', '!']));
	let mut css = String::new();
	let mut add = |property: &str, value: &dyn std::fmt::Display| {
		let _ = write!(css, "{property}: {value};");
	};

	if text {
		let lines = element.props.get("numberOfLines").and_then(Value::as_u64);

		if let Some(lines) = lines.filter(|lines| *lines > 0) {
			match element.text("ellipsizeMode") {
				Some("clip") => add("line-clamp", &format_args!("{lines} no-ellipsis")),
				_ => add("line-clamp", &lines),
			}
		}

		if let Some(selectable) = flag("selectable") {
			add("user-select", &if selectable { "text" } else { "none" });
		}
	} else {
		if let Some(value) = color("placeholderTextColor") {
			add("-ruvo-placeholder-color", &value);
		}

		if flag("caretHidden") == Some(true) {
			add("caret-color", &"transparent");
		} else if let Some(value) = color("cursorColor") {
			add("caret-color", &value);
		}
	}

	if let Some(value) = color("selectionColor") {
		add("-ruvo-selection-color", &value);
	}

	if flag("allowFontScaling") == Some(false) {
		add("-ruvo-max-font-scale", &"off");
	} else if let Some(max) = element
		.props
		.get("maxFontSizeMultiplier")
		.and_then(Value::as_f64)
		&& max >= 1.0
	{
		add("-ruvo-max-font-scale", &max);
	}

	parse_inline(&css).0.to_vec()
}

/// 確定キーの表示を選ぶ。
fn enter_key(name: &str) -> Option<EnterKey> {
	Some(match name {
		"enter" => EnterKey::Enter,
		"done" => EnterKey::Done,
		"go" => EnterKey::Go,
		"next" => EnterKey::Next,
		"previous" => EnterKey::Previous,
		"search" => EnterKey::Search,
		"send" => EnterKey::Send,
		_ => return None,
	})
}

/// 大文字にする所を選ぶ。
fn capitalize(name: &str) -> Option<Capitalize> {
	Some(match name {
		"none" | "off" => Capitalize::None,
		"sentences" | "on" => Capitalize::Sentences,
		"words" => Capitalize::Words,
		"characters" => Capitalize::Characters,
		_ => return None,
	})
}

/// 自動修正の有無を選ぶ。真偽値のほか、HTML と同じ `on` と `off` を受け取る。
fn autocorrect(value: &Value) -> Option<bool> {
	match value {
		Value::Bool(value) => Some(*value),
		Value::String(value) if value == "on" => Some(true),
		Value::String(value) if value == "off" => Some(false),
		_ => None,
	}
}

/// 自動入力の種類を選ぶ。
fn fill(name: &str) -> Option<AutoFill> {
	Some(match name {
		"off" => AutoFill::Off,
		"username" => AutoFill::Username,
		"current-password" => AutoFill::CurrentPassword,
		"new-password" => AutoFill::NewPassword,
		"one-time-code" => AutoFill::OneTimeCode,
		"name" => AutoFill::Name,
		"given-name" => AutoFill::GivenName,
		"family-name" => AutoFill::FamilyName,
		"email" => AutoFill::Email,
		"tel" => AutoFill::Phone,
		"url" => AutoFill::Url,
		"organization" => AutoFill::Organization,
		"street-address" => AutoFill::StreetAddress,
		"address-level1" => AutoFill::Region,
		"address-level2" => AutoFill::City,
		"postal-code" => AutoFill::PostalCode,
		"country-name" => AutoFill::Country,
		"cc-number" => AutoFill::CardNumber,
		_ => return None,
	})
}
