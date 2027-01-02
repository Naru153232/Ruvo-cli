//! 接続と更新の診断を、アプリの画面の上に重ねて描く。
//!
//! 主な機能
//! - 接続の状況と、最初の画面を出せない理由の表示
//! - 初回表示後のエラーの表示。直前の画面は下に残す
//!
//! Wayland と X11 には文字を出す共通の部品がないので、Engine と同じ部品で描く。Engine が
//! 動かなくても表示できるように、Engine は通さない。

use arboard::Clipboard;
use ruvo_platform::{
	Color, Paragraph, Point, Scene, Size, Span, TextAlign, TextStyle, TextSystem, msg,
};
use ruvo_render_cpu::CpuRenderer;
use ruvo_text_parley::ParleyText;

use super::os::language;

/// 画面の端からの距離と、文字の周りの余白。
const MARGIN: f32 = 12.0;
const PADDING: f32 = 12.0;
const FONT_SIZE: f32 = 14.0;
/// 画面の高さに対する、接続の案内の高さの上限。
const MAX_HEIGHT: f32 = 0.5;
/// エラーの画面のボタンの高さ。
const BUTTON_HEIGHT: f32 = 44.0;

/// エラーの画面で押されたボタン。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
	Copy,
	Dismiss,
	Reload,
}

/// 表示中の説明。
#[derive(Default)]
pub struct Status {
	message: Option<String>,
	/// エラーとして、画面全体にボタンと一緒に出すか。
	error: bool,
	/// 最後に描いたときの画面の大きさ。論理ピクセル。
	screen: (f32, f32),
	/// アプリの画面を一度でも表示したか。
	shown: bool,
	/// 表示中のエラーを写し終えたか。
	copied: bool,
	/// 写した文字は、これを持っている間だけほかのアプリに渡せる。
	clipboard: Option<Clipboard>,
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
			self.error = false;
		}
	}

	/// 失敗の理由を出す。最後の正常な画面は下に残る。
	pub fn fail(&mut self, message: &str) {
		self.message = Some(message.to_owned());
		self.error = true;
		self.copied = false;
	}

	/// エラーが画面を覆っているか。覆っている間は、下のアプリに操作を渡さない。
	pub fn covers(&self) -> bool {
		self.error && self.message.is_some()
	}

	/// 押した位置のボタンを返す。左から「閉じる」「コピー」「再読み込み」。
	pub fn press(&mut self, x: f32, y: f32) -> Option<Press> {
		let (width, height) = self.screen;

		if !self.covers() || y < height - BUTTON_HEIGHT - MARGIN || y > height - MARGIN {
			return None;
		}

		if x < width / 3.0 {
			self.message = None;
			Some(Press::Dismiss)
		} else if x < width * 2.0 / 3.0 {
			self.copy();
			Some(Press::Copy)
		} else {
			Some(Press::Reload)
		}
	}

	/// エラーの全文をクリップボードに写す。Engine が動かなくても使えるよう、自分でつなぐ。
	fn copy(&mut self) {
		let Some(message) = &self.message else {
			return;
		};

		if self.clipboard.is_none() {
			match Clipboard::new() {
				Ok(clipboard) => self.clipboard = Some(clipboard),
				Err(error) => eprintln!("[warn] {}", msg!("clipboard.use", error)),
			}
		}

		if let Some(clipboard) = &mut self.clipboard {
			match clipboard.set_text(message.as_str()) {
				Ok(()) => self.copied = true,
				Err(error) => eprintln!("[warn] {}", msg!("clipboard.write", error)),
			}
		}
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

		self.screen = (
			target.width as f32 / target.scale,
			target.height as f32 / target.scale,
		);

		if self.error {
			painter.draw_error(message, self.copied, target);
		} else {
			painter.draw(message, target);
		}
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

	/// エラーを画面全体に描き、下の端にボタンを3つ並べる。
	fn draw_error(&mut self, message: &str, copied: bool, target: Target<'_>) {
		let screen = Size {
			width: target.width as f32 / target.scale,
			height: target.height as f32 / target.scale,
		};
		let width = screen.width - MARGIN * 2.0;

		if width <= PADDING * 2.0 || screen.height <= BUTTON_HEIGHT + MARGIN * 3.0 {
			return;
		}

		let top = screen.height - BUTTON_HEIGHT - MARGIN;
		let mut commands = Vec::new();

		self.text.layout(&paragraph(message), Some(width)).draw(
			Point {
				x: MARGIN,
				y: MARGIN,
			},
			&mut commands,
		);
		let background = Color::from_rgba8(48, 24, 24, 255);
		let mut scene = Scene {
			size: screen,
			scale: target.scale,
			background,
			commands,
		};
		let frame = self.renderer.draw(&scene);
		let length = (frame.width as usize).min(target.width) * 4;

		for (to, from) in target
			.pixels
			.chunks_exact_mut(target.width * 4)
			.zip(frame.pixels.chunks_exact(frame.width as usize * 4))
		{
			to[..length].copy_from_slice(&from[..length]);
		}

		// 長い説明がボタンに重ならないよう、ボタンの帯は別の画像で上書きする。
		let japanese = language().is_some_and(|language| language.starts_with("ja"));
		let labels = if japanese {
			[
				"閉じる",
				if copied {
					"コピー済み"
				} else {
					"コピー"
				},
				"再読み込み",
			]
		} else {
			["Dismiss", if copied { "Copied" } else { "Copy" }, "Reload"]
		};

		scene.commands = Vec::new();
		scene.size = Size {
			width: screen.width,
			height: screen.height - top,
		};

		let column = screen.width / 3.0;

		for (label, x) in labels
			.iter()
			.zip([MARGIN, column + MARGIN, column * 2.0 + MARGIN])
		{
			let button = format!("[ {label} ]");

			self.text
				.layout(&paragraph(&button), Some(column - MARGIN * 2.0))
				.draw(Point { x, y: PADDING }, &mut scene.commands);
		}

		let frame = self.renderer.draw(&scene);
		let skip = (top * target.scale).round() as usize;

		for (to, from) in target
			.pixels
			.chunks_exact_mut(target.width * 4)
			.skip(skip)
			.zip(frame.pixels.chunks_exact(frame.width as usize * 4))
		{
			to[..length].copy_from_slice(&from[..length]);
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
