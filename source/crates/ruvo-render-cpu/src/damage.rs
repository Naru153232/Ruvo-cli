//! 前の画面と今の画面の描画命令を比べて、描き直す範囲を決める。
//!
//! 順序を保って対応する命令の組を見つけ、どの組にも入らない命令の範囲だけを描き直す。
//! それ以外の画素では、同じ命令が同じ順で重なるので、結果も同じになる。

use std::collections::HashSet;
use std::sync::Arc;

use ruvo_platform::{Brush, Command, FillRule, ImageId, RoundedRect, Scene, VectorPath};
use vello_cpu::kurbo::Affine;

use crate::bounds::{Area, Fonts, cover};
use crate::project;
use crate::shapes::{affine, rect, vector_extent};
use crate::workspace::{Workspace, closing};

/// 命令の数が違うときに、対応する命令を探す距離。
const REACH: usize = 32;
/// 分けて描く範囲の数の上限。
const MAX_AREAS: usize = 4;
/// まとめると増えてもよい画素の数。範囲を分けるごとに、これに近い固定の手間がかかる。
const SLACK: usize = 1024;

/// 切り抜く形。
#[derive(Debug, PartialEq)]
enum ClipShape {
	Rounded(RoundedRect),
	Path(Arc<VectorPath>, FillRule),
}

/// 有効な切り抜きの重なり。
#[derive(Debug)]
struct Clip {
	shape: ClipShape,
	transform: Affine,
	/// 外側の切り抜きも含めて、描ける範囲。
	area: Area,
	outer: Option<Arc<Clip>>,
}

/// 画素に影響する命令と、その命令に効いている状態。
#[derive(Debug)]
pub struct Mark {
	/// 命令の番号。
	index: usize,
	transform: Affine,
	clip: Option<Arc<Clip>>,
	area: Area,
}

/// 1画面分の命令を調べた結果。
#[derive(Debug, Default)]
pub struct Survey {
	/// 命令ごとの範囲。`Push*` と `Pop*` では、中身全体の範囲。
	pub areas: Vec<Area>,
	pub marks: Vec<Mark>,
}

/// まだ閉じていない `Push*`。
struct Group {
	index: usize,
	/// 不透明度なら、[`Survey::marks`] の中の番号。
	mark: Option<usize>,
	area: Area,
}

/// 命令を順にたどる途中の状態。
struct Walk {
	survey: Survey,
	/// 全体を描くときは命令ごとの範囲だけを残す。
	compare: bool,
	transforms: Vec<Affine>,
	clips: Vec<Arc<Clip>>,
	groups: Vec<Group>,
}

impl Survey {
	/// 命令ごとの範囲と、効いている状態を調べる。
	pub fn new(scene: &Scene, size: (u16, u16), fonts: &mut Fonts, compare: bool) -> Self {
		let whole = Area::whole(size);
		let base = Affine::scale(scene.scale.into());
		let mut walk = Walk::new(scene.commands.len(), base, compare);

		walk.run(&scene.commands, whole, fonts);

		// 見えない命令は、画面のどの画素も変えない。
		walk.survey.marks.retain(|mark| !mark.area.is_empty());
		walk.survey
	}
}

/// 命令が触れる画素をすべて含む範囲を返す。`transform` は一番外側の変形。
pub fn extent(commands: &[Command], transform: Affine, whole: Area, fonts: &mut Fonts) -> Area {
	let mut walk = Walk::new(commands.len(), transform, true);

	walk.run(commands, whole, fonts);
	// 閉じていないまとまりも数える。
	(walk.survey.marks.iter()).fold(Area::default(), |all, mark| all.union(&mark.area))
}

impl Walk {
	/// 何も調べていない状態で始める。
	fn new(count: usize, transform: Affine, compare: bool) -> Self {
		Self {
			compare,
			survey: Survey {
				areas: vec![Area::default(); count],
				marks: Vec::new(),
			},
			transforms: vec![transform],
			clips: Vec::new(),
			groups: Vec::new(),
		}
	}

	/// 命令を順に調べる。
	fn run(&mut self, commands: &[Command], whole: Area, fonts: &mut Fonts) {
		let mut index = 0;

		while index < commands.len() {
			if matches!(
				commands[index],
				Command::PushFilter(_) | Command::PushProjection { .. } | Command::PushMask(_)
			) {
				index = self.group(commands, index, whole, fonts) + 1;
				continue;
			}

			self.command(index, &commands[index], whole, fonts);
			index += 1;
		}
	}

	/// 別の作業領域に描くまとまりを調べ、閉じる命令の番号を返す。
	///
	/// まとまりのある画面はいつも全体を描くので、比べる対象には、まとまりだけを加える。
	fn group(
		&mut self,
		commands: &[Command],
		start: usize,
		whole: Area,
		fonts: &mut Fonts,
	) -> usize {
		let end = closing(commands, start);
		let last = end.min(commands.len() - 1);
		let transform = self.transforms.last().copied().unwrap_or_default();
		let limit = self.clips.last().map_or(whole, |clip| clip.area);
		let inner = &commands[start + 1..end];
		let area = match &commands[start] {
			Command::PushFilter(filters) => Workspace::new(inner, filters, transform, limit, fonts)
				.map_or(Area::default(), |space| space.shown),
			Command::PushMask(_) => Workspace::new(inner, &[], transform, limit, fonts)
				.map_or(Area::default(), |space| space.shown),
			Command::PushProjection { area, matrix } => {
				project::touched(&project::placed(transform, matrix), *area, limit)
			}
			_ => Area::default(),
		};

		self.survey.areas[start..=last].fill(area);
		self.grow(area);
		self.mark(start, Affine::IDENTITY, None, area);
		self.mark(last, Affine::IDENTITY, None, area);
		last
	}

	/// 命令を1つ調べる。
	fn command(&mut self, index: usize, command: &Command, whole: Area, fonts: &mut Fonts) {
		let transform = self.transforms.last().copied().unwrap_or_default();

		match command {
			Command::PushTransform(inner) => {
				self.transforms.push(transform * affine(inner));
				self.open(index, None);
			}
			Command::PopTransform => {
				self.transforms.pop();
				self.close(index);
			}
			Command::PushClip(shape) => {
				self.push_clip(ClipShape::Rounded(*shape), transform, whole);
				self.open(index, None);
			}
			Command::PushClipPath { path, rule } => {
				self.push_clip(ClipShape::Path(path.clone(), *rule), transform, whole);
				self.open(index, None);
			}
			Command::PopClip => {
				self.clips.pop();
				self.close(index);
			}
			Command::PushOpacity(_) => {
				let mark = self.mark(index, Affine::IDENTITY, None, Area::default());

				self.open(index, mark);
			}
			Command::PopOpacity => {
				let area = self.close(index);

				self.mark(index, Affine::IDENTITY, None, area);
			}
			_ => {
				let limit = self.clips.last().map_or(whole, |clip| clip.area);
				let area = fonts.area(command, transform, limit);

				self.survey.areas[index] = area;
				self.grow(area);
				if self.compare {
					self.mark(index, transform, self.clips.last().cloned(), area);
				}
			}
		}
	}

	/// 切り抜きを重ねる。
	fn push_clip(&mut self, shape: ClipShape, transform: Affine, whole: Area) {
		let outer = self.clips.last().cloned();
		let limit = outer.as_ref().map_or(whole, |clip| clip.area);
		let bounds = match &shape {
			ClipShape::Rounded(shape) => Some(rect(shape.rect)),
			ClipShape::Path(path, _) => vector_extent(path),
		};

		self.clips.push(Arc::new(Clip {
			shape,
			transform,
			area: bounds.map_or(Area::default(), |bounds| {
				cover(bounds, transform, 1.0, limit)
			}),
			outer,
		}));
	}

	/// 比べる対象に加え、その番号を返す。
	fn mark(
		&mut self,
		index: usize,
		transform: Affine,
		clip: Option<Arc<Clip>>,
		area: Area,
	) -> Option<usize> {
		if !self.compare {
			return None;
		}

		self.survey.marks.push(Mark {
			index,
			transform,
			clip,
			area,
		});
		Some(self.survey.marks.len() - 1)
	}

	/// まとまりを始める。
	fn open(&mut self, index: usize, mark: Option<usize>) {
		self.groups.push(Group {
			index,
			mark,
			area: Area::default(),
		});
	}

	/// まとまりを終え、中身全体の範囲を返す。
	fn close(&mut self, index: usize) -> Area {
		let Some(group) = self.groups.pop() else {
			return Area::default();
		};

		self.survey.areas[group.index] = group.area;
		self.survey.areas[index] = group.area;

		if let Some(mark) = group.mark {
			self.survey.marks[mark].area = group.area;
		}

		self.grow(group.area);
		group.area
	}

	/// 今のまとまりを、中身に合わせて広げる。
	fn grow(&mut self, area: Area) {
		if let Some(group) = self.groups.last_mut() {
			group.area = group.area.union(&area);
		}
	}
}

/// 比べる画面の片方。
#[derive(Clone, Copy)]
pub struct Side<'a> {
	pub commands: &'a [Command],
	pub marks: &'a [Mark],
}

impl Side<'_> {
	/// 左端から順に色を計算する命令の範囲を返す。
	///
	/// vello_cpuは、グラデーション、影、画像の読み取り位置を、描き始めた画素から足し続ける。
	/// 途中から描くと丸めの誤差が変わり、色の値が1ずれることがある。
	/// 絵文字は画像やグラデーションとして描かれるので、文字も含める。
	fn sampled(&self) -> Vec<Area> {
		self.marks
			.iter()
			.filter(|mark| {
				matches!(
					self.commands[mark.index],
					Command::Shadow { .. }
						| Command::Image { .. }
						| Command::Glyphs(_)
						| Command::Fill {
							brush: Brush::Linear { .. }
								| Brush::Radial { .. }
								| Brush::Conic { .. },
							..
						}
						| Command::Path {
							brush: Brush::Linear { .. }
								| Brush::Radial { .. }
								| Brush::Conic { .. },
							..
						}
						| Command::Stroke {
							brush: Brush::Linear { .. }
								| Brush::Radial { .. }
								| Brush::Conic { .. },
							..
						}
				)
			})
			.map(|mark| mark.area)
			.collect()
	}
}

/// 同じ切り抜きが、同じ順に重なっているかを返す。
fn same_clip(mut left: Option<&Arc<Clip>>, mut right: Option<&Arc<Clip>>) -> bool {
	while let (Some(a), Some(b)) = (left, right) {
		if a.shape != b.shape || a.transform != b.transform {
			return false;
		}

		(left, right) = (a.outer.as_ref(), b.outer.as_ref());
	}

	left.is_none() && right.is_none()
}

/// 描いた結果が同じになる命令かを返す。`replaced` は中身が変わった画像。
fn same(old: (&Side, usize), new: (&Side, usize), replaced: &HashSet<ImageId>) -> bool {
	let (a, b) = (&old.0.marks[old.1], &new.0.marks[new.1]);
	let command = &new.0.commands[b.index];

	if let Command::Image { id, .. } = command
		&& replaced.contains(id)
	{
		return false;
	}

	a.transform == b.transform
		&& old.0.commands[a.index] == *command
		&& same_clip(a.clip.as_ref(), b.clip.as_ref())
}

/// 描き直す範囲を返す。変わっていなければ空になる。
pub fn compare(old: Side, new: Side, replaced: &HashSet<ImageId>, size: (u16, u16)) -> Vec<Area> {
	let same = |i: usize, j: usize| same((&old, i), (&new, j), replaced);
	let shorter = old.marks.len().min(new.marks.len());

	let head = (0..shorter).take_while(|i| same(*i, *i)).count();
	let tail = (1..=shorter - head)
		.take_while(|i| same(old.marks.len() - i, new.marks.len() - i))
		.count();

	let ends = (old.marks.len() - tail, new.marks.len() - tail);
	let mut changes = Changes::default();
	let (mut i, mut j) = (head, head);

	while i < ends.0 || j < ends.1 {
		// 数が同じなら、同じ順番の命令どうしを比べる。多くの変更は、色や位置だけを変える。
		let aligned = ends.0 - i == ends.1 - j;
		let skip = match (aligned, i < ends.0 && j < ends.1 && same(i, j)) {
			(_, true) => {
				(i, j) = (i + 1, j + 1);
				continue;
			}
			(true, false) => (1, 1),
			(false, false) => next_match((i, j), ends, same),
		};

		for mark in old.marks[i..i + skip.0]
			.iter()
			.chain(&new.marks[j..j + skip.1])
		{
			changes.add(mark.area);
		}

		(i, j) = (i + skip.0, j + skip.1);
	}

	changes.finish(&new.sampled(), size)
}

/// 次に対応する命令までに飛ばす数を、古い側と新しい側について返す。近くになければ残りをすべて飛ばす。
fn next_match(
	(i, j): (usize, usize),
	ends: (usize, usize),
	same: impl Fn(usize, usize) -> bool,
) -> (usize, usize) {
	let rest = (ends.0 - i, ends.1 - j);

	(1..=REACH)
		.flat_map(|total| (0..=total).map(move |old| (old, total - old)))
		.filter(|skip| skip.0 < rest.0 && skip.1 < rest.1)
		.find(|skip| same(i + skip.0, j + skip.1))
		.unwrap_or(rest)
}

/// 変わった範囲の集まり。近いものはまとめ、離れたものは分けておく。
#[derive(Default)]
struct Changes(Vec<Area>);

impl Changes {
	/// 範囲を加える。
	fn add(&mut self, mut area: Area) {
		if area.is_empty() {
			return;
		}

		while let Some(index) = self.0.iter().position(|other| is_close(&area, other)) {
			area = area.union(&self.0.swap_remove(index));
		}

		self.0.push(area);

		if self.0.len() > MAX_AREAS {
			self.join_cheapest();
		}
	}

	/// まとめても画素が一番増えない2つをまとめる。
	fn join_cheapest(&mut self) {
		let pairs = (1..self.0.len()).flat_map(|b| (0..b).map(move |a| (a, b)));
		let waste = |&(a, b): &(usize, usize)| {
			let (a, b) = (&self.0[a], &self.0[b]);

			a.union(b).pixels() - a.pixels().max(b.pixels())
		};
		let Some((a, b)) = pairs.min_by_key(waste) else {
			return;
		};

		// 後ろを先に取り出すので、前の番号は変わらない。
		let second = self.0.swap_remove(b);
		let first = self.0.swap_remove(a);

		self.add(first.union(&second));
	}

	/// 描きやすい形に整える。画面の大半が変わったら、全体を1回で描く。
	fn finish(mut self, sampled: &[Area], size: (u16, u16)) -> Vec<Area> {
		let whole = Area::whole(size);

		for area in &mut self.0 {
			include_sampled(area, sampled);
		}

		// 幅の広い範囲は、行全体にすると出力先へ直接描ける。
		for area in &mut self.0 {
			if usize::from(area.width()) * 2 > usize::from(whole.width()) {
				(area.left, area.right) = (whole.left, whole.right);
			}
		}

		let total: usize = self.0.iter().map(Area::pixels).sum();

		match total * 10 >= whole.pixels() * 7 {
			true => vec![whole],
			false => self.0,
		}
	}
}

/// 左端から色を計算する命令の一部だけを描かないように、範囲を左右へ広げる。
///
/// 不透明な図形に隠れた部分は描かれず、その右から計算し直される。
/// 図形が動くと右側の色も変わり得るので、右端まで含める。
fn include_sampled(area: &mut Area, sampled: &[Area]) {
	loop {
		let (left, right) = sampled
			.iter()
			.filter(|other| other.touches(area))
			.fold((area.left, area.right), |(left, right), other| {
				(left.min(other.left), right.max(other.right))
			});

		if (left, right) == (area.left, area.right) {
			return;
		}

		// 広げた部分で、別の命令に新しく触れることがある。
		(area.left, area.right) = (left, right);
	}
}

/// 別々に描くより、まとめて描くほうが安いかを返す。
fn is_close(a: &Area, b: &Area) -> bool {
	let apart = a.pixels() + b.pixels();

	a.touches(b) || a.union(b).pixels() <= apart + apart / 4 + SLACK
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_platform::{Color, Rect};

	/// 全体描画では範囲を保ち、入れ子の不透明度も比較用の領域を確保しない。
	#[test]
	fn full_draw_only_collects_bounds() {
		let shape = RoundedRect::even(Rect::new(2., 3., 8., 9.), 1.);
		let scene = Scene {
			scale: 1.,
			commands: vec![
				Command::PushClip(shape),
				Command::PushOpacity(0.5),
				Command::Fill {
					shape,
					brush: Brush::Solid(Color::default()),
				},
				Command::PopOpacity,
				Command::PopClip,
			],
			..Scene::default()
		};
		let mut fonts = Fonts::default();
		let full = Survey::new(&scene, (20, 20), &mut fonts, false);
		let partial = Survey::new(&scene, (20, 20), &mut fonts, true);

		assert_eq!(full.marks.capacity(), 0);
		assert_eq!(partial.marks.len(), 3);
		assert_eq!(partial.areas, full.areas);
		assert!(full.areas.iter().all(|area| !area.is_empty()));
	}
}
