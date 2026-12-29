//! 開発サーバーの型検査。検査が通るまで変更したパスを保持し、修正時にまとめて反映する。

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use ruvo_compiler::{Diagnostic, Diagnostics};

use crate::project;

const WORKER: &str = include_str!("worker.cjs");

/// プロジェクトごとに独立した型検査プロセスを持つ。
pub struct Checker {
	root: PathBuf,
	source: PathBuf,
	worker: Option<Worker>,
	pending: BTreeSet<PathBuf>,
	checked: bool,
}

impl Checker {
	/// アプリ設定を持たない小さな JS サンプルでは Node.js を起動しない。
	pub fn new(root: &Path, source: &Path) -> Self {
		Self {
			root: root.to_owned(),
			source: source.to_owned(),
			worker: None,
			pending: BTreeSet::new(),
			checked: false,
		}
	}

	/// CSS のみを保存した場合は直前の型検査を再利用する。型エラー時は検査をやり直す。
	pub fn validate(&mut self, paths: &[PathBuf]) -> Result<Vec<PathBuf>, Diagnostics> {
		self.pending.extend(paths.iter().cloned());

		// CSS や画像だけの保存では、ネイティブコードの型は変わらない。
		let typed = paths.iter().any(|path| {
			crate::native::is_source(path)
				|| path
					.extension()
					.is_some_and(|ext| ext == "ts" || ext == "tsx" || ext == "js" || ext == "jsx")
		});

		if !self.checked || typed {
			ruvo_compiler::write_native_types(&self.root)?;
		}

		let styles_only = paths
			.iter()
			.all(|p| p.extension().is_some_and(|ext| ext == "css"));

		if (!self.checked || !styles_only) && self.root.join("tsconfig.json").is_file() {
			self.checked = false;

			match self.check() {
				Ok(errors) if errors.is_empty() => self.checked = true,
				Ok(errors) => return Err(Diagnostics(errors)),
				Err(err) => {
					// 子プロセスが終了した場合は次の保存で起動し直す。
					self.worker = None;
					return Err(Diagnostics(vec![Diagnostic {
						file: "tsconfig.json".into(),
						line: None,
						column: None,
						message: format!("Type check failed. {err:#}"),
					}]));
				}
			}
		}

		Ok(std::mem::take(&mut self.pending).into_iter().collect())
	}

	/// ローカルモジュールを優先する。グローバルの tsc のみがある環境でも検査できる。
	fn check(&mut self) -> Result<Vec<Diagnostic>> {
		if self.worker.is_none() {
			let Some(module) = project::typescript_module(&self.root, &self.source) else {
				let output = project::typescript(&self.root, &self.source)
					.args(["--noEmit", "--pretty", "false", "-p", "tsconfig.json"])
					.current_dir(&self.root)
					.output()
					.context("Install TypeScript with npm install")?;

				ensure!(
					output.status.success(),
					"{}{}",
					String::from_utf8_lossy(&output.stdout),
					String::from_utf8_lossy(&output.stderr)
				);
				return Ok(Vec::new());
			};

			self.worker = Some(Worker::start(&self.root, &module)?);
		}

		self.worker
			.as_mut()
			.context("Cannot initialize TypeScript")?
			.check()
	}
}

/// 標準入力を閉じて待つだけでは検査中に終了できないため、子プロセスも所有する。
struct Worker {
	child: Child,
	input: ChildStdin,
	responses: Receiver<String>,
}

impl Worker {
	/// TypeScript の解析結果を保持し、診断だけをパイプで受け取る。
	fn start(root: &Path, module: &Path) -> Result<Self> {
		let mut child = Command::new("node")
			.args(["-e", WORKER])
			.arg(module)
			.current_dir(root)
			.stdin(Stdio::piped())
			.stdout(Stdio::piped())
			.spawn()
			.context("Cannot start Node.js")?;
		let input = child
			.stdin
			.take()
			.context("Cannot open the type check input")?;
		let output = child
			.stdout
			.take()
			.context("Cannot open the type check output")?;
		let (sender, responses) = sync_channel(1);

		std::thread::spawn(move || {
			for line in BufReader::new(output).lines().map_while(Result::ok) {
				if sender.send(line).is_err() {
					break;
				}
			}
		});
		Ok(Self {
			child,
			input,
			responses,
		})
	}

	/// 失敗した子プロセスによって開発サーバー全体が停止し続けないようにする。
	fn check(&mut self) -> Result<Vec<Diagnostic>> {
		self.input.write_all(b"check\n")?;
		let response = self
			.responses
			.recv_timeout(Duration::from_secs(30))
			.context("No response from TypeScript")?;

		serde_json::from_str(&response).context("Cannot read TypeScript diagnostics")
	}
}

impl Drop for Worker {
	/// 開発を終了したら型検査プロセスも回収する。
	fn drop(&mut self) {
		let _ = self.child.kill();
		let _ = self.child.wait();
	}
}
