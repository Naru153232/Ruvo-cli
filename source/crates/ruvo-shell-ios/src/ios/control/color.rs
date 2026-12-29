//! 色の変換と、色を選ぶ丸い部品。

use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, sel};
use objc2_core_foundation::CGSize;
use objc2_ui_kit::{UIColor, UIColorWell, UIControlEvents, UIView};
use ruvo_platform::{Color, Control, ControlEvent, ControlKind, ControlSupport};
use ruvo_shell_ios::values;

use super::{Change, Part, listen, measured};
use crate::ios::controller::RootController;

/// 透明度を選ばせない見せ方の名前。
const OPAQUE: &str = "opaque";

/// 赤、緑、青、不透明度から色を作る。
fn rgba([r, g, b, a]: [f64; 4]) -> Retained<UIColor> {
	UIColor::initWithRed_green_blue_alpha(UIColor::alloc(), r, g, b, a)
}

/// 色を UIKit の色にする。
pub fn ui_color(color: Option<Color>) -> Option<Retained<UIColor>> {
	color.map(|color| rgba([color.r, color.g, color.b, color.a].map(f64::from)))
}

/// `#rrggbbaa` を UIKit の色にする。読めなければ None。
pub fn parse(text: &str) -> Option<Retained<UIColor>> {
	values::parse_color(text).map(rgba)
}

/// UIKit の色を `#rrggbbaa` にする。模様など、成分のない色なら None。
pub fn hex(color: &UIColor) -> Option<String> {
	let [mut r, mut g, mut b, mut a] = [0.0; 4];
	// SAFETY: 4つとも、呼び出しの間有効な CGFloat の書き込み先。
	let is_known = unsafe { color.getRed_green_blue_alpha(&mut r, &mut g, &mut b, &mut a) };

	is_known.then(|| values::format_color([r, g, b, a]))
}

/// 押すと OS の色の選択を開く部品。
pub struct Well {
	view: Retained<UIColorWell>,
}

/// 透明度を選べる部品と、選べない部品を返す。
pub fn supported(mtm: MainThreadMarker) -> [ControlSupport; 2] {
	let size = measured(&UIColorWell::new(mtm), 0.0, CGSize::new(28.0, 28.0));
	let entry = |variant, options| ControlSupport {
		kind: ControlKind::Color,
		variant,
		width: size.width as f32,
		height: size.height as f32,
		options,
	};

	[entry("", &["alpha"]), entry(OPAQUE, &[])]
}

impl Well {
	/// 部品を作る。
	pub fn new(owner: &RootController, variant: &str) -> Self {
		let view = UIColorWell::new(owner.mtm());

		view.setSupportsAlpha(variant != OPAQUE);
		listen(
			&view,
			owner,
			sel!(ruvoControlChanged:),
			UIControlEvents::ValueChanged,
		);

		Self { view }
	}
}

impl Part for Well {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 色を合わせる。
	fn update(&self, control: &Control, change: Change<'_>) {
		let shown = self.view.selectedColor().and_then(|color| hex(&color));
		let wanted = parse(&control.text);

		if change.sync && shown != wanted.as_deref().and_then(hex) {
			self.view.setSelectedColor(wanted.as_deref());
		}
	}

	/// 選んだ色を返す。
	fn event(&self) -> Option<ControlEvent> {
		hex(&*self.view.selectedColor()?).map(ControlEvent::Text)
	}
}
