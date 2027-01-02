//! アプリを開けるリンクの接頭辞を検査し、各 OS の登録に使う形へ直す。

use anyhow::{Result, ensure};

/// 登録できる接頭辞の数と、一件の長さ。
const MAX_LINKS: usize = 16;
const MAX_LENGTH: usize = 200;

/// アプリが受け取ると危険か、OS やブラウザがほかの用途に使うスキーム。
///
/// https のリンクには、サイトの所有の確認と本番の署名が必要になるため、まだ登録できない。
const RESERVED: [&str; 24] = [
	"about",
	"android-app",
	"app-settings",
	"blob",
	"content",
	"data",
	"facetime",
	"file",
	"ftp",
	"geo",
	"http",
	"https",
	"intent",
	"itms",
	"itms-apps",
	"javascript",
	"mailto",
	"maps",
	"market",
	"sms",
	"tel",
	"vnd",
	"ws",
	"wss",
];

/// `scheme://host/path` を3つに分ける。パスは先頭の `/` を含み、なければ空。
fn split(link: &str) -> Option<(&str, &str, &str)> {
	let (scheme, rest) = link.split_once("://")?;
	let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));

	Some((scheme, host, path))
}

/// URL Types の独自スキームにもリンクと同じ予約語の制限を適用する。
pub(crate) fn url_scheme(name: &str) -> bool {
	name.len() <= MAX_LENGTH
		&& name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
		&& name
			.bytes()
			.all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c))
		&& !RESERVED
			.iter()
			.any(|reserved| name.eq_ignore_ascii_case(reserved))
}

/// Router の `linkPrefixes` と両方の OS が同じ意味に読む形だけを許す。
fn valid(link: &str) -> bool {
	let Some((scheme, host, path)) = split(link) else {
		return false;
	};
	let word = |text: &str, symbols: &[u8]| {
		!text.is_empty()
			&& text
				.bytes()
				.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || symbols.contains(&c))
	};
	let segment = |text: &str| {
		!text.is_empty()
			&& text != "."
			&& text != ".."
			&& text
				.bytes()
				.all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c))
	};

	link.len() <= MAX_LENGTH
		&& scheme.starts_with(|c: char| c.is_ascii_lowercase())
		&& word(scheme, b"+-.")
		&& !RESERVED.contains(&scheme)
		&& word(host, b"-.")
		&& (path.is_empty() || path[1..].split('/').all(segment))
}

/// 設定に書かれた接頭辞をすべて調べる。
pub fn check(links: &[String]) -> Result<()> {
	ensure!(
		links.len() <= MAX_LINKS,
		"At most {MAX_LINKS} links are allowed"
	);

	for (index, link) in links.iter().enumerate() {
		ensure!(
			valid(link),
			"links {link:?} cannot be used. Give an app-specific scheme starting with a lowercase letter and a host, such as myapp://library"
		);
		ensure!(
			!links[..index].contains(link),
			"Duplicate links entry {link:?}"
		);
	}

	Ok(())
}

/// 検査済みの接頭辞から、重複を除いたスキームを取り出す。
pub fn schemes(links: &[String]) -> Vec<&str> {
	let mut schemes = Vec::new();

	for (scheme, _, _) in links.iter().filter_map(|link| split(link)) {
		if !schemes.contains(&scheme) {
			schemes.push(scheme);
		}
	}

	schemes
}

/// Android の Activity に加える設定。検査で XML の記号を除いているため、そのまま埋め込める。
pub fn intent_filters(links: &[String]) -> String {
	let mut output = String::new();

	for (scheme, host, path) in links.iter().filter_map(|link| split(link)) {
		// 接頭辞の途中で区切れる値も OS からは届くので、境界は Router が確かめる。
		let path = if path.is_empty() {
			String::new()
		} else {
			format!(r#" android:pathPrefix="{path}""#)
		};

		output.push_str(&format!(
			r#"<intent-filter>
				<action android:name="android.intent.action.VIEW" />
				<category android:name="android.intent.category.DEFAULT" />
				<category android:name="android.intent.category.BROWSABLE" />
				<data android:scheme="{scheme}" android:host="{host}"{path} />
			</intent-filter>
			"#
		));
	}

	output.trim_end().to_owned()
}
