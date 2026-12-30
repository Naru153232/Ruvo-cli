//! 文字の影(CSSの `text-shadow`)を、文字の描画命令から作る。

use crate::{Brush, Color, Command, Filter, Transform};

/// 文字に付ける影の1つ。長さは論理ピクセル。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
	pub x: f32,
	pub y: f32,
	/// CSSの値。標準偏差はその半分。
	pub blur: f32,
	pub color: Color,
}

/// 同じ影を持つ、続いた文字をまとめて、文字の奥に影を加える。
///
/// まとめるのは、行や書式ごとに分けてぼかす手間を減らすため。影のない文字では何もしない。
pub struct ShadowCaster<'a> {
	shadows: &'a [TextShadow],
	/// まとめている文字の命令が始まる位置。
	start: usize,
	/// 色の付いた字形を含みうるか。
	colored: bool,
}

impl<'a> ShadowCaster<'a> {
	/// 何もまとめていない状態で始める。`colored` は、絵文字を含みうるか。
	pub fn new(colored: bool) -> Self {
		Self {
			shadows: &[],
			start: 0,
			colored,
		}
	}

	/// 続けて `shadows` を持つ文字を描く前に呼ぶ。前の文字と影が違えば、前の文字の影を加える。
	pub fn follow(&mut self, shadows: &'a [TextShadow], commands: &mut Vec<Command>) {
		if shadows == self.shadows {
			return;
		}

		self.finish(commands);
		(self.shadows, self.start) = (shadows, commands.len());
	}

	/// まとめていた文字の奥に、影を加える。最後の文字を描いた後にも呼ぶ。
	pub fn finish(&mut self, commands: &mut Vec<Command>) {
		let shadows = std::mem::take(&mut self.shadows);

		if shadows.is_empty() || self.start >= commands.len() {
			return;
		}

		let mut cast = Vec::new();

		// 先に書いた影ほど手前になる。
		for shadow in shadows.iter().rev() {
			if !shadow.color.is_transparent() {
				self.cast(shadow, &commands[self.start..], &mut cast);
			}
		}

		commands.splice(self.start..self.start, cast);
	}

	/// 文字の命令を写し、位置と色とぼかしを影のものに変える。
	fn cast(&self, shadow: &TextShadow, text: &[Command], cast: &mut Vec<Command>) {
		let mut filters = Vec::new();
		let mut color = shadow.color;

		// 絵文字は指定した色で描けないので、描いた後に形だけを残して塗る。
		if self.colored {
			filters.push(silhouette(color));
			color = Color { a: 1.0, ..color };
		}

		if shadow.blur > 0.0 {
			filters.push(Filter::Blur(shadow.blur / 2.0));
		}

		let is_filtered = !filters.is_empty();

		cast.push(Command::PushTransform(Transform::translate(
			shadow.x, shadow.y,
		)));

		if is_filtered {
			cast.push(Command::PushFilter(filters));
		}

		cast.extend(text.iter().cloned().map(|mut command| {
			recolor(&mut command, color);
			command
		}));

		if is_filtered {
			cast.push(Command::PopFilter);
		}

		cast.push(Command::PopTransform);
	}
}

/// 文字の配置が作った命令の色を変える。
pub fn recolor(command: &mut Command, color: Color) {
	match command {
		Command::Glyphs(run) => run.color = color,
		Command::Text(run) => run.style.color = color,
		Command::Fill { brush, .. } | Command::Stroke { brush, .. } => {
			*brush = Brush::Solid(color);
		}
		_ => {}
	}
}

/// 文字の配置が作った命令から、影を除く。文字の配置は、影のほかに変形を使わない。
pub fn remove_shadows(commands: &mut Vec<Command>) {
	let mut depth = 0usize;

	commands.retain(|command| match command {
		Command::PushTransform(_) => {
			depth += 1;
			false
		}
		Command::PopTransform => {
			depth = depth.saturating_sub(1);
			false
		}
		_ => depth == 0,
	});
}

/// 色の付いた絵文字になりうる文字を含むかを返す。
pub fn has_color_glyphs(text: &str) -> bool {
	text.chars().any(|character| {
		matches!(
			character,
			'\u{20e3}'
				| '\u{231a}'..='\u{23ff}'
				| '\u{2600}'..='\u{27bf}'
				| '\u{2b00}'..='\u{2bff}'
				| '\u{fe0f}'
				| '\u{1f000}'..='\u{1faff}'
		)
	})
}

/// 形を残し、色だけを `color` に置き換える効果を返す。
fn silhouette(color: Color) -> Filter {
	let mut matrix = [0.0; 20];

	matrix[4] = color.r;
	matrix[9] = color.g;
	matrix[14] = color.b;
	matrix[18] = color.a;
	Filter::Matrix(matrix)
}
