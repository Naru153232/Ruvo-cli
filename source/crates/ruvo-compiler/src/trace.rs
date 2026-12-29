//! 配布用 JS の位置から、アプリの元のファイルと行を引く対応表 (ソースマップ) を作る。
//!
//! 対応表は配布物に入れず、別の場所に保管する。元のソースの中身と絶対パスは含めない。
//! 配布用のコードは「元のソース、変換後のモジュール、一つにまとめたコード、圧縮後」の順に
//! 作られるので、圧縮の対応と各モジュールの対応を行番号でつなぐ。モジュールの中の行数は
//! どの段階でも変わらない。列は書き換えでずれることがあり、近い位置を指す。

use oxc_sourcemap::{SourceMap, SourceMapBuilder};
use ruvo_protocol::Module;

/// まとめたコードの中で、一つのモジュールが占める行。
pub(crate) struct Section<'a> {
	pub module: &'a Module,
	/// 本体の最初の行。0 から数える。
	pub start: u32,
	pub lines: u32,
}

/// 対応表のあるモジュールと、その内容。
struct Traced<'a> {
	section: &'a Section<'a>,
	map: SourceMap<'a>,
	source: u32,
}

/// `minified` は圧縮の対応。圧縮していなければ None。
pub(crate) fn compose(sections: &[Section], minified: Option<&SourceMap>) -> String {
	let mut builder = SourceMapBuilder::default();
	let mut traced = Vec::new();

	builder.set_file("application.js");

	for section in sections {
		let map = section.module.map.as_deref();

		// 対応表のない JSON などのモジュールは、位置を引けないだけで動作には関係しない。
		if let Some(map) = map.and_then(|text| SourceMap::from_json_string(text).ok()) {
			let source = builder.add_source_and_content(&section.module.id, "");

			traced.push(Traced {
				section,
				map,
				source,
			});
		}
	}

	match minified {
		Some(map) => through(&mut builder, &traced, map),
		None => direct(&mut builder, &traced),
	}

	let mut map = builder.into_sourcemap();

	// 元のソースは入れない。
	map.set_source_contents(Vec::new());
	map.to_json_string()
}

/// 圧縮していないコード。各モジュールの行を、まとめたコードでの位置だけずらす。
fn direct(builder: &mut SourceMapBuilder, traced: &[Traced]) {
	for item in traced {
		for token in item.map.get_tokens() {
			if token.get_dst_line() < item.section.lines {
				builder.add_token(
					token.get_dst_line() + item.section.start,
					token.get_dst_col(),
					token.get_src_line(),
					token.get_src_col(),
					Some(item.source),
					None,
				);
			}
		}
	}
}

/// 圧縮後の位置から、まとめたコードの行を経て、元のソースの位置を引く。
fn through(builder: &mut SourceMapBuilder, traced: &[Traced], minified: &SourceMap) {
	let tables: Vec<_> = (traced.iter())
		.map(|item| item.map.generate_lookup_table())
		.collect();
	let mut previous = None;

	for token in minified.get_tokens() {
		let line = token.get_src_line();
		// 開始行の順に並んでいるので、line を含みうるのは直前の一つだけ。
		let index = traced.partition_point(|item| item.section.start <= line);
		let found = index.checked_sub(1).and_then(|index| {
			let item = &traced[index];
			let inner = line - item.section.start;

			if inner >= item.section.lines {
				return None;
			}

			let origin =
				(item.map).lookup_token_approx(&tables[index], inner, token.get_src_col())?;

			Some((item.source, origin.get_src_line(), origin.get_src_col()))
		});

		// SDK の土台など、元のないコードの始まりも残し、手前のモジュールの続きに見せない。
		if found == previous {
			continue;
		}

		previous = found;
		let (source, line, column) = match found {
			Some((source, line, column)) => (Some(source), line, column),
			None => (None, 0, 0),
		};

		builder.add_token(
			token.get_dst_line(),
			token.get_dst_col(),
			line,
			column,
			source,
			None,
		);
	}
}
