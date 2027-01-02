//! 描きながら、描画面の上に OS の表示を重ねる要素を集める。
//!
//! 描画命令の変形、切り抜き、透明度と同じ順に積み、要素の画面上の位置と見える範囲を求める。
//! 手前に描く固定の要素と重なる表示は隠す。OS の表示は描画面より常に手前に出るためである。

use ruvo_platform::{NodeId, Overlay, OverlayContent, Projection, Rect, Transform};

/// 描いている位置の変形、切り抜き、透明度。
#[derive(Default)]
pub struct Stack {
	transforms: Vec<Projection>,
	clips: Vec<Rect>,
	opacity: Vec<f32>,
	/// 描いている固定の要素の順番。根は 0。
	layer: usize,
	/// 固定の要素の、画面上の範囲。添え字に 1 を足したものが順番になる。
	fixed: Vec<Rect>,
	/// 集めた表示と、それを描いた固定の要素の順番。
	found: Vec<(Overlay, usize)>,
}

/// 四角形を変形し、それを囲む四角形を返す。見えない位置なら大きさは 0。
pub(super) fn bounds(transform: &Projection, rect: Rect) -> Rect {
	transform.bounds(rect).unwrap_or_default()
}

/// 二つの範囲が、面積を持って重なるか。
fn overlaps(a: &Rect, b: &Rect) -> bool {
	let both = a.intersect(b);

	both.width > 0.0 && both.height > 0.0
}

impl Stack {
	/// 今の変形を返す。
	pub(super) fn transform(&self) -> Projection {
		self.transforms
			.last()
			.copied()
			.unwrap_or_else(|| Transform::IDENTITY.into())
	}

	/// 変形を重ねる。`inner` は今の座標で表したもの。
	pub fn push_transform(&mut self, inner: &Projection) {
		let next = self.transform().then_inner(inner);

		self.transforms.push(next);
	}

	pub fn pop_transform(&mut self) {
		self.transforms.pop();
	}

	/// はみ出しの切り抜きを重ねる。
	pub fn push_clip(&mut self, rect: Rect) {
		let rect = bounds(&self.transform(), rect);
		let next = match self.clips.last() {
			Some(outer) => outer.intersect(&rect),
			None => rect,
		};

		self.clips.push(next);
	}

	pub fn pop_clip(&mut self) {
		self.clips.pop();
	}

	/// 透明度を掛ける。
	pub fn push_opacity(&mut self, opacity: f32) {
		let next = self.opacity.last().copied().unwrap_or(1.0) * opacity;

		self.opacity.push(next);
	}

	pub fn pop_opacity(&mut self) {
		self.opacity.pop();
	}

	/// 祖先から掛け合わせた、今の透明度を返す。
	pub fn alpha(&self) -> f32 {
		self.opacity.last().copied().unwrap_or(1.0)
	}

	/// 集めた表示の数を返す。
	pub fn len(&self) -> usize {
		self.found.len()
	}

	/// `from` 番目より後の表示に、手前の面の上に重ねる印を付ける。
	/// ガラスは面の上に重ねられないので、含むときは何もせず `false` を返す。
	pub fn lift(&mut self, from: usize) -> bool {
		let inside = &mut self.found[from..];
		let glass = (inside.iter())
			.any(|(overlay, _)| matches!(overlay.content, OverlayContent::Glass { .. }));

		if !glass {
			inside
				.iter_mut()
				.for_each(|(overlay, _)| overlay.lifted = true);
		}

		!glass
	}

	/// 標準シートの背面はホストが保存した写しで表示する。操作部品の添字を保ったままガラスを隠す。
	pub(super) fn hide_background_glass(&mut self) {
		for (overlay, _) in &mut self.found {
			if matches!(overlay.content, OverlayContent::Glass { .. }) {
				overlay.visible = false;
			}
		}
	}

	/// 透明な背景を描く直前までに置いた部品は、背景越しの操作を受け取らない。
	pub fn block_behind(&mut self) {
		for (overlay, _) in &mut self.found {
			overlay.blocked = true;
		}
	}

	/// 固定の要素を描き始める。`rect` は画面上の範囲。
	pub fn begin_fixed(&mut self, rect: Rect) {
		self.fixed.push(rect);
		self.layer = self.fixed.len();
	}

	/// 今の位置の `rect` のうち、画面に見える範囲。透明なら大きさは 0。
	pub fn shown(&self, rect: Rect, screen: Rect) -> Rect {
		if self.opacity.last().copied().unwrap_or(1.0) <= 0.01 {
			return Rect::default();
		}

		let frame = bounds(&self.transform(), rect);

		match self.clips.last() {
			Some(clip) => clip.intersect(&screen).intersect(&frame),
			None => screen.intersect(&frame),
		}
	}

	/// 要素の中身の枠 `rect` に表示を重ねる。`screen` は画面全体。
	/// 画面に見えるかを返す。
	pub fn add(&mut self, node: NodeId, content: OverlayContent, rect: Rect, screen: Rect) -> bool {
		let frame = bounds(&self.transform(), rect);
		let clip = match self.clips.last() {
			Some(clip) => clip.intersect(&screen),
			None => screen,
		};
		let clip = clip.intersect(&frame);
		let opaque = self.opacity.last().copied().unwrap_or(1.0) > 0.01;
		let overlay = Overlay {
			blocked: false,
			lifted: false,
			node,
			content,
			frame,
			clip,
			visible: opaque && clip.width > 0.0 && clip.height > 0.0,
		};

		let visible = overlay.visible;

		self.found.push((overlay, self.layer));
		visible
	}

	/// 集めた表示を返す。後から描いた固定の要素の下にあるものは隠す。
	pub fn finish(self) -> Vec<Overlay> {
		let fixed = self.fixed;

		self.found
			.into_iter()
			.map(|(mut overlay, layer)| {
				// ガラスより手前の要素は、ガラスより上の面に描くので隠さなくてよい。
				let covered = !matches!(overlay.content, OverlayContent::Glass { .. })
					&& fixed
						.iter()
						.skip(layer)
						.any(|rect| overlaps(rect, &overlay.clip));

				overlay.visible &= !covered;
				overlay
			})
			.collect()
	}
}
