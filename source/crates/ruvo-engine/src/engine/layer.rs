//! 主な画面をスクロールしている間、全体を描き直さずに、描いた中身をずらして見せる。
//!
//! 位置の計算と操作の受け付けは、今までどおり Engine が行う。変わったのがスクロール位置だけなら、
//! 命令を作り直さず、ホストの描画に [`ScrollLayer`] を渡す。

use std::rc::Rc;

use ruvo_platform::{JsEngine, NodeId, Platform, ScrollLayer, TextSystem};

use super::Engine;
use crate::restyle::Restyler;
use crate::scroll::{NativePage, persistent_bar};

/// 使い回しの状態。
#[derive(Default)]
pub(crate) struct Layers {
	/// ホストが [`ScrollLayer`] を描けるか。
	enabled: bool,
	/// 前の画面の後に、対象の要素がスクロールしたか。
	moved: bool,
	/// 直前の画面も、スクロールだけで描いたか。行が次々に変わる画面では、中身を先に描かない。
	warm: bool,
	/// 対象の要素。まだ調べていなければ `None`。
	page: Option<Option<NativePage>>,
	/// 今の画面に使う面。
	current: Option<Rc<ScrollLayer>>,
	/// 中身を描いたときのスクロール位置。
	built_top: f32,
	/// 面の番号を作る数。
	count: u64,
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// ホストが [`Self::scroll_layer`] を描くときに呼ぶ。
	pub fn enable_scroll_layer(&mut self) {
		self.layers.enabled = true;
	}

	/// 直前の画面で使う面。`None` なら、画面の命令をそのまま描く。
	pub fn scroll_layer(&self) -> Option<Rc<ScrollLayer>> {
		self.layers.current.clone()
	}

	/// 対象の要素のスクロールがまだ描かれていないかを返す。
	pub(super) fn has_layer_move(&self) -> bool {
		self.layers.moved
	}

	/// 要素のスクロールを、描いた中身をずらして見せられるかを返し、見せられるなら覚える。
	pub(crate) fn moves_layer(&mut self, id: NodeId) -> bool {
		if !self.layers.enabled {
			return false;
		}

		// 要素の一覧をたどる調べは、全体を描いた後の1回だけにする。
		if self.layers.page.is_none() {
			if self.dirty || self.tree.needs_layout {
				return false;
			}

			self.layers.page = Some(self.layer_page());
		}

		let found = (self.layers.page.flatten()).is_some_and(|page| page.id == id);

		self.layers.moved |= found;
		found
	}

	/// 使い回せる主なスクロールを返す。
	fn layer_page(&self) -> Option<NativePage> {
		let page = self.scroll_page()?;
		let usable = self.top.commands.is_empty()
			&& self.front.is_none()
			&& !persistent_bar(&self.tree, page.id)
			&& !self.holds_surface(page.id);

		usable.then_some(page)
	}

	/// スクロールと CSS の動き以外に、描き直すものがないかを返す。
	pub(super) fn no_other_updates(&self) -> bool {
		self.tree.restyle.is_empty() && self.only_styles()
	}

	/// スタイルを計算するほかに、アプリや入力に由来する変更がないかを返す。
	fn only_styles(&self) -> bool {
		!self.dirty
			&& !self.background
			&& !self.js_frame
			&& !self.tree.needs_layout
			&& self.commands.is_empty()
			&& !self.measures.is_pending()
			&& !self.tree.motion_events.is_pending()
			&& self.image_results.is_empty()
			&& self.focused_input().is_none()
	}

	/// スクロール位置のほかに、描き直すものがないかを返す。
	pub(crate) fn only_scrolled(&self) -> bool {
		self.tree.moving.is_empty() && self.no_other_updates()
	}

	/// 担当する面が変わらず、入力欄・選択・OSの部品を動かす必要もないか調べる。
	fn can_refresh(&self, page: NativePage) -> bool {
		self.native == Some(page.id)
			&& self.only_styles()
			&& self.tree.moving.is_empty()
			&& self.tree.surfaces.is_empty()
			&& self.tree.interaction.selection.is_none()
			&& self.input.typing_control.is_none()
			&& !self.input.reveal_focus
			&& self.input.auto_scroll.is_none()
			&& !self.input.scrolling.is_moving()
			&& !self.has_layer_move()
	}

	/// 直前にホストに任せた面を、全体を描き直さず今の位置で描き足せれば返す。
	/// スクロール通知や、マウスの下を通った行の通知で画面が変わったときは全体を更新する。
	pub fn native_refill(&mut self, page: NativePage) -> Option<NativePage> {
		if self.needs_frame() || !self.can_refresh(page) {
			return None;
		}

		self.after_layout();

		// 呼び出し元がこの場で全体を描く場合、次のフレームを重ねて予約しない。
		if !self.only_scrolled() || self.needs_frame() {
			return self.native_recolor(page);
		}

		self.settle();
		let top = self.tree.get(page.id)?.layout.scroll.y;

		Some(NativePage { top, ..page })
	}

	/// マウスの下の行の色だけが変わった場合、一覧の面だけで描画を終えられる。
	/// 位置や読み上げ内容も変わるときは、計算済みのスタイルで画面全体を描き直す。
	pub fn native_recolor(&mut self, page: NativePage) -> Option<NativePage> {
		if !self.scrolled
			|| self.tree.restyle.is_empty()
			|| !self.can_refresh(page)
			|| self.tree.simple_rows(page.id).is_none()
			|| self.tree.restyle.iter().any(|(id, _)| {
				!self
					.tree
					.path(*id)
					.skip(1)
					.any(|ancestor| ancestor == page.id)
			}) {
			return None;
		}

		self.tree.visual_only = true;
		Restyler {
			tree: &mut self.tree,
			styles: &self.styles,
			viewport: &self.viewport,
			now: self.platform.now(),
		}
		.run();
		if !std::mem::take(&mut self.tree.visual_only)
			|| self.needs_frame()
			|| self.tree.needs_overflow
			|| self.tree.stale_pictures
			|| self.tree.simple_rows(page.id).is_none()
		{
			self.invalidate();
			return None;
		}

		self.settle();
		let top = self.tree.nodes[&page.id].layout.scroll.y;

		Some(NativePage { top, ..page })
	}

	/// 全体を描き直さずに今の画面を作れたら、真を返す。偽なら、呼び出し元が全体を描く。
	pub(super) fn move_layer(&mut self) -> bool {
		let moved = std::mem::take(&mut self.layers.moved);
		let page = (self.layers.page.flatten())
			.filter(|page| moved && self.only_scrolled() && !self.has_other_bars(page.id));
		let Some(page) = page else {
			self.forget_layer();
			return false;
		};

		// 1回目は全体を描く。続けてスクロールだけが起きたら、使い回しを始める。
		if !std::mem::replace(&mut self.layers.warm, true) {
			self.layers.current = None;
			return false;
		}

		// 指やマウスの下の要素が変われば、全体を描き直す。
		self.after_layout();

		if !self.only_scrolled() || !self.build_layer(page) {
			self.forget_layer();
			return false;
		}

		true
	}

	/// 再利用をやめ、中身を描く命令を手放す。古い下地だけを再表示しないようにする。
	pub(super) fn release_layer(&mut self) {
		self.dirty |= self.layers.moved || self.layers.current.is_some();
		self.forget_layer();
	}

	/// 次の全体描画で使い回しをやめる。
	fn forget_layer(&mut self) {
		// 命令が前と同じでも、ずらして見せていた画素は使えない。
		self.repaint |= self.layers.current.is_some();
		self.layers.moved = false;
		self.layers.warm = false;
		self.layers.page = None;
		self.layers.current = None;
	}

	/// 今の位置の面を作る。余分の中を動く間は、中身を描き直さない。
	fn build_layer(&mut self, page: NativePage) -> bool {
		let Some(node) = self.tree.get(page.id) else {
			return false;
		};
		let top = node.layout.scroll.y;

		// 行ごとの丸め方が変わる位置では、整数行のコピーだけで同じ画素にできない。
		if (top * self.viewport.scale).fract() != 0.0 {
			return false;
		}

		let margin = page.margin;
		let kept = (self.layers.current.as_ref())
			.filter(|_| (top - self.layers.built_top).abs() <= margin)
			.map(|layer| (layer.key, layer.content.clone()));
		let base = match &self.layers.current {
			Some(layer) => layer.base,
			None => {
				self.layers.count += 1;
				self.layers.count
			}
		};
		let (key, content) = match kept {
			Some(kept) => kept,
			None => {
				// スクロールバーは中身と一緒に動かさないので、外して描く。
				let bars = std::mem::take(&mut self.input.scrolling.bars);
				let scene = self.native_scene(NativePage { top, ..page }, margin);

				self.input.scrolling.bars = bars;

				let Some(scene) = scene else {
					return false;
				};

				self.layers.built_top = top;
				self.layers.count += 1;
				(self.layers.count, Rc::new(scene))
			}
		};
		let bars = self.layer_bars(page.id, page.rect);

		self.layers.current = Some(Rc::new(ScrollLayer {
			base,
			key,
			rect: page.rect,
			shift: margin + top - self.layers.built_top,
			content,
			bars,
		}));
		true
	}
}
