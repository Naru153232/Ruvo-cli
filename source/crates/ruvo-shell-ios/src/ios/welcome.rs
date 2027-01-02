//! 開発版で、アプリの画面がまだない間に出す案内。
//!
//! 主な機能
//! - マスコット、ロゴ、状態の説明を中央に並べる

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::NSString;
use objc2_ui_kit::{
	NSTextAlignment, UIColor, UIImage, UIImageOrientation, UIImageView, UILabel, UIView,
};
use ruvo_render_cpu::CpuRenderer;

const MASCOT: &str = include_str!("../../assets/mascot.svg");
const LOGO: &str = include_str!("../../assets/logo.svg");
const MASCOT_SIZE: CGSize = CGSize::new(132.0, 132.0);
const LOGO_SIZE: CGSize = CGSize::new(151.0, 65.0);
const GAP: f64 = 16.0;
const MESSAGE_HEIGHT: f64 = 110.0;

/// 案内を構成するビュー。複製しても、同じビューを指す。
#[derive(Clone)]
pub struct Welcome {
	root: Retained<UIView>,
	mascot: Retained<UIImageView>,
	logo: Retained<UIImageView>,
	message: Retained<UILabel>,
}

impl Welcome {
	/// ビューを作る。位置は [`Welcome::layout`] で決める。
	pub fn new(mtm: MainThreadMarker) -> Self {
		let root = UIView::new(mtm);
		let mut renderer = CpuRenderer::new();
		let mascot = picture(mtm, &mut renderer, MASCOT, MASCOT_SIZE);
		let logo = picture(mtm, &mut renderer, LOGO, LOGO_SIZE);
		let message = UILabel::new(mtm);

		root.setBackgroundColor(Some(&UIColor::systemBackgroundColor()));
		root.setUserInteractionEnabled(false);
		// 後から足す OS の部品や動かす層より手前に出す。
		root.layer().setZPosition(super::moving::FRONT_Z * 2.0);
		message.setNumberOfLines(5);
		message.setTextAlignment(NSTextAlignment::Center);
		// SAFETY: 有効な色を渡している。ラベルが参照を保持する。
		unsafe { message.setTextColor(Some(&UIColor::secondaryLabelColor())) };
		root.addSubview(&mascot);
		root.addSubview(&logo);
		root.addSubview(&message);

		Self {
			root,
			mascot,
			logo,
			message,
		}
	}

	/// 画面に足すビュー。
	pub fn view(&self) -> &UIView {
		&self.root
	}

	/// 読み上げの対象になる説明。
	pub fn label(&self) -> &UILabel {
		&self.message
	}

	/// 状態の説明を入れ替える。
	pub fn set_message(&self, message: &str) {
		self.message.setText(Some(&NSString::from_str(message)));
	}

	/// `bounds` の全体を覆い、中身を中央にそろえる。低い画面ではマスコットを省く。
	pub fn layout(&self, bounds: CGRect) {
		let size = bounds.size;
		let tall = size.height >= 420.0;
		let picture = if tall { MASCOT_SIZE.height + GAP } else { 0.0 };
		let height = picture + LOGO_SIZE.height + GAP + MESSAGE_HEIGHT;
		let mut top = ((size.height - height) / 2.0).max(0.0);
		let centered = |item: CGSize, y: f64| {
			CGRect::new(CGPoint::new((size.width - item.width) / 2.0, y), item)
		};

		self.root.setFrame(bounds);
		self.mascot.setHidden(!tall);
		self.mascot.setFrame(centered(MASCOT_SIZE, top));
		top += picture;
		self.logo.setFrame(centered(LOGO_SIZE, top));
		top += LOGO_SIZE.height + GAP;
		self.message.setFrame(centered(
			CGSize::new((size.width - 48.0).max(0.0), MESSAGE_HEIGHT),
			top,
		));
	}
}

/// 同梱の SVG を 3 倍の解像度で画像にする。読めなければ、空のままにする。
fn picture(
	mtm: MainThreadMarker,
	renderer: &mut CpuRenderer,
	xml: &str,
	size: CGSize,
) -> Retained<UIImageView> {
	let view = UIImageView::initWithImage(UIImageView::alloc(mtm), None);
	let Ok(vector) = ruvo_svg::parse(xml.as_bytes()) else {
		return view;
	};
	let scene = ruvo_platform::Scene {
		size: vector.size,
		scale: (size.width * 3.0) as f32 / vector.size.width,
		background: ruvo_platform::Color::TRANSPARENT,
		commands: vector.commands,
	};

	if let Some(image) = super::surface::image(renderer, &scene) {
		let image =
			UIImage::imageWithCGImage_scale_orientation(&image, 3.0, UIImageOrientation::Up);

		view.setImage(Some(&image));
	}

	view
}
