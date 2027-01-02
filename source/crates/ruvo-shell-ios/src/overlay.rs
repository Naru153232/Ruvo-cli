//! 描画面に重ねる UIKit の部品のうち、枠の外に効果を描くものの切り抜き。

use ruvo_platform::{ControlKind, Overlay, OverlayContent};

/// ガラス、タブバー、ツールバーの影、ボタンを押したときの広がりやフォーカスを四角く切らない。
/// スクロールなどで枠の一部が隠れたときは切り抜く。ほかの部品は作成時の設定を保つ。
pub fn clip_shadow(overlay: &Overlay) -> Option<bool> {
	let shadowed = match &overlay.content {
		OverlayContent::Glass { .. } => true,
		OverlayContent::Native { module, .. } => module == "tabBar" || module == "toolbar",
		OverlayContent::Control(control) => control.kind == ControlKind::Button,
		OverlayContent::Video { .. } => false,
	};

	shadowed.then_some(overlay.clip != overlay.frame)
}

/// アクセサリーの欄を持つタブバーは、欄の中身を Ruvo が手前の面に描くので、その面より下に置く。
pub fn under_content(content: &OverlayContent) -> bool {
	matches!(
		content,
		OverlayContent::Native { module, data, .. }
			if module == "tabBar" && data.contains("\"accessory\":true")
	)
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::{Control, Rect};

	/// 表示全体が画面に収まる部品を作る。
	fn shown(content: OverlayContent) -> Overlay {
		let frame = Rect::new(14.5, 40.25, 80.0, 36.0);

		Overlay {
			node: 1,
			content,
			frame,
			clip: frame,
			visible: true,
			blocked: false,
			lifted: false,
		}
	}

	/// 同じボタンをスクロールで隠し、戻したときにもクリップが外れる。
	#[test]
	fn buttons_keep_effects_only_when_fully_visible() {
		for variant in ["", "bordered", "prominent"] {
			let mut button = Control::new(ControlKind::Button);

			button.variant = variant.into();

			let mut overlay = shown(OverlayContent::Control(button));

			assert_eq!(clip_shadow(&overlay), Some(false));
			overlay.clip = overlay.frame.intersect(&Rect::new(0.0, 50.0, 200.0, 100.0));
			assert_eq!(clip_shadow(&overlay), Some(true));
			overlay.clip = overlay.frame.intersect(&Rect::new(0.0, 0.0, 90.0, 100.0));
			assert_eq!(clip_shadow(&overlay), Some(true));
			overlay.clip = overlay.frame;
			assert_eq!(clip_shadow(&overlay), Some(false));
		}
	}

	/// ガラスとタブバーは従来どおり。ほかの入力部品は常に切り抜いたままにする。
	#[test]
	fn other_overlays_keep_their_clips() {
		let glass = shown(OverlayContent::Glass {
			clear: false,
			tint: None,
			radius: 16.0,
			interactive: true,
			container: None,
		});
		let tabs = shown(OverlayContent::Native {
			module: "tabBar".into(),
			data: String::new(),
			icons: Vec::new(),
		});
		let field = shown(OverlayContent::Control(Control::new(ControlKind::Search)));

		assert_eq!(clip_shadow(&glass), Some(false));
		assert_eq!(clip_shadow(&tabs), Some(false));
		assert_eq!(clip_shadow(&field), None);
	}
}
