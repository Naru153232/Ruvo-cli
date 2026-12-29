//! CLI の表示言語を決める。
//!
//! 主な機能
//! - `RUVO_LANG`、保存した選択、端末の言語の順に調べる。対応していない言語は英語にする
//! - 初回は、端末の言語に合わせるかを尋ねる
//! - `ruvo language` で、矢印キーを使って選び直せる

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result};
use console::{Key, Term};

use crate::{cache, i18n, install};

/// 表示できる言語。訳の表を持ち、英語は原文なので表が空。
#[derive(Debug, PartialEq, Eq)]
pub struct Language {
	/// `ruvo language` に指定し、保存する名前。
	pub code: &'static str,
	/// その言語で書いた言語の名前。
	pub name: &'static str,
	/// CLI の表示の訳の表。
	pub messages: &'static str,
	/// `ruvo init` の雛形の文の訳の表。
	pub template: &'static str,
}

/// 訳の表を持つ言語を作る。
macro_rules! language {
	($code:literal, $name:literal) => {
		Language {
			code: $code,
			name: $name,
			messages: include_str!(concat!("../locales/", $code, ".tsv")),
			template: include_str!(concat!("../template/locales/", $code, ".tsv")),
		}
	};
}

/// 対応している言語の数。
pub const COUNT: usize = 17;

/// 対応している言語。先頭は原文の英語。言語を足すときは、2 つの表を置いてここに並べる。
pub static LANGUAGES: [Language; COUNT] = [
	Language {
		code: "en",
		name: "English",
		messages: "",
		template: "",
	},
	language!("ja", "日本語"),
	language!("zh-CN", "简体中文"),
	language!("zh-TW", "繁體中文"),
	language!("ko", "한국어"),
	language!("es", "Español"),
	language!("fr", "Français"),
	language!("de", "Deutsch"),
	language!("pt", "Português"),
	language!("ru", "Русский"),
	language!("it", "Italiano"),
	language!("hi", "हिन्दी"),
	language!("id", "Bahasa Indonesia"),
	language!("vi", "Tiếng Việt"),
	language!("th", "ไทย"),
	language!("tr", "Türkçe"),
	language!("ar", "العربية"),
];

impl Language {
	/// `LANGUAGES` の中の位置。
	pub fn index(&self) -> usize {
		LANGUAGES
			.iter()
			.position(|language| language.code == self.code)
			.unwrap_or(0)
	}
}

/// 英語。
fn english() -> &'static Language {
	&LANGUAGES[0]
}

/// 名前が一致する言語。
fn find(code: &str) -> Option<&'static Language> {
	LANGUAGES.iter().find(|language| language.code == code)
}

/// 利用者の選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
	Auto,
	Fixed(&'static Language),
}

impl Choice {
	/// 選択肢を表示順に並べる。
	fn all() -> Vec<Choice> {
		std::iter::once(Choice::Auto)
			.chain(LANGUAGES.iter().map(Choice::Fixed))
			.collect()
	}

	/// 保存するときの名前。
	fn code(self) -> &'static str {
		match self {
			Choice::Auto => "auto",
			Choice::Fixed(language) => language.code,
		}
	}

	/// 名前から選択を読む。
	fn from_code(code: &str) -> Option<Choice> {
		if code == "auto" {
			return Some(Choice::Auto);
		}

		find(code).map(Choice::Fixed)
	}

	/// この選択で表示する言語。
	fn language(self) -> &'static Language {
		match self {
			Choice::Auto => device(),
			Choice::Fixed(language) => language,
		}
	}

	/// 画面に出す名前。言語の名前は、その言語で書く。
	fn label(self) -> String {
		match self {
			Choice::Auto => format!("{} ({})", i18n::tr("Device language"), device().name),
			Choice::Fixed(language) => language.name.to_owned(),
		}
	}
}

/// `ruvo language` に指定できる値。
pub fn values() -> clap::builder::PossibleValuesParser {
	Choice::all()
		.into_iter()
		.map(Choice::code)
		.collect::<Vec<_>>()
		.into()
}

/// 調べた言語の位置。`COUNT` はまだ調べていない。
static CURRENT: AtomicUsize = AtomicUsize::new(COUNT);

/// このプロセスで表示する言語。
pub fn current() -> &'static Language {
	if let Some(language) = LANGUAGES.get(CURRENT.load(Ordering::Relaxed)) {
		return language;
	}

	let language = resolve();

	remember(language);
	language
}

/// 表示する言語を切り替える。
fn remember(language: &Language) {
	CURRENT.store(language.index(), Ordering::Relaxed);
}

/// 指定、保存した選択、端末の言語の順に決める。
fn resolve() -> &'static Language {
	if let Some(value) = variable("RUVO_LANG") {
		return parse(&value);
	}

	saved().unwrap_or(Choice::Auto).language()
}

/// 空でない環境変数。
fn variable(name: &str) -> Option<String> {
	std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// `ja_JP.UTF-8` や `zh-Hant-TW` の形から言語を読む。対応していない言語は英語にする。
fn parse(value: &str) -> &'static Language {
	let mut parts = value
		.split(['.', '@'])
		.next()
		.unwrap_or_default()
		.split(['_', '-']);
	let code = parts.next().unwrap_or_default().to_ascii_lowercase();
	let rest: Vec<String> = parts.map(str::to_ascii_lowercase).collect();
	let has = |part: &str| rest.iter().any(|other| other == part);
	let code = match code.as_str() {
		// 中国語は、文字の種類か地域で簡体字と繁体字を分ける。
		"zh" if has("hant") || (!has("hans") && (has("tw") || has("hk") || has("mo"))) => "zh-TW",
		"zh" => "zh-CN",
		// インドネシア語の古い指定。
		"in" => "id",
		other => other,
	};

	find(code).unwrap_or_else(english)
}

/// 端末の言語。`LC_ALL` と `LC_MESSAGES` の指定を、OS の設定より優先する。
fn device() -> &'static Language {
	["LC_ALL", "LC_MESSAGES"]
		.into_iter()
		.find_map(variable)
		.or_else(system)
		.or_else(|| variable("LANG"))
		.map_or_else(english, |value| parse(&value))
}

/// macOS の「言語と地域」で先頭にある言語。端末の `LANG` とは違うことがある。
#[cfg(target_os = "macos")]
fn system() -> Option<String> {
	let output = std::process::Command::new("defaults")
		.args(["read", "-g", "AppleLanguages"])
		.output()
		.ok()?;
	let text = String::from_utf8(output.stdout).ok()?;

	text.lines()
		.map(|line| line.trim().trim_matches([',', '"']))
		.find(|line| line.starts_with(|first: char| first.is_ascii_alphabetic()))
		.map(str::to_owned)
}

/// Windows の表示言語。
#[cfg(windows)]
fn system() -> Option<String> {
	#[link(name = "kernel32")]
	unsafe extern "system" {
		/// 利用者の表示言語の識別子を返す。
		fn GetUserDefaultUILanguage() -> u16;
	}

	// SAFETY: 引数もポインターも受け取らない Win32 の関数で、どのスレッドからでも呼べる。
	let id = unsafe { GetUserDefaultUILanguage() };

	Some(windows_code(id).to_owned())
}

/// Windows の言語の識別子を言語の名前にする。下位 10 ビットが言語を表す。
#[cfg(any(windows, test))]
fn windows_code(id: u16) -> &'static str {
	match id & 0x3ff {
		// 台湾、香港、マカオは繁体字。
		0x04 if matches!(id, 0x0404 | 0x0c04 | 0x1404 | 0x7c04) => "zh-TW",
		0x04 => "zh-CN",
		0x01 => "ar",
		0x07 => "de",
		0x0a => "es",
		0x0c => "fr",
		0x10 => "it",
		0x11 => "ja",
		0x12 => "ko",
		0x16 => "pt",
		0x19 => "ru",
		0x1e => "th",
		0x1f => "tr",
		0x21 => "id",
		0x2a => "vi",
		0x39 => "hi",
		_ => "en",
	}
}

/// ほかの OS は、環境変数だけで決まる。
#[cfg(not(any(target_os = "macos", windows)))]
fn system() -> Option<String> {
	None
}

/// 選択を保存するファイル。
fn file(home: &Path) -> PathBuf {
	home.join("language")
}

/// 保存した選択。
fn saved() -> Option<Choice> {
	let text = std::fs::read_to_string(file(&cache::ruvo_home().ok()?)).ok()?;

	Choice::from_code(text.trim())
}

/// 選択を保存して、このプロセスの表示にも使う。
fn save(choice: Choice) -> Result<()> {
	let home = cache::ruvo_home()?;

	std::fs::create_dir_all(&home)
		.and_then(|()| std::fs::write(file(&home), choice.code()))
		.context("Cannot save the language setting")?;
	remember(choice.language());

	Ok(())
}

/// まだ選んでいない利用者に、端末の言語に合わせるかを尋ねる。
/// 対話できない端末、指定がある場合、確認を省く場合は何もしない。
pub fn ask_first() {
	if variable("RUVO_LANG").is_some() || saved().is_some() || !install::interactive() {
		return;
	}

	let language = device();
	let title = format!(
		"{} ({})",
		i18n::tr("Use your device's language for Ruvo?"),
		language.name
	);
	let items = [i18n::tr("Yes"), i18n::tr("No, choose a language")];
	let result = match select(&title, &items, 0) {
		Ok(Some(0)) => save(Choice::Auto),
		Ok(Some(_)) => choose(),
		// 取り消した場合は保存せず、次回もう一度尋ねる。
		Ok(None) => Ok(()),
		Err(error) => Err(error),
	};

	if let Err(error) = result {
		eprintln!("Error: {error:#}");
	}
}

/// 矢印キーで言語を選んで保存する。
fn choose() -> Result<()> {
	let choices = Choice::all();
	let items: Vec<String> = choices.iter().map(|choice| choice.label()).collect();
	let selected = saved()
		.and_then(|saved| choices.iter().position(|&choice| choice == saved))
		.unwrap_or(0);

	match select(&i18n::tr("Choose the display language"), &items, selected)? {
		Some(index) => set(choices[index]),
		None => Ok(()),
	}
}

/// 保存して、結果をその言語で知らせる。
fn set(choice: Choice) -> Result<()> {
	save(choice)?;
	println!("Display language: {}", choice.label());

	Ok(())
}

/// `ruvo language` を実行する。
pub fn run(code: Option<&str>) -> Result<()> {
	// 値は clap が `values` の中から受け取るので、読めない名前は来ない。
	match code.and_then(Choice::from_code) {
		Some(choice) => set(choice),
		None if install::interactive() => choose(),
		None => {
			let codes: Vec<&str> = Choice::all().into_iter().map(Choice::code).collect();

			println!("Display language: {}", current().name);
			println!("Run ruvo language <{}> to change it", codes.join("|"));

			Ok(())
		}
	}
}

/// 上下の矢印キー(または j、k)で 1 つ選ぶ。Esc、q、Ctrl+C は `None`。
pub(crate) fn select(title: &str, items: &[String], mut selected: usize) -> Result<Option<usize>> {
	let term = Term::stderr();

	term.write_line(title)?;
	term.hide_cursor()?;

	// 画面の行数に収まらない一覧は、選んでいる項目の周りだけを出す。
	let rows = usize::from(term.size().0).saturating_sub(2).max(1);
	let visible = items.len().min(rows);

	let result = loop {
		let first = selected
			.saturating_sub(visible / 2)
			.min(items.len() - visible);

		for (index, item) in items.iter().enumerate().skip(first).take(visible) {
			let mark = if index == selected { ">" } else { " " };

			term.write_line(&format!("{mark} {item}"))?;
		}

		// Ctrl+C をキーとして受け取り、カーソルを戻してから終わる。
		match term.read_key_raw() {
			Ok(Key::ArrowUp | Key::Char('k')) => {
				selected = (selected + items.len() - 1) % items.len();
			}
			Ok(Key::ArrowDown | Key::Char('j') | Key::Tab) => {
				selected = (selected + 1) % items.len();
			}
			Ok(Key::Enter) => break Ok(Some(selected)),
			Ok(Key::Escape | Key::Char('q') | Key::CtrlC) => break Ok(None),
			Ok(_) => {}
			Err(error) => break Err(error),
		}

		term.clear_last_lines(visible)?;
	};

	term.show_cursor()?;

	Ok(result?)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 地域や文字コードの付いた指定も読み、対応していない言語は英語にする。
	#[test]
	fn parse_locale() {
		for (value, code) in [
			("ja_JP.UTF-8", "ja"),
			("ja-JP", "ja"),
			("fr_FR.UTF-8", "fr"),
			("zh_CN.UTF-8", "zh-CN"),
			("zh-Hans-HK", "zh-CN"),
			("zh-Hant-TW", "zh-TW"),
			("zh_HK", "zh-TW"),
			("pt-BR", "pt"),
			("in_ID", "id"),
			("sv_SE", "en"),
			("C", "en"),
		] {
			assert_eq!(parse(value).code, code, "{value}");
		}
	}

	/// Windows の識別子が、対応している言語になる。
	#[test]
	fn windows_language() {
		assert_eq!(windows_code(0x0411), "ja");
		assert_eq!(windows_code(0x0804), "zh-CN");
		assert_eq!(windows_code(0x0404), "zh-TW");
		assert_eq!(windows_code(0x041d), "en");

		for id in [
			0x0401, 0x0407, 0x040a, 0x040c, 0x0410, 0x0412, 0x0416, 0x0419,
		] {
			assert!(find(windows_code(id)).is_some_and(|language| language.code != "en"));
		}
	}
}
