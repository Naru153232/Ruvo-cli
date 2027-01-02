//! 画像の画素を、画面に見せる大きさに合わせて持つ。
//!
//! 主な機能
//! - 見せる大きさより十分に大きい画像の縮小
//! - 大きく見せるときと、手放した画像をまた見せるときの、元のファイルからの展開
//! - 画素の合計が上限を超えたときの、画面外の画像の解放
//!
//! 画素の入れ替えは描く直前に、描画と同じスレッドで終える。描く画像の画素が足りないまま
//! 画面を作らないので、空白や粗い画像を一時的に見せることはない。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use ruvo_platform::{AssetBytes, Command, ImageId, Rect, Scene, Size};
use vello_cpu::Pixmap;
use vello_cpu::kurbo::Affine;

use crate::bounds::Area;
use crate::shapes::affine;
use crate::workspace::closing;
use crate::{CpuRenderer, DecodedImage, pixmap, project};

/// ファイルの中身を、長い辺が指定した画素数に収まる大きさへ展開する。
///
/// 描画の途中にメインスレッドで呼ぶ。Engine やホストを呼び返してはならない。
/// 指定を無視して大きく展開してもよい。描画器がさらに縮める。
pub type Decoder = Rc<dyn Fn(&[u8], u16) -> Option<DecodedImage>>;

/// 画素の合計の、初期状態の上限。
const DEFAULT_LIMIT: usize = 256 * 1024 * 1024;
/// 展開し直すときの、長い辺の上限。1枚で使うメモリを約64MBまでに抑える。
const MAX_SIDE: u16 = 4096;
/// これより長い辺を短くしない。小さな要素が広がる動きで、何度も展開し直さないようにする。
const MIN_SIDE: u32 = 256;
/// 続けて見えているとみなす描画の回数。1画面を、下の面と手前の面の2回に分けて描くことがある。
const RECENT: u64 = 2;

/// 展開し直せる画像のファイル。同じ中身なら、要素の数によらず1つだけ持つ。
struct Source {
	data: AssetBytes,
	/// 縮める前の、向きを補正した大きさ。
	natural: Size,
	/// ファイルから得られる、長い辺の画素数。展開し直しても足りなければ、見えている間は小さくする。
	reach: f32,
	users: BTreeSet<ImageId>,
	/// 続けて見えている間に必要になった、長い辺の画素数の最大。一度も描いていなければ0。
	need: f32,
	/// 最後に描いた回。
	drawn: u64,
}

impl Source {
	/// 展開し直すときに得られるはずの、長い辺の画素数を返す。
	fn full(natural: Size) -> f32 {
		natural.width.max(natural.height).min(MAX_SIDE.into())
	}

	/// 表示中か、直前まで表示していたかを返す。
	fn is_shown(&self, clock: u64) -> bool {
		self.need > 0.0 && clock - self.drawn < RECENT
	}

	/// 必要な大きさを満たすために頼む、長い辺の画素数を返す。
	///
	/// 元の大きさを半分ずつにした値を使う。2の累乗でしか縮められない OS でも足りる大きさになり、
	/// 指で広げている間に展開し直す回数も、倍率が2倍になるごとに1回で済む。
	fn side(&self) -> u16 {
		let mut side = self.natural.width.max(self.natural.height).ceil() as u32;

		while side.div_ceil(2) as f32 >= self.need && side > MIN_SIDE {
			side = side.div_ceil(2);
		}

		side.clamp(1, MAX_SIDE.into()) as u16
	}
}

/// 展開し直せる画像の一覧。画素は [`CpuRenderer`] が画像の番号ごとに持つ。
pub(crate) struct Pictures {
	decoder: Option<Decoder>,
	limit: usize,
	files: BTreeMap<AssetBytes, u64>,
	sources: HashMap<u64, Source>,
	owners: HashMap<ImageId, u64>,
	next: u64,
	/// 描いた回数。
	clock: u64,
	/// 最後に合計を調べてから画素が増えたか、上限を超えたままか。
	crowded: bool,
}

impl Default for Pictures {
	/// 画像がなく、展開し直せない状態で始める。
	fn default() -> Self {
		Self {
			decoder: None,
			limit: DEFAULT_LIMIT,
			files: BTreeMap::new(),
			sources: HashMap::new(),
			owners: HashMap::new(),
			next: 0,
			clock: 0,
			crowded: false,
		}
	}
}

impl Pictures {
	/// 画像とファイルの対応を外す。最後の画像なら、ファイルも手放す。
	pub fn forget(&mut self, id: ImageId) {
		let Some(key) = self.owners.remove(&id) else {
			return;
		};

		let Some(source) = self.sources.get_mut(&key) else {
			return;
		};

		source.users.remove(&id);

		if source.users.is_empty()
			&& let Some(source) = self.sources.remove(&key)
		{
			self.files.remove(&source.data);
		}
	}

	/// 画像をファイルの利用者に加え、ファイルの番号を返す。
	fn adopt(&mut self, id: ImageId, data: AssetBytes, natural: Size) -> u64 {
		self.forget(id);

		let key = match self.files.get(&data) {
			Some(key) => *key,
			None => {
				self.next += 1;
				self.files.insert(data.clone(), self.next);
				self.sources.insert(
					self.next,
					Source {
						data,
						natural,
						reach: Source::full(natural),
						users: BTreeSet::new(),
						need: 0.0,
						drawn: self.clock,
					},
				);
				self.next
			}
		};

		if let Some(source) = self.sources.get_mut(&key) {
			source.users.insert(id);
		}

		self.owners.insert(id, key);
		key
	}
}

impl CpuRenderer {
	/// 画像をファイルから展開し直す方法を決める。決めるまでは、渡された画素をそのまま持つ。
	pub fn set_decoder(&mut self, decoder: Decoder) {
		self.pictures.decoder = Some(decoder);
	}

	/// 画素の合計の上限をバイト数で決める。展開し直せない画像と表示中の画像は、超えても手放さない。
	pub fn set_image_limit(&mut self, bytes: usize) {
		self.pictures.limit = bytes;
		self.pictures.crowded = true;
	}

	/// 展開した画像を使えるようにする。`file` があれば、大きさを変えるときに読み直す。
	/// 画素が空の画像は、見えるときにファイルから展開する。
	pub(crate) fn install_image(
		&mut self,
		id: ImageId,
		image: DecodedImage,
		file: Option<AssetBytes>,
	) -> bool {
		let Some(file) = file.filter(|_| self.pictures.decoder.is_some()) else {
			return self.set_image(id, image.width, image.height, image.pixels);
		};
		let natural = Size {
			width: image.natural.width.max(image.width.into()),
			height: image.natural.height.max(image.height.into()),
		};
		let known = self.pictures.files.get(&file).copied();
		let pixels = known.and_then(|key| self.pixels_of(key));

		// 先に届いた画像を縮めて持っていれば、それを共有する。足りなければ描くときに展開し直す。
		if let Some(pixels) = pixels {
			self.images.insert(id, pixels);
			self.replaced.insert(id);
		} else if image.pixels.is_empty() {
			self.images.remove(&id);
			self.replaced.insert(id);
		} else if !self.set_image(id, image.width, image.height, image.pixels) {
			return false;
		}

		let key = self.pictures.adopt(id, file, natural);

		// ほかの要素の分を手放していたときは、いま届いた画素を配る。
		if let Some(pixels) = self.images.get(&id).cloned() {
			self.replace_pixels(key, &pixels);
		}

		true
	}

	/// `source` と同じ画像を、別の番号でも使えるようにする。
	pub(crate) fn share_image(&mut self, source: ImageId, id: ImageId) -> bool {
		let pixels = self.images.get(&source).cloned();
		let key = self.pictures.owners.get(&source).copied();

		self.pictures.forget(id);

		if let Some(key) = key
			&& let Some(entry) = self.pictures.sources.get_mut(&key)
		{
			entry.users.insert(id);
			self.pictures.owners.insert(id, key);
		}

		// 画素がなくても、ファイルがあれば見えるときに展開できる。
		let found = pixels.is_some() || key.is_some();

		match pixels {
			Some(pixels) => self.images.insert(id, pixels),
			None => self.images.remove(&id),
		};

		self.replaced.insert(id);
		found
	}

	/// ファイルから展開した画素のうち、いま持っているものを返す。
	fn pixels_of(&self, key: u64) -> Option<Arc<Pixmap>> {
		let users = &self.pictures.sources.get(&key)?.users;

		users.iter().find_map(|id| self.images.get(id)).cloned()
	}

	/// 同じファイルを使うすべての画像の画素を入れ替える。部分再描画では、その場所を描き直す。
	fn replace_pixels(&mut self, key: u64, pixels: &Arc<Pixmap>) {
		let Some(source) = self.pictures.sources.get(&key) else {
			return;
		};

		for id in &source.users {
			let old = self.images.insert(*id, pixels.clone());

			if old.is_none_or(|old| !Arc::ptr_eq(&old, pixels)) {
				self.replaced.insert(*id);
			}
		}

		self.pictures.crowded = true;
	}

	/// 描く前に、見える画像の画素を必要な大きさにそろえる。`areas` は命令ごとの見える範囲。
	pub(crate) fn fit_images(&mut self, scene: &Scene, areas: &[Area]) {
		if self.pictures.sources.is_empty() {
			return;
		}

		self.pictures.clock += 1;

		let mut needs = Needs {
			pictures: &self.pictures,
			scale: scene.scale.into(),
			sides: BTreeMap::new(),
		};

		needs.measure(
			&scene.commands,
			Some(areas),
			Area::whole(Self::dimensions(scene)),
			Affine::scale(scene.scale.into()),
		);

		let sides = needs.sides;

		for (key, side) in &sides {
			self.fit_source(*key, *side);
		}

		self.release_hidden();

		// 画面外を手放しても足りなければ、見えている画像も、いま必要な大きさまで縮める。
		if self.pictures.crowded {
			for (key, side) in sides {
				if let Some(source) = self.pictures.sources.get_mut(&key) {
					source.need = side;
				}

				self.shrink(key);
			}
		}
	}

	/// 1つのファイルの画素を、長い辺が `side` 画素で見える大きさにそろえる。
	fn fit_source(&mut self, key: u64, side: f32) {
		let clock = self.pictures.clock;
		let Some(source) = self.pictures.sources.get_mut(&key) else {
			return;
		};

		// 見えている間は一番大きかった値を保ち、伸び縮みする動きのたびに作り直さない。
		if source.drawn + RECENT >= clock {
			source.need = source.need.max(side);
		} else {
			source.need = side;
			// 前に足りなかったのが一時的な失敗なら、見え直したときに取り戻す。
			source.reach = Source::full(source.natural);
		}

		source.drawn = clock;

		let enough = source.need.min(source.reach);
		let held = self.pixels_of(key).map(|pixels| longest(&pixels));

		if held.is_none_or(|held| (held as f32) < enough.floor()) {
			self.expand(key, held);
		}

		self.shrink(key);
	}

	/// ファイルから展開し直す。`held` は、いま持っている画素の長い辺。
	fn expand(&mut self, key: u64, held: Option<u16>) {
		let Some(decoder) = self.pictures.decoder.clone() else {
			return;
		};
		let Some(source) = self.pictures.sources.get(&key) else {
			return;
		};
		let (data, side) = (source.data.clone(), source.side());
		// 画素が残っていないときは、領域が足りなくても小さく展開して、空白を避ける。
		let tries = if held.is_some() { 1 } else { 3 };
		let found = (0..tries).find_map(|step| {
			let image = decoder(&data, (side >> step).max(1))?;
			let pixels = pixmap(image.width, image.height, image.pixels)?;

			held.is_none_or(|held| longest(&pixels) > held)
				.then_some((step, pixels))
		});

		if let Some(source) = self.pictures.sources.get_mut(&key) {
			match (&found, held) {
				// これより大きくならないファイルを、描くたびに読み直さない。
				(Some((0, pixels)), _) if f32::from(longest(pixels)) < source.need.floor() => {
					source.reach = longest(pixels).into();
				}
				(None, Some(held)) => source.reach = held.into(),
				// 領域が足りずに小さく展開したときは、次の描画でもう一度試す。
				_ => {}
			}
		}

		if let Some((_, pixels)) = found {
			self.replace_pixels(key, &Arc::new(pixels));
		}
	}

	/// 必要な大きさの2倍以上あれば、足りなくならない範囲で縮める。
	fn shrink(&mut self, key: u64) {
		let Some(pixels) = self.pixels_of(key) else {
			return;
		};
		let Some(source) = self.pictures.sources.get(&key) else {
			return;
		};
		let need = source.need.max(MIN_SIDE as f32);
		let side = longest(&pixels);
		let mut times = 1;

		while f32::from(side / (times * 2)) >= need {
			times *= 2;
		}

		if times > 1
			&& let Some(smaller) = reduce(&pixels, times)
		{
			self.replace_pixels(key, &Arc::new(smaller));
		}
	}

	/// 画素の合計が上限を超えていれば、見えていない画像を、最後に見えた順に手放す。
	///
	/// 手放した画像は、次に見えるときに [`Self::fit_images`] が展開し直す。
	pub(crate) fn release_hidden(&mut self) {
		if !std::mem::take(&mut self.pictures.crowded) {
			return;
		}

		let mut total = self.image_bytes();

		if total <= self.pictures.limit {
			return;
		}

		let clock = self.pictures.clock;
		let mut hidden: Vec<(u64, u64)> = (self.pictures.sources.iter())
			.filter(|(_, source)| !source.is_shown(clock))
			.map(|(key, source)| (source.drawn, *key))
			.collect();

		hidden.sort_unstable();

		for (_, key) in hidden {
			if total <= self.pictures.limit {
				return;
			}

			total -= self.release_pixels(key);
		}

		self.pictures.crowded = total > self.pictures.limit;
	}

	/// 見えていない画像の画素をすべて手放し、見えている画像も次の描画で縮められるようにする。
	pub(crate) fn trim_images(&mut self) {
		let clock = self.pictures.clock;
		let mut hidden = Vec::new();

		for (key, source) in &mut self.pictures.sources {
			if source.is_shown(clock) {
				// 0 にすると隠れたものと区別できないので、正の最小の値にする。
				source.need = f32::MIN_POSITIVE;
			} else {
				hidden.push(*key);
			}
		}

		for key in hidden {
			self.release_pixels(key);
		}
	}

	/// 1つのファイルの画素を手放し、空いたバイト数を返す。
	fn release_pixels(&mut self, key: u64) -> usize {
		let Some(source) = self.pictures.sources.get(&key) else {
			return 0;
		};
		let mut last = None;

		for id in &source.users {
			last = self.images.remove(id).or(last);
			self.replaced.insert(*id);
		}

		// ほかのファイルの画像が同じ画素を使っていれば、まだ空いていない。
		last.filter(|pixels| Arc::strong_count(pixels) == 1)
			.map_or(0, |pixels| pixels.data_as_u8_slice().len())
	}

	/// 持っている画素の合計をバイト数で返す。共有している画素は1回だけ数える。
	fn image_bytes(&self) -> usize {
		let mut seen = HashSet::new();

		(self.images.values())
			.filter(|pixels| seen.insert(Arc::as_ptr(pixels)))
			.map(|pixels| pixels.data_as_u8_slice().len())
			.sum()
	}
}

/// 描画命令から、ファイルごとに必要な長い辺の画素数を調べる。
struct Needs<'a> {
	pictures: &'a Pictures,
	/// 論理ピクセル1つあたりの物理ピクセル数。
	scale: f64,
	sides: BTreeMap<u64, f32>,
}

impl Needs<'_> {
	/// 命令を順に調べる。`areas` がなければ、すべて見えるとみなす。`place` は描ける範囲。
	fn measure(
		&mut self,
		commands: &[Command],
		areas: Option<&[Area]>,
		place: Area,
		base: Affine,
	) {
		let mut transforms = vec![base];
		let mut index = 0;

		while index < commands.len() {
			let command = &commands[index];
			let area = areas.map_or(place, |areas| areas[index]);
			let transform = transforms.last().copied().unwrap_or_default();

			match command {
				Command::PushTransform(inner) => transforms.push(transform * affine(inner)),
				Command::PopTransform => {
					transforms.pop();
				}
				Command::PushFilter(_) | Command::PushProjection { .. } | Command::PushMask(_) => {
					let end = closing(commands, index);

					if !area.is_empty() {
						self.group(command, &commands[index + 1..end], area, transform);
					}

					index = end;
				}
				Command::Image { id, rect, .. } if !area.is_empty() => {
					self.image(*id, *rect, transform);
				}
				_ => {}
			}

			index += 1;
		}
	}

	/// 別の面に描くまとまりの中を、その面の倍率で調べる。
	fn group(&mut self, command: &Command, inner: &[Command], place: Area, transform: Affine) {
		let transform = match command {
			Command::PushProjection { area, matrix } => project::placed(transform, matrix)
				.sheet(*area, project::screen_of(place))
				.map_or(transform, |sheet| affine(&sheet.place)),
			_ => transform,
		};

		if let Command::PushMask(mask) = command {
			self.measure(mask, None, place, transform);
		}

		self.measure(inner, None, place, transform);
	}

	/// 画像1枚に必要な大きさを加える。
	fn image(&mut self, id: ImageId, rect: Rect, transform: Affine) {
		let Some(key) = self.pictures.owners.get(&id) else {
			return;
		};
		let Some(source) = self.pictures.sources.get(key) else {
			return;
		};
		let [a, b, c, d, ..] = transform.as_coeffs();
		// 縮む変形は数えない。小さく現れて広がる動きで、縮めた直後に展開し直すのを避ける。
		let across = a.hypot(b).max(self.scale);
		let down = c.hypot(d).max(self.scale);
		let natural = source.natural;
		// 縦と横の倍率が違うときは、大きいほうに合わせる。
		let ratio = (f64::from(rect.width) * across / f64::from(natural.width.max(1.0)))
			.max(f64::from(rect.height) * down / f64::from(natural.height.max(1.0)));
		let side = ratio * f64::from(natural.width.max(natural.height));
		// NaN も1とみなす。見える画像には、大きさが分からなくても画素を用意する。
		let side = if side >= 1.0 {
			side.min(MAX_SIDE.into()) as f32
		} else {
			1.0
		};
		let held = self.sides.entry(*key).or_insert(side);

		*held = held.max(side);
	}
}

/// 長い辺の画素数を返す。
fn longest(pixels: &Pixmap) -> u16 {
	pixels.width().max(pixels.height())
}

/// 縦横を `times` 分の1にする。1画素ごとに、元の範囲の平均を取る。
fn reduce(image: &Pixmap, times: u16) -> Option<Pixmap> {
	let (from_width, from_height) = (usize::from(image.width()), usize::from(image.height()));
	let (width, height) = (
		(image.width() / times).max(1),
		(image.height() / times).max(1),
	);
	let (to_width, to_height) = (usize::from(width), usize::from(height));
	// 割り切れない辺でも端の画素を捨てず、全体を同じ割合で縮める。
	let span = |at: usize, from: usize, to: usize| at * from / to..((at + 1) * from).div_ceil(to);
	let source = image.data_as_u8_slice().as_chunks::<4>().0;
	let mut pixels = Vec::with_capacity(to_width * to_height * 4);

	for y in 0..to_height {
		let rows = span(y, from_height, to_height);

		for x in 0..to_width {
			let columns = span(x, from_width, to_width);
			let count = (rows.len() * columns.len()) as u32;
			let mut sum = [0u32; 4];

			for row in rows.clone() {
				let start = row * from_width;

				for pixel in &source[start + columns.start..start + columns.end] {
					for (sum, value) in sum.iter_mut().zip(pixel) {
						*sum += u32::from(*value);
					}
				}
			}

			// 乗算済みの値を平均するので、透明な部分の色は混ざらない。
			pixels.extend(sum.map(|sum| ((sum + count / 2) / count) as u8));
		}
	}

	pixmap(width, height, pixels)
}

#[cfg(test)]
mod tests;
