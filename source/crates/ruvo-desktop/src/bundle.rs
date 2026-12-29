//! 配布版に同梱したファイルを読む。
//!
//! 主な機能
//! - アプリの名前、識別子、画面のコードと素材の読み込み
//!
//! 開発サーバーから届くコードは、ここでは扱わない。

// 開発版は同梱した中身を使わないので、未使用の警告を出さない。
#![cfg_attr(feature = "development", allow(dead_code))]

use ruvo_platform::msg;
use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

/// 同梱したアプリ。
pub struct Bundle {
	/// 利用者に見せる名前。
	pub name: String,
	/// 保存先を分ける識別子。
	pub identifier: String,
	/// ウィンドウのアイコンの RGBA の画素。指定のないアプリは持たない。
	pub window_icon: Option<Vec<u8>>,
	/// 起動のときに一度だけ使うファイル。
	files: Cell<Option<Files>>,
}

/// 画面のコードと、スタイルと素材。
pub(crate) struct Files {
	pub script: String,
	pub resources: Vec<u8>,
}

impl Bundle {
	/// `root` のファイルだけを読む。作業ディレクトリや環境変数は参照しない。
	pub fn read(root: &Path) -> io::Result<Self> {
		let data: Value = serde_json::from_slice(&fs::read(root.join("application.json"))?)?;
		let text = |name: &str| {
			data[name]
				.as_str()
				.filter(|value| !value.is_empty())
				.map(str::to_owned)
				.ok_or_else(|| io::Error::other(msg!("app.no_resource", name)))
		};

		Ok(Self {
			name: text("name")?,
			identifier: text("identifier")?,
			window_icon: fs::read(root.join("window-icon.rgba")).ok(),
			files: Cell::new(Some(Files {
				script: fs::read_to_string(root.join("application.js"))?,
				resources: fs::read(root.join("resources.json"))?,
			})),
		})
	}

	/// ファイルの中身を取り出す。Engine が読んだ後まで残さないよう、二度目は `None` を返す。
	pub(crate) fn take_files(&self) -> Option<Files> {
		self.files.take()
	}
}
