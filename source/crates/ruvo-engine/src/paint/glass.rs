//! OS のガラスより下の面と、手前の面に、描画命令を分ける。
//!
//! ガラスの中身と、手前の面に描いたものに重なる命令は手前に、ほかは下に置く。重ならない命令は
//! 順番を入れ替えても見た目が変わらないので、後のガラスの背景は下の面に残り、ぼかして見える。

use ruvo_platform::{Command, Projection, Rect, Transform};

use super::extent::drawn;
use super::overlay::bounds;

/// 分けている途中の2つの面。
#[derive(Default)]
pub struct Layers {
	/// ここより前の命令は分け終えた。
	done: usize,
	main: Vec<Command>,
	top: Vec<Command>,
	/// 手前の面が使っている範囲。
	occupied: Vec<Rect>,
	transforms: Vec<Projection>,
	clips: Vec<Rect>,
}

impl Layers {
	/// 今の変形を返す。
	fn transform(&self) -> Projection {
		self.transforms
			.last()
			.copied()
			.unwrap_or_else(|| Transform::IDENTITY.into())
	}

	/// `rect` が手前の面の使っている範囲に重なるか。
	pub fn overlaps(&self, rect: &Rect) -> bool {
		self.occupied.iter().any(|used| {
			let both = used.intersect(rect);

			both.width > 0.0 && both.height > 0.0
		})
	}

	/// ガラスの範囲を、手前の面が使う範囲にする。
	pub fn claim(&mut self, rect: Rect) {
		self.occupied.push(rect);
	}

	/// まだ分けていない命令を分ける。`inside` はガラスの中身で、必ず手前に置く。
	pub fn route(&mut self, commands: &[Command], inside: bool) {
		for command in &commands[self.done..] {
			let Some(rect) = drawn(command) else {
				self.state(command);
				continue;
			};
			let transform = self.transform();
			let mut rect = bounds(&transform, rect);

			if let Some(clip) = self.clips.last() {
				rect = rect.intersect(clip);
			}

			if inside || self.overlaps(&rect) {
				self.occupied.push(rect);
				self.top.push(command.clone());
			} else {
				self.main.push(command.clone());
			}
		}

		self.done = commands.len();
	}

	/// 切り抜きや変形などは、両方の面に入れる。
	fn state(&mut self, command: &Command) {
		let transform = self.transform();

		match command {
			Command::PushClip(shape) => {
				let rect = bounds(&transform, shape.rect);
				let rect = self
					.clips
					.last()
					.map_or(rect, |outer| outer.intersect(&rect));

				self.clips.push(rect);
			}
			Command::PopClip => {
				self.clips.pop();
			}
			Command::PushTransform(inner) => {
				self.transforms.push(transform.then_inner(&(*inner).into()));
			}
			Command::PushProjection { matrix, .. } => {
				self.transforms.push(transform.then_inner(matrix));
			}
			Command::PopTransform | Command::PopProjection => {
				self.transforms.pop();
			}
			_ => {}
		}

		self.main.push(command.clone());
		self.top.push(command.clone());
	}

	/// 下の面と手前の面の命令を返す。
	pub fn finish(self) -> (Vec<Command>, Vec<Command>) {
		let is_empty = !self.top.iter().any(|command| drawn(command).is_some());

		(self.main, if is_empty { Vec::new() } else { self.top })
	}
}
