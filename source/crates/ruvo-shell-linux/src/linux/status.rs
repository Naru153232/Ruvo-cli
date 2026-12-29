//! 接続と更新の診断を、アプリの画面の上に重ねて描く。
//!
//! 主な機能
//! - 接続の状況と、最初の画面を出せない理由の表示
//! - 初回表示後のエラーの表示。直前の画面は下に残す
//!
//! Wayland と X11 には文字を出す共通の部品がないので、Engine と同じ部品で描く。Engine が
//! 動かなくても表示できるように、Engine は通さない。

use ruvo_platform::{Color, Paragraph, Point, Scene, Size, Span, TextAlign, TextStyle, TextSystem};
use ruvo_render_cpu::CpuRenderer;
use ruvo_text_parley::ParleyText;

use super::os::language;

/// 画面の端からの距離と、文字の周りの余白。
const MARGIN: f32 = 12.0;
const PADDING: f32 = 12.0;
const FONT_SIZE: f32 = 14.0;
/// 画面の高さに対する、説明の高さの上限。
const MAX_HEIGHT: f32 = 0.5;

/// 表示中の説明。
#[derive(Default)]
pub struct Status {
	message: Option<String>,
	/// アプリの画面を一度でも表示したか。
	shown: bool,
	/// 説明があるときだけ持つ。フォントの一覧に時間とメモリを使うためである。
	painter: Option<Painter>,
}

/// 説明を描く部品。
struct Painter {
	text: ParleyText,
	renderer: CpuRenderer,
}

/// 描く先の画面。
pub struct Target<'a> {
	pub width: usize,
	pub height: usize,
	pub scale: f32,
	/// RGBA8 の画素。1行は `width * 4` バイト。
	pub pixels: &'a mut [u8],
}

impl Status {
	/// 表示中の説明を返す。
	pub fn message(&self) -> Option<&str> {
		self.message.as_deref()
	}

	/// 接続の案内を出す。アプリの画面を一度でも表示していれば出さない。
	#[cfg(feature = "development")]
	pub fn inform(&mut self, message: &str) {
		if !self.shown {
			self.message = Some(message.to_owned());
		}
	}

	/// 失敗の理由を出す。最後の正常な画面は下に残る。
	pub fn fail(&mut self, message: &str) {
		self.message = Some(message.to_owned());
	}

	/// 更新に成功したので、説明を消す。
	pub fn clear(&mut self) {
		self.message = None;
		self.painter = None;
		self.shown = true;
	}

	/// 説明があれば、画面の上端に重ねる。
	pub fn draw(&mut self, target: Target<'_>) {
		let Some(message) = &self.message else {
			return;
		};
		let painter = self.painter.get_or_insert_with(Painter::new);

		painter.draw(message, target);
	}
}

impl Painter {
	/// 利用者の言語に合う字形で描けるようにする。
	fn new() -> Self {
		let mut text = ParleyText::new();

		if let Some(language) = language() {
			text.set_language(&language);
			ruvo_platform::message::set_language(&language);
		}

		Self {
			text,
			renderer: CpuRenderer::new(),
		}
	}

	/// 説明を1枚の画像に描き、画面に写す。
	fn draw(&mut self, message: &str, target: Target<'_>) {
		let screen = Size {
			width: target.width as f32 / target.scale,
			height: target.height as f32 / target.scale,
		};
		let width = screen.width - MARGIN * 2.0;

		if width <= PADDING * 2.0 {
			return;
		}

		let layout = self
			.text
			.layout(&paragraph(message), Some(width - PADDING * 2.0));
		let height = (layout.size().height + PADDING * 2.0).min(screen.height * MAX_HEIGHT);
		let mut commands = Vec::new();
		let origin = Point {
			x: PADDING,
			y: PADDING,
		};

		layout.draw(origin, &mut commands);
		let scene = Scene {
			size: Size { width, height },
			scale: target.scale,
			background: Color::from_rgba8(48, 24, 24, 255),
			commands,
		};
		let frame = self.renderer.draw(&scene);
		let left = (MARGIN * target.scale).round() as usize;
		let length = (frame.width as usize).min(target.width.saturating_sub(left)) * 4;
		let rows = target
			.pixels
			.chunks_exact_mut(target.width * 4)
			.skip(left)
			.zip(frame.pixels.chunks_exact(frame.width as usize * 4));

		// 背景まで不透明に描いてあるので、混ぜずに置き換える。
		for (to, from) in rows {
			to[left * 4..left * 4 + length].copy_from_slice(&from[..length]);
		}
	}
}

/// 説明の書式を決める。
fn paragraph(message: &str) -> Paragraph {
	Paragraph {
		spans: vec![Span {
			text: message.to_owned(),
			style: TextStyle {
				size: FONT_SIZE,
				color: Color::WHITE,
				..TextStyle::default()
			},
		}],
		align: TextAlign::Start,
		rtl: false,
		wrap: true,
		ellipsis: false,
		max_lines: None,
		tabs: ruvo_platform::Tabs::default(),
		boxes: Vec::new(),
	}
}
