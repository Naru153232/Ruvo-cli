//! アプリの型検査、画面を開かない操作テスト、配布ファイルの内訳と変換時間の測定。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context, Result, ensure};
use ruvo_compiler::{Compiler, UpdateSet};
use ruvo_protocol::ServerMessage;
use serde_json::json;

use crate::config::Config;
use crate::project;

/// アプリを入力とするコマンドの共通引数。
#[derive(clap::Args)]
pub struct Project {
	/// Root directory of the app
	#[arg(long, default_value = ".")]
	pub root: PathBuf,
	/// The first file to run
	#[arg(long)]
	pub entry: Option<String>,
}

/// 画面操作と最終表示の確認条件。
#[derive(clap::Args)]
pub struct Test {
	#[command(flatten)]
	pub project: Project,
	/// Press buttons whose label or aria-label matches, in order (repeatable)
	#[arg(long)]
	press: Vec<String>,
	/// Check that the screen after the actions contains this exact text or label (repeatable)
	#[arg(long, allow_negative_numbers = true)]
	expect: Vec<String>,
	/// Logical screen size
	#[arg(long, default_value = "800x600")]
	size: String,
	/// Tap x,y coordinates in order (after --press)
	#[arg(long)]
	tap: Vec<String>,
	/// Drag the mouse from x1,y1 to x2,y2, hold 1 second and release (after --press)
	#[arg(long, allow_hyphen_values = true)]
	drag: Vec<String>,
	/// Check that the last selected text matches
	#[arg(long)]
	expect_selected: Option<String>,
	/// Save the screen after the actions to a new PNG
	#[arg(long)]
	snapshot: Option<PathBuf>,
	/// Use only a headless host already set up
	#[arg(long)]
	pub frozen: bool,
	/// Output results and diagnostics as JSON
	#[arg(long)]
	pub json: bool,
}

impl Test {
	/// アプリごとに専用の一時領域を使い、テストが成功した場合だけ画像を公開する。
	pub fn run(&self, host: &Path, files: UpdateSet) -> Result<()> {
		let dir = tempfile::tempdir()?;
		let data = dir.path().join("update.json");

		fs::write(&data, ServerMessage::Update(files.into_update(1)).to_json())?;
		let mut command = Command::new(host);

		command
			.arg(data)
			.env("RUVO_HEADLESS_SIZE", &self.size)
			.env("RUVO_HEADLESS_SCALE", "1")
			.env_remove("RUVO_HEADLESS_OUT");
		let image = dir.path().join("output.png");

		if let Some(path) = &self.snapshot {
			ensure!(
				path.extension().is_some_and(|s| s == "png"),
				"The output must be a .png file"
			);
			ensure!(!path.try_exists()?, "{} already exists", path.display());
			command.env("RUVO_HEADLESS_OUT", &image);
		}

		for label in &self.press {
			command.arg("--press").arg(label);
		}

		for point in &self.tap {
			command.arg("--tap").arg(point);
		}

		for path in &self.drag {
			command.arg("--drag").arg(path);
		}

		for label in &self.expect {
			command.arg("--expect").arg(label);
		}

		if let Some(text) = &self.expect_selected {
			command.arg("--expect-selected").arg(text);
		}

		let failed_to_run = "Cannot run the headless host";
		let status = if self.json {
			// 標準出力は JSON だけにするので、ホストの出力は標準エラーに回す。
			let output = command.output().context(failed_to_run)?;

			std::io::stderr().write_all(&output.stdout)?;
			std::io::stderr().write_all(&output.stderr)?;
			output.status
		} else {
			command.status().context(failed_to_run)?
		};

		ensure!(status.success(), "The screen test failed");

		if let Some(path) = &self.snapshot {
			let parent = path
				.parent()
				.filter(|s| !s.as_os_str().is_empty())
				.unwrap_or(Path::new("."));
			let mut file = tempfile::NamedTempFile::new_in(parent)?;
			let mut frame = fs::File::open(image).context("The screen was not drawn")?;

			ensure!(
				std::io::copy(&mut frame, &mut file)? > 0,
				"The screen is blank"
			);
			file.persist_noclobber(path)?;

			if self.json {
				eprintln!("Image saved {}", path.display());
			} else {
				println!("Image saved {}", path.display());
			}
		}

		if self.json {
			crate::report::success(
				"test",
				json!({
					"presses": self.press.len(),
					"expects": self.expect.len(),
					"snapshot": self.snapshot.as_ref().map(|path| path.to_string_lossy()),
				}),
			);
		} else {
			println!(
				"Test passed • {} actions, {} expectations",
				self.press.len(),
				self.expect.len()
			);
		}

		Ok(())
	}
}

impl Project {
	/// 最初に実行するファイル。
	pub fn entry(&self) -> Result<String> {
		Config::entry_of(&self.root, self.entry.clone())
	}

	/// 通常のビルドと同じ手順で設定と依存関係を検査する。
	pub fn checked(&self, source: &Path) -> Result<(Config, UpdateSet)> {
		let config = Config::load(&self.root)?;

		Ok((
			config,
			project::checked(&self.root, source, &self.entry()?)?,
		))
	}

	/// アプリを起動せず、依存ファイルとホストを除いた配布時の容量を報告する。
	pub fn inspect(&self, source: &Path, json: bool) -> Result<()> {
		let config = Config::load(&self.root)?;
		let build = config.build;
		let (files, ui) = project::inspected(&self.root, source, &self.entry()?)?;
		let mut bundle = files.package_configured(
			build.tree_shaking,
			build.minify,
			false,
			config.remote_images,
		)?;

		bundle.features.widgets &= !config.all_widgets(&files.widgets)?.is_empty();
		let bytes = bundle.code.len();
		let report = |id: &str, size: usize| json!({ "id": id, "bytes": size });
		let modules: Vec<_> = files
			.modules
			.iter()
			.map(|m| report(&m.id, m.code.len()))
			.collect();
		let styles: Vec<_> = files
			.styles
			.iter()
			.map(|s| report(&s.id, s.css.len()))
			.collect();
		let assets: Vec<_> = files
			.assets
			.iter()
			.map(|a| report(&a.id, a.data.len()))
			.collect();

		if json {
			println!(
				"{}",
				json!({
					"entry": files.entry, "bundleBytes": bytes,
					"nativeFeatures": bundle.features, "lazyModules": bundle.lazy_modules, "ui": ui,
					"modules": modules, "styles": styles, "assets": assets,
				})
			);
		} else {
			println!("Entry {} • release JS {bytes} bytes", files.entry);
			println!(
				"Native features • settings {} • files {} • haptics {} • notifications {} • camera {} • coarse location {} • network {} • secure storage {} • biometrics {} • share {} • widgets {} • audio {} • video {} • SVG {} • WebSocket {}",
				bundle.features.storage,
				bundle.features.files,
				bundle.features.haptics,
				bundle.features.notifications,
				bundle.features.camera,
				bundle.features.location,
				bundle.features.network,
				bundle.features.secrets,
				bundle.features.biometrics,
				bundle.features.share,
				bundle.features.widgets,
				bundle.features.audio,
				bundle.features.video,
				bundle.features.svg,
				bundle.features.websocket
			);

			match &bundle.lazy_modules {
				Some(ids) if !ids.is_empty() => {
					println!("{} lazily evaluated • {}", ids.len(), ids.join(", "))
				}
				None => println!("Cannot determine lazy evaluation targets"),
				_ => {}
			}

			for (id, counts) in ui {
				println!(
					"JSX {id} • static {} (leaves {}) • dynamic {}",
					counts.static_elements, counts.static_leaves, counts.dynamic_elements
				);
			}

			println!("Each transformed file before compression");

			for item in modules.iter().chain(&styles).chain(&assets) {
				println!(
					"{:>10}  {}",
					item["bytes"],
					item["id"].as_str().unwrap_or_default()
				);
			}
		}

		Ok(())
	}

	/// 実ファイルを書き換えずに、型検査を除いた全変換と再変換を繰り返して測る。
	pub fn benchmark(&self, source: &Path, iterations: u32, json: bool) -> Result<()> {
		self.checked(source)?;
		let root = self.root.canonicalize()?;
		let file = self.entry()?;
		let mut compiler = Compiler::new(&root, &file);

		compiler.build_all()?;
		let entry = [root.join(&file)];
		let mut reports = Vec::new();

		for name in ["full", "entry-unchanged"] {
			let mut samples = Vec::new();

			for _ in 0..iterations + 5 {
				let start = Instant::now();

				if name == "full" {
					compiler.build_all()?;
				} else {
					compiler.apply_changes(&entry)?;
				}

				samples.push(start.elapsed().as_secs_f64() * 1000.0);
			}

			let (mean, median, p95) = summarize(&mut samples[5..]);

			reports.push(
				json!({ "name": name, "iterations": iterations, "unit": "ms",
				"mean": mean, "median": median, "p95": p95 }),
			);

			if !json {
				println!(
					"{name}  {iterations} runs  mean {mean:.3} ms  median {median:.3} ms  p95 {p95:.3} ms"
				);
			}
		}

		if json {
			println!("{}", serde_json::to_string(&reports)?);
		}

		Ok(())
	}
}

/// 1 件以上の試行から平均、中央値、上から 5% の境界を返す。
fn summarize(samples: &mut [f64]) -> (f64, f64, f64) {
	samples.sort_by(f64::total_cmp);
	let n = samples.len();
	let median = (samples[(n - 1) / 2] + samples[n / 2]) / 2.0;

	(
		samples.iter().sum::<f64>() / n as f64,
		median,
		samples[(n * 95).div_ceil(100) - 1],
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 件数が偶数・奇数・1 件のときに丸め位置を確認する。
	#[test]
	fn statistics() {
		assert_eq!(summarize(&mut [3.0]), (3.0, 3.0, 3.0));
		assert_eq!(summarize(&mut [4.0, 1.0, 3.0, 2.0]), (2.5, 2.5, 4.0));
		let mut times: Vec<_> = (1..=100).rev().map(f64::from).collect();

		assert_eq!(summarize(&mut times), (50.5, 50.5, 95.0));
	}
}
