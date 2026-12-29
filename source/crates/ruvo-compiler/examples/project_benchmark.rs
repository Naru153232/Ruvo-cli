//! 合成した多数のモジュールで、プロセス起動直後の全変換と 1 ファイルの変更を測る。
//! `cargo run --release -p ruvo-compiler --example project_benchmark -- 500 [cache]`
//! `cache` を付けると変換結果を一時ディレクトリに保存し、保存済みの状態からの起動も測る。

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::time::Instant;

use ruvo_compiler::Compiler;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const ENTRY: &str = "src/App.tsx";

/// 状態、JSX、型注釈を含む 1 画面分のモジュールを作る。
fn screen(index: usize) -> String {
	let mut source = format!(
		"import {{ state, View, Text, Button }} from \"ruvo\";\nimport \"./screen{index}.css\";\n\n"
	);

	for row in 0..12 {
		writeln!(
			source,
			"interface Row{row} {{ id: number; label: string; done: boolean }}\n\
			 function row{row}(item: Row{row}): string {{\n\
			 \treturn `${{item.id}}: ${{item.label}} ${{item.done ? \"済\" : \"未\"}} {index}`;\n}}\n"
		)
		.expect("write to string");
	}

	write!(
		source,
		"export function Screen{index}() {{\n\
		 \tconst count = state(0);\n\
		 \tconst label = row0({{ id: {index}, label: \"項目\", done: count.value > 3 }});\n\
		 \treturn (\n\t\t<View className=\"screen{index}\">\n\
		 \t\t\t<Text className=\"title\">{{label}}</Text>\n\
		 \t\t\t<Button onPress={{() => count.value++}}>増やす {{count.value}}</Button>\n\
		 \t\t</View>\n\t);\n}}\n"
	)
	.expect("write to string");
	source
}

/// 画面ごとのスタイルを作る。
fn sheet(index: usize) -> String {
	format!(
		".screen{index} {{ display: flex; flex-direction: column; gap: 8px; padding: 12px; }}\n\
		 .screen{index} .title {{ font-size: 18px; color: #2563eb; }}\n"
	)
}

/// すべての画面を並べるエントリを作る。
fn entry(count: usize) -> String {
	let mut source = String::from("import { View } from \"ruvo\";\n");

	for index in 0..count {
		writeln!(
			source,
			"import {{ Screen{index} }} from \"./screen{index}\";"
		)
		.expect("write to string");
	}

	source.push_str("export default function App() {\n\treturn (\n\t\t<View>\n");

	for index in 0..count {
		writeln!(source, "\t\t\t<Screen{index} />").expect("write to string");
	}

	source.push_str("\t\t</View>\n\t);\n}\n");
	source
}

/// 一時ディレクトリに合成プロジェクトを書き出す。
fn generate(root: &Path, count: usize) -> Result<()> {
	fs::create_dir_all(root.join("src"))?;
	fs::write(root.join(ENTRY), entry(count))?;

	for index in 0..count {
		fs::write(root.join(format!("src/screen{index}.tsx")), screen(index))?;
		fs::write(root.join(format!("src/screen{index}.css")), sheet(index))?;
	}

	Ok(())
}

/// 経過時間をミリ秒で返す。
fn elapsed(start: Instant) -> f64 {
	start.elapsed().as_secs_f64() * 1000.0
}

/// 保存先を使う指定なら、プロジェクトの外の一時ディレクトリを保存先にする。
fn compiler(root: &Path, cache: Option<&Path>) -> Compiler {
	let compiler = Compiler::new(root, ENTRY);

	match cache {
		Some(dir) => compiler.with_cache(dir),
		None => compiler,
	}
}

/// 起動直後の全変換、同じプロセスでの全変換、1 ファイル変更の中央値を出力する。
/// 2 回目の全変換は SDK が変換済みで、保存先を使う場合は保存済みの結果を読む。
fn main() -> Result<()> {
	let mut args = std::env::args().skip(1);
	let count: usize = args.next().map_or(Ok(200), |n| n.parse())?;
	let cached = args.next().is_some_and(|mode| mode == "cache");
	let project = tempfile::tempdir()?;
	let root = &project.path().join("app");
	let store = project.path().join("cache");
	let cache = cached.then_some(store.as_path());

	generate(root, count)?;

	let start = Instant::now();
	let update = compiler(root, cache).build_all()?;
	let first = elapsed(start);
	let modules = update.modules.len();

	let start = Instant::now();
	let mut compiler = compiler(root, cache);

	compiler.build_all()?;
	let second = elapsed(start);
	let stats = compiler.cache_stats();

	let file = format!("src/screen{}.tsx", count / 2);
	let original = screen(count / 2);
	let changed = original.replace("増やす", "足す");
	let mut times = Vec::new();

	for i in 0..55 {
		fs::write(
			root.join(&file),
			if i % 2 == 0 { &changed } else { &original },
		)?;
		let start = Instant::now();
		let update = compiler.apply_changes(&[file.clone().into()])?;

		assert_eq!(update.modules.len(), 1);

		if i >= 5 {
			times.push(elapsed(start));
		}
	}

	times.sort_by(f64::total_cmp);
	let size = |dir: &Path| -> u64 {
		fs::read_dir(dir).map_or(0, |entries| {
			(entries.flatten().filter_map(|e| e.metadata().ok()))
				.map(|meta| meta.len())
				.sum()
		})
	};

	println!(
		"{}",
		serde_json::json!({
			"screens": count,
			"modules": modules,
			"cache": cached,
			"cache_hits": stats.hits,
			"cache_bytes": size(&store),
			"first_full": first,
			"second_full": second,
			"one_file_median": (times[24] + times[25]) / 2.0,
			"one_file_p95": times[47],
		})
	);
	Ok(())
}
