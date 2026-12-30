//! 段の間で共通する切り抜きとスクロールを保ち、異なる部分だけを開き直す。

use ruvo_platform::{Command, NodeId, Point, Rect};

use super::{Frame, Painter, Step, boxes, stretch};
use crate::scroll::Bar;

impl Painter<'_> {
	/// `chain` の最後の要素の、中身の座標と切り抜きに合わせる。続けて使う部分は、開いたままにする。
	pub(super) fn align(&mut self, frame: Frame, chain: &[(NodeId, bool)], steps: &mut Vec<Step>) {
		let kept = (steps.iter().zip(chain))
			.take_while(|(step, (id, holds))| (step.id, step.holds) == (*id, *holds))
			.count();

		self.leave(kept, steps);

		for (id, holds) in &chain[kept..] {
			let (at, rect) = match steps.last() {
				None => (frame.at, frame.rect),
				Some(Step { origin, .. }) => {
					let place = self.tree.nodes[id].layout.rect;
					// 間の要素は変形しないので、[`Self::node`] と同じ丸め方をする。
					let at = self.snap_point(Point {
						x: origin.x + place.x,
						y: origin.y + place.y,
					});

					(
						at,
						self.snap(Rect::new(at.x, at.y, place.width, place.height)),
					)
				}
			};
			let step = self.enter(*id, *holds, at, rect);

			steps.push(step);
		}
	}

	/// 要素の中身の切り抜きと、端より先へ引いた変形を始める。`holds` でなければ、位置だけを求める。
	fn enter(&mut self, id: NodeId, holds: bool, at: Point, rect: Rect) -> Step {
		let node = &self.tree.nodes[&id];
		let clip = match holds {
			true => boxes::clip_shape(&node.style, rect),
			false => None,
		};

		if let Some(clip) = clip {
			self.commands.push(Command::PushClip(clip));
			self.overlays.push_clip(clip.rect);
		}

		let stretch = clip.and_then(|_| stretch(node, rect));

		if let Some(stretch) = stretch {
			self.commands.push(Command::PushTransform(stretch));
			self.overlays.push_transform(&stretch.into());
			self.displaced += 1;
		}

		let offset = match holds {
			true => node.layout.offset(),
			false => Point::default(),
		};

		Step {
			id,
			holds,
			origin: Point {
				x: at.x - offset.x,
				y: at.y - offset.y,
			},
			clip: clip.map(|clip| clip.rect),
			stretched: stretch.is_some(),
		}
	}

	/// `kept` 個より内側の切り抜きと変形を終える。
	pub(super) fn leave(&mut self, kept: usize, steps: &mut Vec<Step>) {
		while steps.len() > kept
			&& let Some(mut step) = steps.pop()
		{
			self.relax(&mut step);

			if step.clip.is_some() {
				self.commands.push(Command::PopClip);
				self.overlays.pop_clip();
			}
		}
	}

	/// 端より先へ引いた変形だけを終える。
	fn relax(&mut self, step: &mut Step) {
		if std::mem::take(&mut step.stretched) {
			self.displaced -= 1;
			self.commands.push(Command::PopTransform);
			self.overlays.pop_transform();
		}
	}

	/// 範囲の中で動いている要素のスクロールバーを、中身の手前に描く。
	pub(super) fn bars_within(&mut self, id: NodeId, frame: Frame, steps: &mut Vec<Step>) {
		let (tree, bars) = (self.tree, self.bars);

		for target in bars.iter().map(Bar::target) {
			let context = tree.path(target).find(|id| self.stacking.is_context(*id));

			if context != Some(id) {
				continue;
			}

			let mut chain = self.stacking.chain(frame.root, target);

			chain.push((target, true));
			self.align(frame, &chain, steps);

			if let Some(mut step) = steps.pop() {
				self.relax(&mut step);

				if let Some(clip) = step.clip {
					self.scrollbars(target, &tree.nodes[&target], clip);
				}

				// 変形を終えたので、この後の段では開き直す。
				steps.push(step);
				self.leave(chain.len() - 1, steps);
			}
		}
	}
}
