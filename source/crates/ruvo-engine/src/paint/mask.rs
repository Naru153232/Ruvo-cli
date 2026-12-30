//! `mask` の画像を、中身に掛ける命令の並びにする。

use std::sync::Arc;

use ruvo_platform::{Brush, Color, Command, Filter, Rect};

use super::Painter;
use super::boxes::outer_shape;
use crate::css::style::Style;
use crate::tree::Node;

/// 明るさを不透明度に変える色の行列。
const LUMINANCE: [f32; 20] = {
	let mut matrix = [0.0; 20];

	matrix[15] = 0.2126;
	matrix[16] = 0.7152;
	matrix[17] = 0.0722;
	matrix
};

impl Painter<'_> {
	/// マスクのまとまりを始める。始めたら真を返し、呼んだ側が `PopMask` で終える。
	pub(super) fn begin_mask(&mut self, node: &Node, style: &Style, rect: Rect) -> bool {
		if !style
			.paint
			.mask
			.as_ref()
			.is_some_and(|mask| mask.is_shown())
		{
			return false;
		}

		let mask = self.mask_commands(node, style, rect);

		self.commands.push(Command::PushMask(Arc::new(mask)));
		true
	}

	/// マスクの画像を、奥から順に重ねて描く命令を返す。
	///
	/// 読み込んでいる途中の画像は何も塗らないので、読み込み終わるまで中身は見えない。
	fn mask_commands(&mut self, node: &Node, style: &Style, rect: Rect) -> Vec<Command> {
		let whole = outer_shape(style, rect);
		let held = std::mem::take(&mut self.commands);
		let layers = style.paint.mask.iter().flat_map(|mask| mask.layers());
		let mut result: Vec<Command> = Vec::new();

		for (index, item) in layers.enumerate() {
			if item.luminance {
				// 半透明の色は、黒に重ねると、明るさに不透明度を掛けた値になる。
				self.commands
					.push(Command::PushFilter(vec![Filter::Matrix(LUMINANCE)]));
				self.commands.push(Command::Fill {
					shape: rect.into(),
					brush: Brush::Solid(Color::BLACK),
				});
			}

			self.background_layer(node, style, rect, whole, &item.layer);

			if item.luminance {
				self.commands.push(Command::PopFilter);
			}

			let own = std::mem::take(&mut self.commands);

			if item.intersects && index > 0 {
				result.insert(0, Command::PushMask(Arc::new(own)));
				result.push(Command::PopMask);
			} else {
				result.extend(own);
			}
		}

		self.commands = held;
		result
	}
}
