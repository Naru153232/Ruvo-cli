//! `transition` と `animation` のプロパティ。

use std::rc::Rc;

use super::apply::{Applied, keyword, single};
use super::motion_lists::{AnimationLists, EASE, TimingLists, TransitionLists};
use super::style::{AnimationSpec, Easing, Jump, Style, Timing, Transition};
use super::token::Tok;
use super::value::time;

/// 向きの名前と、逆向きに始めるか、交互に変えるか。
const DIRECTION: &[(&str, (bool, bool))] = &[
	("normal", (false, false)),
	("reverse", (true, false)),
	("alternate", (false, true)),
	("alternate-reverse", (true, true)),
];
/// 前後の状態の名前と、始まる前、終わった後に保つか。
const FILL: &[(&str, (bool, bool))] = &[
	("none", (false, false)),
	("backwards", (true, false)),
	("forwards", (false, true)),
	("both", (true, true)),
];
const JUMP: &[(&str, Jump)] = &[
	("start", Jump::Start),
	("jump-start", Jump::Start),
	("end", Jump::End),
	("jump-end", Jump::End),
	("jump-none", Jump::None),
	("jump-both", Jump::Both),
];
const PLAY_STATE: &[(&str, bool)] = &[("running", false), ("paused", true)];

/// このファイルが扱うプロパティなら反映する。
pub fn apply(style: &mut Style, name: &str, value: &[Tok]) -> Option<Applied> {
	let done = match name {
		"transition" => list(value, transition).map(|value| {
			style.motion.lists_mut().transition = TransitionLists::split(&value);
		}),
		"animation" => list(value, animation).map(|value| {
			style.motion.lists_mut().animation = AnimationLists::split(&value);
		}),
		_ => match name.split_once('-')? {
			("transition", part) => transition_part(style, part, value)?,
			("animation", part) => animation_part(style, part, value)?,
			_ => return None,
		},
	};

	Some(done.into())
}

/// `transition-*` の1つの一覧を入れ替える。外側の `None` は、知らないプロパティ。
fn transition_part(style: &mut Style, part: &str, value: &[Tok]) -> Option<Option<()>> {
	let lists = &mut style.motion.lists_mut().transition;

	Some(match part {
		"property" => {
			list(value, |token| Some(single(token)?.ident()?.into())).map(|v| lists.property = v)
		}
		_ => return timing_part(&mut lists.timing, part, value),
	})
}

/// `animation-*` の1つの一覧を入れ替える。外側の `None` は、知らないプロパティ。
fn animation_part(style: &mut Style, part: &str, value: &[Tok]) -> Option<Option<()>> {
	let lists = &mut style.motion.lists_mut().animation;

	Some(match part {
		"name" => each(value, name).map(|value| lists.name = value),
		"iteration-count" => each(value, iterations).map(|value| lists.iterations = value),
		"direction" => each(value, |v| keyword(v, DIRECTION)).map(|v| lists.direction = v),
		"fill-mode" => each(value, |v| keyword(v, FILL)).map(|v| lists.fill = v),
		"play-state" => each(value, |v| keyword(v, PLAY_STATE)).map(|v| lists.paused = v),
		_ => return timing_part(&mut lists.timing, part, value),
	})
}

/// 時間と進み方の一覧を入れ替える。外側の `None` は、知らないプロパティ。
fn timing_part(lists: &mut TimingLists, part: &str, value: &[Tok]) -> Option<Option<()>> {
	let one = |token: &[Tok]| time(single(token)?);

	Some(match part {
		"duration" => each(value, |token| one(token).filter(|time| *time >= 0.0))
			.map(|value| lists.duration = value),
		"delay" => each(value, one).map(|value| lists.delay = value),
		"timing-function" => {
			each(value, |token| easing(single(token)?)).map(|value| lists.easing = value)
		}
		_ => return None,
	})
}

/// 動きの名前を読む。`none` は内側の `None` になる。
fn name(value: &[Tok]) -> Option<Option<Rc<str>>> {
	match single(value)? {
		token if token.is("none") => Some(None),
		Tok::Ident(name) | Tok::Str(name) => Some(Some(name.clone())),
		_ => None,
	}
}

/// 繰り返す回数を読む。
fn iterations(value: &[Tok]) -> Option<f32> {
	match single(value)? {
		token if token.is("infinite") => Some(f32::INFINITY),
		Tok::Number(count) => Some(*count).filter(|count| *count >= 0.0),
		_ => None,
	}
}

/// コンマ区切りの、1つ以上の値を読む。
fn each<T>(value: &[Tok], read: impl Fn(&[Tok]) -> Option<T>) -> Option<Vec<T>> {
	value
		.split(|token| *token == Tok::Comma)
		.map(read)
		.collect()
}

/// コンマ区切りの一覧を読む。`none` は空になる。
fn list<T>(value: &[Tok], read: fn(&[Tok]) -> Option<T>) -> Option<Vec<T>> {
	if matches!(value, [token] if token.is("none")) {
		return Some(Vec::new());
	}

	value
		.split(|token| *token == Tok::Comma)
		.map(read)
		.collect()
}

/// 時間と進み方を集める。1つ目の時間が長さ、2つ目が遅れになる。
#[derive(Default)]
struct TimingParts {
	duration: Option<f32>,
	delay: Option<f32>,
	easing: Option<Easing>,
}

impl TimingParts {
	/// 時間か進み方なら取り込んで `true` を返す。
	fn take(&mut self, token: &Tok) -> bool {
		if let Some(value) = time(token) {
			let slot = match self.duration {
				None => &mut self.duration,
				Some(_) => &mut self.delay,
			};

			*slot = Some(value);
			return true;
		}

		let Some(easing) = easing(token) else {
			return false;
		};

		self.easing = Some(easing);
		true
	}

	/// 省略された値を補う。
	fn finish(self) -> Timing {
		Timing {
			duration: self.duration.unwrap_or(0.0).max(0.0),
			delay: self.delay.unwrap_or(0.0),
			easing: self.easing.unwrap_or(EASE),
		}
	}
}

/// 進み方を読む。
fn easing(token: &Tok) -> Option<Easing> {
	match token {
		Tok::Ident(name) => Some(match &**name {
			"linear" => Easing::Linear,
			"ease" => EASE,
			"ease-in" => Easing::Bezier(0.42, 0.0, 1.0, 1.0),
			"ease-out" => Easing::Bezier(0.0, 0.0, 0.58, 1.0),
			"ease-in-out" => Easing::Bezier(0.42, 0.0, 0.58, 1.0),
			"step-start" => Easing::Steps(1, Jump::Start),
			"step-end" => Easing::Steps(1, Jump::End),
			_ => return None,
		}),
		Tok::Func(name, args) if &**name == "cubic-bezier" => match args[..] {
			[
				Tok::Number(a),
				Tok::Comma,
				Tok::Number(b),
				Tok::Comma,
				Tok::Number(c),
				Tok::Comma,
				Tok::Number(d),
			] if (0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&c) => Some(Easing::Bezier(a, b, c, d)),
			_ => None,
		},
		Tok::Func(name, args) if &**name == "linear" => linear_points(args),
		Tok::Func(name, args) if &**name == "steps" => {
			let (count, jump) = match &args[..] {
				[Tok::Number(count)] => (*count, Jump::End),
				[Tok::Number(count), Tok::Comma, jump] => {
					(*count, keyword(std::slice::from_ref(jump), JUMP)?)
				}
				_ => return None,
			};
			// `jump-none` は、始まりと終わりの2段がないと進めない。
			let least = if jump == Jump::None { 2.0 } else { 1.0 };

			(count >= least && count.fract() == 0.0).then_some(Easing::Steps(count as u32, jump))
		}
		_ => None,
	}
}

/// `linear(0, 0.5 25% 75%, 1)` を読み、省いた入力の割合を補う。
fn linear_points(args: &[Tok]) -> Option<Easing> {
	let mut points: Vec<(Option<f32>, f32)> = Vec::new();

	for stop in args.split(|token| *token == Tok::Comma) {
		let mut output = None;
		let mut inputs = Vec::new();

		for token in stop {
			match token {
				Tok::Number(value) if output.is_none() => output = Some(*value),
				Tok::Percent(value) => inputs.push(*value),
				_ => return None,
			}
		}

		let output = output?;

		match inputs[..] {
			[] => points.push((None, output)),
			[at] => points.push((Some(at), output)),
			[from, to] => points.extend([(Some(from), output), (Some(to), output)]),
			_ => return None,
		}
	}

	if points.len() < 2 {
		return None;
	}

	let last = points.len() - 1;

	points[0].0.get_or_insert(0.0);
	points[last].0.get_or_insert(1.0);

	let mut out: Vec<(f32, f32)> = Vec::with_capacity(points.len());
	let mut largest = f32::NEG_INFINITY;

	for (index, (input, output)) in points.iter().enumerate() {
		if let Some(input) = input {
			largest = largest.max(*input);
			out.push((largest, *output));
			continue;
		}

		// 続けて省いた点は、前後の指定の間に等しく並べる。
		let previous = out[index - 1].0;
		let ahead = points[index..].iter().position(|point| point.0.is_some())?;
		let next = points[index + ahead].0?.max(largest);

		out.push((previous + (next - previous) / (ahead + 1) as f32, *output));
	}

	Some(Easing::Points(out.into()))
}

/// `transform 150ms ease` を読む。
fn transition(value: &[Tok]) -> Option<Transition> {
	let mut parts = TimingParts::default();
	let mut property = None;

	for token in value {
		if !parts.take(token) {
			property = Some(token.ident()?.into());
		}
	}

	(!value.is_empty()).then(|| Transition {
		property: property.unwrap_or_else(|| "all".into()),
		timing: parts.finish(),
	})
}

/// `spin 1s linear infinite` を読む。
fn animation(value: &[Tok]) -> Option<AnimationSpec> {
	let mut parts = TimingParts::default();
	let mut name = None;
	let mut spec = AnimationSpec {
		name: "".into(),
		timing: TimingParts::default().finish(),
		iterations: 1.0,
		reverse: false,
		alternate: false,
		fill_backwards: false,
		fill_forwards: false,
		paused: false,
	};

	for token in value {
		if parts.take(token) {
			continue;
		}

		match token {
			Tok::Number(count) => spec.iterations = count.max(0.0),
			Tok::Ident(word) => match &**word {
				"infinite" => spec.iterations = f32::INFINITY,
				"normal" | "running" | "none" => {}
				"reverse" => spec.reverse = true,
				"alternate" => spec.alternate = true,
				"alternate-reverse" => (spec.alternate, spec.reverse) = (true, true),
				"forwards" => spec.fill_forwards = true,
				"backwards" => spec.fill_backwards = true,
				"both" => (spec.fill_forwards, spec.fill_backwards) = (true, true),
				"paused" => spec.paused = true,
				_ => name = Some(word.clone()),
			},
			_ => return None,
		}
	}

	spec.name = name?;
	spec.timing = parts.finish();
	Some(spec)
}
