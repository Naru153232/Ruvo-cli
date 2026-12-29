//! カウンターの全変換と保存後の差分変換を、ファイル監視・通信・描画と分けて測る。

use std::error::Error;
use std::fs;
use std::time::Instant;

use ruvo_compiler::Compiler;

const APP: &str = include_str!("../../../examples/counter/src/App.tsx");
const CSS: &str = include_str!("../../../examples/counter/src/App.css");
const ENTRY: &str = "src/App.tsx";
const STYLE: &str = "src/App.css";
const N: usize = 100;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// 最初の 5 回を除き、処理時間をミリ秒で出力する。書き込み自体は計測の対象外。
fn measure(name: &str, mut sample: impl FnMut(usize) -> Result<f64>) -> Result<()> {
	let mut times = Vec::new();

	for i in 0..N + 5 {
		let time = sample(i)?;

		if i >= 5 {
			times.push(time);
		}
	}

	times.sort_by(f64::total_cmp);
	println!(
		"{}",
		serde_json::json!({
			"name": name,
			"repeat": N,
			"mean": times.iter().sum::<f64>() / N as f64,
			"median": (times[N/2 - 1] + times[N/2]) / 2.0,
			"p95": times[N * 95 / 100 - 1]
		})
	);
	Ok(())
}

/// 開発者の変更を上書きしないよう、同梱サンプルを一時ディレクトリへ展開する。
fn main() -> Result<()> {
	let project = tempfile::tempdir()?;
	let root = project.path();

	fs::create_dir(root.join("src"))?;
	fs::write(root.join(ENTRY), APP)?;
	fs::write(root.join(STYLE), CSS)?;
	measure("counter-full", |_| {
		let start = Instant::now();
		let update = Compiler::new(root, ENTRY).build_all()?;
		let elapsed = start.elapsed().as_secs_f64() * 1000.0;

		assert!(update.modules.len() > 1 && update.styles.len() == 1);
		Ok(elapsed)
	})?;
	let mut compiler = Compiler::new(root, ENTRY);

	compiler.build_all()?;

	for (name, file, source, old, new) in [
		("counter-css", STYLE, CSS, "#2563eb", "#e11d48"),
		(
			"counter-tsx",
			ENTRY,
			APP,
			"count.value++",
			"count.value += 2",
		),
		("counter-noop", ENTRY, APP, "count.value++", "count.value++"),
	] {
		let replacement = source.replace(old, new);

		force_source(root, file, source, &mut compiler)?;
		measure(name, |i| {
			fs::write(
				root.join(file),
				if i % 2 == 0 { &replacement } else { source },
			)?;
			let changes = [file.into()];
			let start = Instant::now();
			let update = compiler.apply_changes(&changes)?;
			let elapsed = start.elapsed().as_secs_f64() * 1000.0;

			assert_eq!(update.modules.len(), usize::from(name == "counter-tsx"));
			assert_eq!(update.styles.len(), usize::from(name == "counter-css"));
			assert!(update.removed.is_empty());
			Ok(elapsed)
		})?;
	}

	Ok(())
}

/// 各計測の前にファイルとコンパイラを同じ状態に戻す。
fn force_source(
	root: &std::path::Path,
	file: &str,
	source: &str,
	compiler: &mut Compiler,
) -> Result<()> {
	fs::write(root.join(file), source)?;
	compiler.apply_changes(&[file.into()])?;
	Ok(())
}
