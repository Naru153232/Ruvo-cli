//! 旧形式の設定から OS ごとの欄を作る。設定を実行せず、コメントと値の表記を残す。

use super::{Comment, Diagnostics, Expression, ObjectExpression, ObjectPropertyKind, with_config};
use oxc::span::GetSpan;

/// アプリ ID を使う配布先。Web は明示された web.appId があればそのまま残す。
const TARGETS: [&str; 5] = ["ios", "android", "macos", "windows", "linux"];

/// 設定が既に新しい場合は文字列も作らない。元の import、export、改行形式を保つ。
pub fn migrate_config(source: &str) -> Result<Option<String>, Diagnostics> {
	with_config(source, |value, object, comments| {
		if !["appId", "signing", "infoPlist", "alternateIcons", "splash"]
			.iter()
			.any(|name| value.get(name).is_some())
			&& value["permissions"].get("messages").is_none()
			&& value.get("publicEnv").is_some()
			&& value.get("secretEnv").is_some()
		{
			return None;
		}

		let mut root = Section::read(source, object, comments);

		root.migrate();
		let newline = if source.contains("\r\n") {
			"\r\n"
		} else {
			"\n"
		};
		let result = root.format(0).replace('\n', newline);
		let mut output = source.to_owned();

		output.replace_range(
			object.span.start as usize..object.span.end as usize,
			&result,
		);
		Some(output)
	})
}

/// オブジェクト以外の値は元の文字列を使う。配列の中のコメントや引用符も変えない。
#[derive(Clone)]
enum Setting {
	Literal(String),
	Object(Section),
}

/// 1 項目分の原文。重複で使われなくなった値はコメントとして残す。
#[derive(Clone)]
struct Entry {
	name: String,
	label: String,
	comments: Vec<String>,
	value: Setting,
	disabled: bool,
}

/// 項目の順と末尾のコメントを保持したオブジェクト。
#[derive(Clone, Default)]
struct Section {
	entries: Vec<Entry>,
	tail: Vec<String>,
}

impl Section {
	/// コメントの所属は構文木の範囲で決める。文字列内の // やカンマには触れない。
	fn read(source: &str, object: &ObjectExpression<'_>, comments: &[Comment]) -> Self {
		let mut section = Self::default();
		let mut at = object.span.start;
		let between = |start, end| {
			comments[comments.partition_point(|note| note.span.start < start)..]
				.iter()
				.take_while(|note| note.span.end <= end)
				.map(|note| note.span.source_text(source).replace("\r\n", "\n"))
				.collect()
		};

		for item in &object.properties {
			let ObjectPropertyKind::ObjectProperty(prop) = item else {
				unreachable!("with_config validated the object");
			};
			let span = prop.value.span();
			let value = match &prop.value {
				Expression::ObjectExpression(child) => {
					Setting::Object(Self::read(source, child, comments))
				}
				_ => Setting::Literal(span.source_text(source).replace("\r\n", "\n")),
			};

			section.entries.push(Entry {
				name: prop
					.key
					.static_name()
					.and_then(|key| key.as_str().map(str::to_owned))
					.expect("with_config validated the key"),
				label: format!("{}:", prop.key.span().source_text(source)),
				comments: between(at, span.start),
				value,
				disabled: false,
			});
			at = prop.span.end;
		}

		section.tail = between(at, object.span.end);
		section
	}

	/// 既に同じ項目があれば、その指定を優先する。
	fn contains(&self, key: &str) -> bool {
		self.entries
			.iter()
			.any(|item| item.name == key && !item.disabled)
	}

	/// 移動元から項目を取り出す。
	fn take(&mut self, key: &str) -> Option<Entry> {
		let index = self.entries.iter().position(|entry| entry.name == key)?;

		Some(self.entries.remove(index))
	}

	/// 新しい項目を末尾に加える。
	fn add(&mut self, name: &str, value: Setting) {
		self.entries.push(Entry {
			name: name.to_owned(),
			label: format!("{name}:"),
			comments: Vec::new(),
			value,
			disabled: false,
		});
	}

	/// 設定済みのオブジェクトがなければ欄を作る。型が不正な値は上書きしない。
	fn section(&mut self, key: &str) -> Option<&mut Section> {
		if !self.contains(key) {
			self.add(key, Setting::Object(Self::default()));
		}

		let item = self.entries.iter_mut().find(|item| item.name == key)?;

		match &mut item.value {
			Setting::Object(object) => Some(object),
			_ => None,
		}
	}

	/// 個別の設定があれば共通の値で上書きしない。元から無効な指定はコメントにする。
	fn combine(&mut self, mut from: Entry) {
		if !self.contains(&from.name) {
			self.entries.push(from);
			return;
		}

		if matches!(from.name.as_str(), "signing" | "permissions" | "infoPlist")
			&& let Setting::Object(common) = &mut from.value
			&& let Some(local) = self.section(&from.name)
		{
			local.tail.append(&mut from.comments);

			for mut entry in common.entries.drain(..) {
				entry.disabled = local.contains(&entry.name);
				local.entries.push(entry);
			}

			local.tail.append(&mut common.tail);
		} else {
			from.disabled = true;
			self.entries.push(from);
		}
	}

	/// 複数の OS に共通していた指定を振り分ける。説明コメントは先頭の欄にだけ持たせる。
	fn distribute(&mut self, mut item: Entry, targets: &[&str]) {
		for name in targets {
			if let Some(target) = self.section(name) {
				target.combine(item.clone());
				item.comments.clear();
			}
		}
	}

	/// OS ごとの設定をまとめる。環境変数の名前や値はファイルやプロセスから推測しない。
	fn migrate(&mut self) {
		for key in ["publicEnv", "secretEnv"] {
			if !self.contains(key) {
				self.add(key, Setting::Literal("[]".to_owned()));
			}
		}

		if let Some(item) = self.take("appId") {
			self.distribute(item, &TARGETS);
		}

		for key in ["alternateIcons", "splash"] {
			if let Some(item) = self.take(key) {
				self.distribute(item, &["ios", "android"]);
			}
		}

		if let Some(Entry {
			value: Setting::Object(signing),
			mut comments,
			..
		}) = self.take("signing")
		{
			for mut item in signing.entries {
				let name = std::mem::replace(&mut item.name, "signing".to_owned());
				item.label = "signing:".to_owned();
				item.comments.splice(..0, comments.drain(..));

				if let Some(target) = self.section(&name) {
					target.combine(item);
				}
			}

			self.tail.extend(comments);
			self.tail.extend(signing.tail);
		}

		if let Some(item) = self.take("infoPlist") {
			self.distribute(item, &["ios", "macos"]);
		}

		if self.contains("permissions")
			&& let Some(mut item) = self.section("permissions").and_then(|p| p.take("messages"))
		{
			item.name = "permissions".to_owned();
			item.label = "permissions:".to_owned();
			self.distribute(item, &["ios", "macos"]);
			if let Some(p) = self.section("permissions")
				&& p.entries.is_empty()
				&& p.tail.is_empty()
				&& let Some(permissions) = self.take("permissions")
			{
				self.tail.extend(permissions.comments);
			}
		}
	}

	/// 変更のあった設定をタブで整形する。競合した古い値は行コメントで残す。
	fn format(&self, depth: usize) -> String {
		if self.entries.is_empty() && self.tail.is_empty() {
			return "{}".to_owned();
		}

		let indent = "\t".repeat(depth);
		let mut result = String::from("{\n");

		for entry in &self.entries {
			for note in &entry.comments {
				result.push_str(&format!("{indent}\t{note}\n"));
			}

			let value = match &entry.value {
				Setting::Literal(raw) => raw.clone(),
				Setting::Object(section) => section.format(depth + 1),
			};
			let mut line = format!("{} {value},", entry.label);

			if entry.disabled {
				line = format!(
					"// {}",
					line.replace(['\r', '\n', '\u{2028}', '\u{2029}'], "\n// ")
				);
			}

			result.push_str(&format!("{indent}\t{line}\n"));
		}

		for note in &self.tail {
			result.push_str(&format!("{indent}\t{note}\n"));
		}

		format!("{result}{indent}}}")
	}
}
