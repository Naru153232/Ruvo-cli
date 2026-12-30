//! `text-transform` による表示用の文字と、元の文字との位置の対応。
//!
//! 要素の文字は変えず、並べるときにだけ使う。コピーと編集では、元の文字に戻す。

use std::ops::Range;

/// 大文字と小文字の変え方。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Case {
	#[default]
	Keep,
	Upper,
	Lower,
	/// 単語の最初の文字だけを大文字にする。
	Capitalize,
}

/// `text-transform` の値。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextTransform {
	pub case: Case,
	pub full_width: bool,
	pub full_size_kana: bool,
}

/// 変えて長さが変わった、1つの文字。
#[derive(Debug, Clone, PartialEq)]
struct Shift {
	source: Range<usize>,
	shown: Range<usize>,
}

/// 元の文字と表示する文字の、UTF-8での位置の対応。長さの変わった文字だけを覚える。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shifts(Vec<Shift>);

impl Shifts {
	/// 元の位置を、表示する文字の位置にする。
	pub fn to_shown(&self, source: usize) -> usize {
		self.convert(source, false, |shift| (&shift.source, &shift.shown))
	}

	/// 表示する文字の位置を、元の位置にする。1文字が増えた途中なら、その文字の前にする。
	pub fn to_source(&self, shown: usize) -> usize {
		self.convert(shown, false, |shift| (&shift.shown, &shift.source))
	}

	/// [`Self::to_source`] と同じだが、増えた途中なら、その文字の後にする。範囲の終わりに使う。
	pub fn to_source_end(&self, shown: usize) -> usize {
		self.convert(shown, true, |shift| (&shift.shown, &shift.source))
	}

	/// `sides` の1つ目の側の位置を、2つ目の側の位置にする。
	fn convert(
		&self,
		at: usize,
		after: bool,
		sides: fn(&Shift) -> (&Range<usize>, &Range<usize>),
	) -> usize {
		let index = self.0.partition_point(|shift| sides(shift).0.start < at);
		let Some(last) = index.checked_sub(1).map(|index| &self.0[index]) else {
			return at;
		};
		let (from, to) = sides(last);

		match (at < from.end, after) {
			(true, false) => to.start,
			(true, true) => to.end,
			(false, _) => to.end + (at - from.end),
		}
	}
}

impl TextTransform {
	/// 表示する文字を作る。元の文字と同じなら `None`。
	///
	/// `keeps_spaces` は空白をまとめないか、`in_word` は前の文字列から単語が続いているか。
	pub fn apply(
		self,
		source: &str,
		keeps_spaces: bool,
		mut in_word: bool,
	) -> Option<(String, Shifts)> {
		if self == Self::default() {
			return None;
		}

		let mut text = String::with_capacity(source.len());
		let mut shifts = Vec::new();
		let mut characters = source.char_indices().peekable();

		while let Some((at, character)) = characters.next() {
			let start = text.len();
			let mut push = |character: char| text.push(self.widen(character, keeps_spaces));

			match self.case {
				Case::Upper => character.to_uppercase().for_each(push),
				Case::Lower => {
					let ends_word = in_word
						&& !characters
							.peek()
							.is_some_and(|(_, next)| next.is_alphabetic());

					// ギリシャ語のシグマは、単語の終わりで形が変わる。
					match character == 'Σ' && ends_word {
						true => push('ς'),
						false => character.to_lowercase().for_each(push),
					}
				}
				Case::Capitalize if !in_word => {
					let mut upper = character.to_uppercase();

					upper.next().into_iter().for_each(&mut push);
					// 2文字以上になる文字は、最初だけを大文字にする。
					upper.flat_map(char::to_lowercase).for_each(push);
				}
				Case::Keep | Case::Capitalize => push(character),
			}

			if !is_joiner(character) {
				in_word = continues_word(character);
			}

			let end = at + character.len_utf8();

			if text.len() - start != end - at {
				shifts.push(Shift {
					source: at..end,
					shown: start..text.len(),
				});
			}
		}

		(text != source).then_some((text, Shifts(shifts)))
	}

	/// 幅とかなの大きさを変える。
	fn widen(self, character: char, keeps_spaces: bool) -> char {
		let character = match self.full_width {
			true => full_width(character, keeps_spaces),
			false => character,
		};

		match self.full_size_kana {
			true => full_size(character),
			false => character,
		}
	}
}

/// 後ろから順に渡した文字を見て、単語の途中で終わっているかを返す。
pub fn ends_in_word(characters: impl Iterator<Item = char>) -> bool {
	let mut characters = characters.skip_while(|character| is_joiner(*character));

	characters.next().is_some_and(continues_word)
}

/// 単語の途中にあれば、単語を区切らない文字かを返す。
fn is_joiner(character: char) -> bool {
	matches!(
		character,
		'\'' | '’' | '.' | '\u{ad}' | '\u{200c}' | '\u{200d}' | '\u{300}'..='\u{36f}'
	)
}

/// 次の文字と同じ単語になりうる文字かを返す。漢字とかなは、続く英字と別の単語になる。
fn continues_word(character: char) -> bool {
	let is_separate = matches!(
		character,
		'\u{3040}'..='\u{30ff}'
			| '\u{3400}'..='\u{9fff}'
			| '\u{f900}'..='\u{faff}'
			| '\u{20000}'..='\u{3ffff}'
	);

	character == '_' || character.is_alphanumeric() && !is_separate
}

/// 全角の文字にする。全角のない文字はそのまま返す。空白は、まとめないときだけ変える。
fn full_width(character: char, keeps_spaces: bool) -> char {
	/// U+FF61 から順に並ぶ、半角の記号とカタカナに対応する文字。
	const KANA: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテト\
		ナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン\u{3099}\u{309a}";
	let code = u32::from(character);
	let shifted = |from: u32, to: u32| char::from_u32(code - from + to).unwrap_or(character);

	match character {
		' ' if keeps_spaces => '\u{3000}',
		'!'..='~' => shifted(0x21, 0xff01),
		'¢' => '￠',
		'£' => '￡',
		'¬' => '￢',
		'¯' => '￣',
		'¦' => '￤',
		'¥' => '￥',
		'₩' => '￦',
		'\u{2985}' => '\u{ff5f}',
		'\u{2986}' => '\u{ff60}',
		'\u{ff61}'..='\u{ff9f}' => (KANA.chars())
			.nth((code - 0xff61) as usize)
			.unwrap_or(character),
		'\u{ffa0}' => '\u{3164}',
		'\u{ffa1}'..='\u{ffbe}' => shifted(0xffa1, 0x3131),
		'\u{ffc2}'..='\u{ffc7}' => shifted(0xffc2, 0x314f),
		'\u{ffca}'..='\u{ffcf}' => shifted(0xffca, 0x3155),
		'\u{ffd2}'..='\u{ffd7}' => shifted(0xffd2, 0x315b),
		'\u{ffda}'..='\u{ffdc}' => shifted(0xffda, 0x3161),
		'\u{ffe8}' => '\u{2502}',
		'\u{ffe9}'..='\u{ffec}' => shifted(0xffe9, 0x2190),
		'\u{ffed}' => '\u{25a0}',
		'\u{ffee}' => '\u{25cb}',
		_ => character,
	}
}

/// 小さいかなを、普通の大きさのかなにする。
fn full_size(character: char) -> char {
	const SMALL: &str = "ぁぃぅぇぉゕゖっゃゅょゎァィゥェォヵヶッャュョヮㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ\
		ｧｨｩｪｫｬｭｮｯ\u{1b132}\u{1b150}\u{1b151}\u{1b152}\u{1b155}\u{1b164}\u{1b165}\u{1b166}\u{1b167}";
	const LARGE: &str = "あいうえおかけつやゆよわアイウエオカケツヤユヨワクシストヌハヒフヘホムラリルレロ\
		ｱｲｳｴｵﾔﾕﾖﾂこゐゑをコヰヱヲン";

	// 小さいかなのない範囲の文字では、一覧を調べない。
	if character < '\u{3041}' {
		return character;
	}

	(SMALL.chars().zip(LARGE.chars()))
		.find(|(small, _)| *small == character)
		.map_or(character, |(_, large)| large)
}
