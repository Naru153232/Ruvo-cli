//! Engine が持つ内容と、前回送った内容との差分。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ruvo_protocol::{Asset, Module, Style};

use crate::UpdateSet;

/// Engine が持つべき全内容。評価順に並ぶ。
#[derive(Default)]
pub(crate) struct State {
	/// CLI 専用。更新プロトコルや配布ファイルに載せない。
	pub ui: crate::UiReport,
	/// CLI 専用。`<WidgetElement>` で定義したウィジェット。
	pub widgets: Vec<crate::WidgetDefinition>,
	/// SDK のうち import が到達したものだけを参照する。
	pub sdk: Vec<&'static Module>,
	pub modules: Vec<Module>,
	pub styles: Vec<Style>,
	pub assets: Vec<Arc<Asset>>,
}

impl State {
	/// SDK を先に渡す。保存時は参照を比較し、送信するモジュールだけをコピーする。
	pub fn all_modules(&self) -> impl Iterator<Item = &Module> {
		self.sdk.iter().copied().chain(&self.modules)
	}
}

/// `before` を持つ Engine を `state` にする更新。
pub(crate) fn between(entry: &str, before: &State, state: &State) -> UpdateSet {
	let old_modules: HashMap<&str, &Module> =
		before.all_modules().map(|m| (m.id.as_str(), m)).collect();
	let alive: HashSet<&str> = (state.all_modules().map(|m| m.id.as_str()))
		.chain(state.styles.iter().map(|s| s.id.as_str()))
		.chain(state.assets.iter().map(|a| a.id.as_str()))
		.collect();

	// CSS Modules は同じ id がモジュールとスタイルの両方にある。
	let mut gone = HashSet::new();

	UpdateSet {
		entry: entry.to_string(),
		// ソースマップだけの変化(コメントの編集など)では再読み込みしない。
		modules: state
			.all_modules()
			.filter(|m| {
				old_modules
					.get(m.id.as_str())
					.is_none_or(|old| !std::ptr::eq(*old, *m) && old.code != m.code)
			})
			.cloned()
			.collect(),
		styles: changed_styles(&before.styles, &state.styles),
		assets: changed_assets(&before.assets, &state.assets),
		// 設定は変換の状態に含まれないので、呼び出し側が入れる。
		allow_http: false,
		removed: (before.all_modules().map(|m| &m.id))
			.chain(before.styles.iter().map(|s| &s.id))
			.chain(before.assets.iter().map(|a| &a.id))
			.filter(|id| !alive.contains(id.as_str()) && gone.insert(id.as_str()))
			.cloned()
			.collect(),
		widgets: state.widgets.clone(),
	}
}

/// Engine は空でない styles を全体とみなして置き換える。そのため、外れた分を除いて
/// 内容か順序が変われば全件を返し、変わらなければ空にする。
fn changed_styles(before: &[Style], now: &[Style]) -> Vec<Style> {
	let kept = before
		.iter()
		.filter(|old| now.iter().any(|style| style.id == old.id));

	if kept.eq(now.iter()) {
		Vec::new()
	} else {
		now.to_vec()
	}
}

/// 新しい asset と、中身が変わった asset。
fn changed_assets(before: &[Arc<Asset>], now: &[Arc<Asset>]) -> Vec<Asset> {
	let old: HashMap<_, _> = before.iter().map(|a| (a.id.as_str(), a)).collect();

	now.iter()
		.filter(|asset| {
			old.get(asset.id.as_str())
				.is_none_or(|prev| !Arc::ptr_eq(prev, asset) && prev.data != asset.data)
		})
		.map(|asset| (**asset).clone())
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::Compiler;
	use std::fs;

	/// 記述だけの変更では素材を共有し、変換失敗後にも直前の内容を送れる。
	#[test]
	fn assets_are_shared_until_replaced() {
		let dir = tempfile::tempdir().unwrap();
		let main = dir.path().join("entry.ts");
		let image = dir.path().join("pic.png");
		let source = "import pic from './pic.png'; export default pic;";

		fs::write(&main, source).unwrap();
		fs::write(&image, b"first").unwrap();
		let mut compiler = Compiler::new(dir.path(), "entry.ts");
		let first = compiler.build_all().unwrap().assets;
		let original = compiler.assets["pic.png"].clone();

		fs::write(&main, format!("{source} // edit")).unwrap();
		let edit = compiler.apply_changes(std::slice::from_ref(&main)).unwrap();

		assert!(edit.assets.is_empty());
		assert!(Arc::ptr_eq(
			&original,
			&compiler.sent.as_ref().unwrap().assets[0]
		));
		assert!(
			compiler
				.apply_changes(std::slice::from_ref(&image))
				.unwrap()
				.assets
				.is_empty()
		);

		fs::write(&image, b"next").unwrap();
		fs::write(&main, "export default (").unwrap();
		assert!(compiler.apply_changes(&[main.clone(), image]).is_err());
		assert_eq!(compiler.snapshot().unwrap().assets, first);

		fs::write(&main, source).unwrap();
		let fixed = compiler.apply_changes(&[main]).unwrap();

		assert_eq!(fixed.assets.len(), 1);
		assert_eq!(fixed.assets[0].data, b"next");
		assert_eq!(Arc::strong_count(&original), 1);
	}
}
