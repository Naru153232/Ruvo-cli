//! アプリのカスタム要素を、描画面の上の要素の位置に重ねるようブラウザに頼む。
//!
//! 一件は一行で、番号、モジュール、表示するか、枠、見える範囲、データの順にタブで区切る。
//! `web/wasm-host.js` の `element_overlays` と一致させること。

use std::fmt::Write;

use ruvo_platform::{Overlay, OverlayContent};

#[link(wasm_import_module = "ruvo")]
unsafe extern "C" {
	/// 重ねるカスタム要素を、一覧で置き換える。
	fn element_overlays(text: *const u8, len: usize);
}

/// 一覧のうち、ネイティブの部品だけを渡す。位置は CSS のピクセル。
pub fn set_overlays(overlays: &[Overlay]) {
	let mut text = String::new();

	for overlay in overlays {
		let OverlayContent::Native { module, data, .. } = &overlay.content else {
			continue;
		};
		let (frame, clip) = (overlay.frame, overlay.clip);
		// JSON.stringify の結果と要素名には、タブと改行がない。
		let _ = writeln!(
			text,
			"{:?}\t{module}\t{}\t{} {} {} {}\t{} {} {} {}\t{data}",
			overlay.node,
			u8::from(overlay.visible),
			frame.x,
			frame.y,
			frame.width,
			frame.height,
			clip.x,
			clip.y,
			clip.width,
			clip.height,
		);
	}

	// SAFETY: 文字列は呼び出しの間だけ有効な借用で、JS は戻る前に写し取る。
	unsafe { element_overlays(text.as_ptr(), text.len()) }
}
