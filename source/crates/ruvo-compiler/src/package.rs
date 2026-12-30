//! 自己完結した関数にまとめ、配布用 JS から開発サーバーと動的評価を除く。

use std::collections::{HashMap, HashSet};

use oxc::allocator::Allocator;
use oxc::ast::ast::{CallExpression, Expression};
use oxc::ast_visit::{Visit, walk};
use oxc::codegen::{Codegen, CodegenOptions, CommentOptions, LegalComment};
use oxc::parser::Parser;
use oxc::span::SourceType;

use crate::trace::{self, Section};
use crate::{AppBundle, Diagnostics, NativeFeatures, UpdateSet, diagnostics};

const RUNTIME: &str = include_str!("../../ruvo-engine/src/bootstrap.js");
const LOADER: &str = include_str!("../../ruvo-engine/src/package.js");

impl UpdateSet {
	/// 通常の配布用設定でコードを生成する。
	pub fn bundle(&self) -> Result<String, Diagnostics> {
		self.bundle_with_options(true, true)
	}

	/// 到達しないモジュールの除去と JS の圧縮を独立に指定する。ソースマップは出力しない。
	pub fn bundle_with_options(
		&self,
		tree_shaking: bool,
		minify: bool,
	) -> Result<String, Diagnostics> {
		Ok(self.package(tree_shaking, minify)?.code)
	}

	/// 出力する SDK モジュールと同じ走査で配布用ホストの機能を決める。
	pub fn package(&self, tree_shaking: bool, minify: bool) -> Result<AppBundle, Diagnostics> {
		self.package_configured(tree_shaking, minify, false, None)
	}

	/// [`Self::package`] と同じコードに、エラーの位置を調べるための対応表を添える。
	pub fn package_with_map(
		&self,
		tree_shaking: bool,
		minify: bool,
	) -> Result<AppBundle, Diagnostics> {
		self.package_configured(tree_shaking, minify, true, None)
	}

	/// 対応表の出力と外部画像の扱いを指定する。省略時は画像の参照から自動で判断する。
	pub fn package_configured(
		&self,
		tree_shaking: bool,
		minify: bool,
		trace: bool,
		remote_images: Option<bool>,
	) -> Result<AppBundle, Diagnostics> {
		let mut sections = Vec::new();
		let mut features = NativeFeatures::default();
		let mut remote = remote_images.unwrap_or(false);
		let mut output = String::from("(() => {\n\"use strict\";\n");

		output.push_str(RUNTIME);
		output.push_str(LOADER);
		output.push_str("installPackage(");
		output.push_str(&crate::module::quote(&self.entry));
		output.push_str(", [\n");
		let reachable = self.reachable();

		for module in &self.modules {
			if tree_shaking
				&& reachable
					.as_ref()
					.is_some_and(|ids| !ids.all.contains(&module.id))
			{
				continue;
			}

			features.storage |= module.id == "ruvo/storage";
			features.files |= module.id == "ruvo/files";
			features.haptics |= module.id == "ruvo/haptics";
			features.notifications |= module.id == "ruvo/notifications";
			features.camera |= module.id == "ruvo/camera";
			features.location |= module.id == "ruvo/location";
			features.network |= matches!(module.id.as_str(), "ruvo/network" | "ruvo-web:fetch");
			features.websocket |= module.id == "ruvo/websocket";
			features.secrets |= module.id == "ruvo/secrets";
			features.biometrics |= module.id == "ruvo/biometrics";
			features.share |= module.id == "ruvo/share";
			features.picker |= module.id == "ruvo/file-picker";
			features.clipboard |= module.id == "ruvo/clipboard";
			features.audio |= module.id == "ruvo/audio";
			features.video |= module.id == "ruvo/video";
			features.widgets |= module.id == "ruvo/widgets";
			features.native.mark(&module.id);
			features.mark_code(&module.code);
			// SDK の中は下の画像の検査から除くので、地図のタイル画像はここで数える。
			remote |= module.id == "ruvo/map-tiles";

			features.native.app |= crate::native_code::is_native(&module.id);
			output.push('[');
			output.push_str(&crate::module::quote(&module.id));
			output.push_str(", function(__import, __export, __exportStar, __importAsync) {\n");
			// 再読み込み用のキーと識別子は、配布するコードに残さない。
			let code = crate::release::strip(&module.code, |program| {
				if remote_images.is_none()
					&& !remote
					&& !crate::resolve::is_sdk(&module.id)
					&& (module.code.contains("Image") || module.code.contains("image"))
				{
					remote = crate::images::remote(program, self.allow_http);
				}
			});

			if trace {
				sections.push(Section {
					module,
					start: count_lines(&output),
					lines: count_lines(&code) + 1,
				});
			}

			output.push_str(&code);
			output.push_str("\n}],\n");
		}

		// 外部の画像は実行時まで形式が分からない。同梱素材や通信 API の指定は常に残す。
		if remote {
			features.network = true;
			features.png = true;
			features.jpeg = true;
			features.gif = true;
			features.webp = true;
		}

		for asset in &self.assets {
			features.mark_asset(asset);
		}

		output.push_str("]);\n})();\n");
		let allocator = Allocator::default();
		let parsed = Parser::new(&allocator, &output, SourceType::mjs()).parse();

		if let Some(error) = parsed.diagnostics.first() {
			let offset = error.labels.iter().next().map_or(0, |l| l.offset()) as usize;

			return Err(Diagnostics(vec![diagnostics::at(
				"application.js",
				&output,
				offset,
				error.message.to_string(),
			)]));
		}

		// 公開 API から組み立てた UpdateSet でも外部に解決を委ねる import() を残さない。
		if let Some(import) = parsed.module_record.dynamic_imports.first() {
			return Err(Diagnostics(vec![diagnostics::at(
				"application.js",
				&output,
				import.span.start as usize,
				"unresolved dynamic import() in application bundle",
			)]));
		}

		let (code, map) = if minify {
			let generated = Codegen::new()
				.with_options(CodegenOptions {
					source_map_path: trace.then(|| "application.js".into()),
					..compressed()
				})
				.build(&parsed.program);
			let map = (generated.map.as_ref()).map(|map| trace::compose(&sections, Some(map)));

			(generated.code, map)
		} else {
			let map = trace.then(|| trace::compose(&sections, None));

			(output, map)
		};

		Ok(AppBundle {
			code,
			features,
			lazy_modules: reachable.map(|ids| ids.lazy),
			map,
		})
	}

	/// エントリから静的・動的 import をたどる。解析できない場合は安全側に倒して全件残す。
	fn reachable(&self) -> Option<Reachable> {
		let by_id: HashMap<_, _> = self.modules.iter().map(|m| (&m.id, &m.code)).collect();
		let mut reached = Reachable::default();
		let mut delayed = false;
		let mut imports = Imports {
			pending: vec![self.entry.clone()],
			later: Vec::new(),
			unknown: false,
		};

		// 静的な経路を先にすべてたどる。両方の経路から届く共有モジュールは初期評価に数える。
		while let Some(id) = imports.pending.pop().or_else(|| {
			delayed = true;
			imports.later.pop()
		}) {
			if reached.all.contains(&id) {
				continue;
			}

			let code = by_id.get(&id)?;

			if delayed {
				reached.lazy.push(id.clone());
			}

			reached.all.insert(id);
			let allocator = Allocator::default();
			let parsed = Parser::new(&allocator, code, SourceType::mjs()).parse();

			if !parsed.diagnostics.is_empty() {
				return None;
			}

			imports.visit_program(&parsed.program);

			if imports.unknown {
				return None;
			}
		}

		reached.lazy.sort_unstable();
		Some(reached)
	}
}

/// 空白とコメントを除く指定。`/*! */` と `@license` は、再配布の条件なので残す。
fn compressed() -> CodegenOptions {
	CodegenOptions {
		comments: CommentOptions {
			legal: LegalComment::Inline,
			..CommentOptions::disabled()
		},
		..CodegenOptions::minify()
	}
}

/// Web のホストのように、変換の要らない ES モジュールを圧縮する。
pub fn compact(name: &str, source: &str) -> Result<String, Diagnostics> {
	let allocator = Allocator::default();
	let parsed = Parser::new(&allocator, source, SourceType::mjs()).parse();

	if let Some(error) = parsed.diagnostics.first() {
		let offset = error.labels.iter().next().map_or(0, |l| l.offset()) as usize;

		return Err(Diagnostics(vec![diagnostics::at(
			name,
			source,
			offset,
			error.message.to_string(),
		)]));
	}

	Ok(Codegen::new()
		.with_options(compressed())
		.build(&parsed.program)
		.code)
}

/// 改行の数。最後の行の番号 (0 から) と同じになる。
fn count_lines(text: &str) -> u32 {
	text.bytes().filter(|byte| *byte == b'\n').count() as u32
}

#[derive(Default)]
struct Reachable {
	all: HashSet<String>,
	lazy: Vec<String>,
}

struct Imports {
	pending: Vec<String>,
	later: Vec<String>,
	unknown: bool,
}

impl<'a> Visit<'a> for Imports {
	/// 変換済みの import は必ずモジュール ID を直接渡す。副作用だけの依存も含める。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if let Expression::Identifier(name) = &call.callee
			&& matches!(name.name.as_str(), "__import" | "__importAsync")
		{
			if let Some(Expression::StringLiteral(value)) =
				call.arguments.first().and_then(|arg| arg.as_expression())
				&& let Some(id) = value.value.as_str()
			{
				if name.name == "__importAsync" {
					self.later.push(id.to_string());
				} else {
					self.pending.push(id.to_string());
				}
			} else {
				self.unknown = true;
			}
		}

		walk::walk_call_expression(self, call);
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::Module;

	/// 循環、遅延 import と副作用だけの依存を残し、到達不能なモジュールだけ除く。
	#[test]
	fn prune_and_compress_independently() {
		let mut files = UpdateSet {
			entry: "main".into(),
			..UpdateSet::default()
		};

		for (id, code) in [
			(
				"main",
				"__import('a'); const later = () => __importAsync('b');",
			),
			("a", "__import('main');"),
			("b", "globalThis.ran = true;"),
			("unused", "globalThis.unused = true;"),
		] {
			files.modules.push(Module {
				id: id.into(),
				code: code.into(),
				map: None,
			});
		}

		let readable = files.bundle_with_options(true, false).unwrap();

		assert!(!readable.contains("unused"));
		assert!(readable.contains("globalThis.ran"));
		assert!(
			files
				.bundle_with_options(false, true)
				.unwrap()
				.contains("unused")
		);
		assert!(files.bundle().unwrap().len() < readable.len());
		files.modules[0].code = "__import(getName())".into();
		assert!(files.bundle().unwrap().contains("unused"));
	}
}
