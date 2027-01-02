//! 開発中の全件・差分の適用と、配布版でも使うスタイルの入れ替え。

use std::collections::HashSet;

use ruvo_platform::{JsEngine, LogLevel, Platform, TextSystem};
use ruvo_protocol::{Asset, EngineMessage, Style, Update};

use super::{Engine, StyleSet};
use crate::restyle::mark_matching;
use crate::tree::Reach;

/// 最新の CSS 一覧か、表示中の一覧から削除するファイルだけを保持する。
#[derive(Default)]
pub(super) struct PendingStyles {
	replace: Option<Vec<Style>>,
	removed: Vec<String>,
}

impl PendingStyles {
	/// 全件の空配列は全消去。差分で空なら、削除だけを直前の状態に重ねる。
	fn stage(&mut self, current: &StyleSet, styles: Vec<Style>, removed: &[String], full: bool) {
		if full || !styles.is_empty() {
			self.replace = Some(styles);
			self.removed.clear();
			return;
		}

		if removed.is_empty() {
			return;
		}

		if let Some(styles) = &mut self.replace {
			styles.retain(|style| !removed.contains(&style.id));
		} else {
			for id in current.ids() {
				if removed.contains(id) && !self.removed.contains(id) {
					self.removed.push(id.clone());
				}
			}
		}
	}
}

/// 評価が成功するまで、素材の内容を複製せず、最後に届いた版だけを持つ。
#[derive(Default)]
pub(super) struct PendingAssets {
	assets: Vec<Asset>,
	removed: Vec<String>,
	full: bool,
}

impl PendingAssets {
	/// 再接続の全件はそれまでの変更を置き換える。以後の差分も登録順を保って重ねる。
	fn stage(&mut self, assets: Vec<Asset>, removed: &[String], full: bool) {
		if full {
			self.assets = assets;
			self.removed.clear();
			self.full = true;
			return;
		}

		if assets.is_empty() && removed.is_empty() {
			return;
		}

		if !self.assets.is_empty() || !self.removed.is_empty() {
			let changed: HashSet<_> = assets
				.iter()
				.map(|asset| &asset.id)
				.chain(removed)
				.collect();

			self.assets.retain(|asset| !changed.contains(&asset.id));
			self.removed.retain(|id| !changed.contains(id));
		}

		// 全件から外したものは、確定時に表示中の一覧と照合して削除する。
		if !self.full {
			self.removed.extend_from_slice(removed);
		}

		if self.assets.is_empty() {
			self.assets = assets;
		} else {
			self.assets.extend(assets);
		}
	}
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 開発サーバーから届いた変更を反映し、結果をサーバーに返す。失敗しても前の画面を保つ。
	pub fn apply_update(&mut self, update: Update) {
		let start = self.platform.now();
		let full = update.is_snapshot();

		self.set_allow_http(update.allow_http);
		self.pending_assets
			.stage(update.assets, &update.removed, update.full_assets);
		self.pending_styles
			.stage(&self.styles, update.styles, &update.removed, full);
		let restart = self.js.needs_restart();

		self.scripts
			.stage(update.modules, update.removed, full, restart);
		let result = self.resume_script().and_then(|()| {
			self.scripts
				.apply(&mut self.js, &update.entry, update.reset_state)
		});

		// 新しい要素を処理する前に素材と CSS を確定する。失敗時は旧画面を残す。
		if matches!(result, Ok(true)) {
			self.replace_stopped_tree();
			let assets = std::mem::take(&mut self.pending_assets);
			let styles = std::mem::take(&mut self.pending_styles);

			self.apply_assets(assets.assets, &assets.removed, assets.full);
			self.apply_styles(styles.replace, &styles.removed);
		}

		let errors = self.collect(false);
		let failure = match result {
			Ok(true) => None,
			Ok(false) => Some(errors.first().cloned().unwrap_or_default()),
			Err(error) => Some(error),
		};
		// 評価中の例外は `failure` と同じなので、2回送らない。
		let rest = if failure.is_some() {
			&errors[errors.len().min(1)..]
		} else {
			&errors[..]
		};

		match failure {
			None => {
				let ms = self.platform.now() - start;

				self.platform.send(EngineMessage::Applied {
					rev: update.rev,
					ms,
				});
			}
			Some(error) => self.report(&error, Some(update.rev)),
		}

		for error in rest {
			self.report(error, None);
		}

		self.settle();
	}

	/// 設定の `allowHttp` を、宛先を調べる各機能に伝える。
	pub(super) fn set_allow_http(&mut self, allowed: bool) {
		self.services.allow_http = allowed;
		self.media.allow_http = allowed;
	}

	/// 暗号化しない通信を許しているか。
	pub(crate) fn allows_http(&self) -> bool {
		self.services.allow_http
	}

	/// スタイルを入れ替える。JSは動かさない。
	pub(super) fn apply_styles(&mut self, styles: Option<Vec<Style>>, removed: &[String]) {
		if styles.is_none() && removed.is_empty() {
			return;
		}

		let before = self.styles.snapshot();

		if let Some(styles) = styles {
			// `ruvo dev` は同じ検査をして自分で表示するので、開発サーバーには送らない。
			for warning in self.styles.replace(styles) {
				self.platform.log(LogLevel::Warn, &warning);
			}
		} else if !self.styles.remove(removed) {
			return;
		}

		self.sync_font_faces();
		self.tree.depends_on_siblings = self.styles.depends_on_siblings;
		self.tree.has_containers = self.styles.has_containers;
		self.tree.outer = Some(self.styles.outer_names());

		match self.styles.changed_since(&before) {
			Some(rules) => mark_matching(&mut self.tree, &rules),
			None => self.restyle_all(),
		}
	}

	/// すべての要素のスタイルを計算し直す印を付ける。
	pub(super) fn restyle_all(&mut self) {
		let root = self.tree.root.map(|root| (root, Reach::Subtree));

		self.tree.restyle.extend(root);
		self.dirty = true;
	}
}
