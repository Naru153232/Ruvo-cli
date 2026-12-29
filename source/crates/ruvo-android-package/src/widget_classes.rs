//! ウィジェットの種類ごとの受け口のクラスを、ホストとは別の dex にする。
//!
//! OS は種類をクラスで見分けるため、種類の数だけクラスが要る。中身のないクラスだけを
//! アプリごとに作り、処理を持つホストの classes.dex は共用のまま変えない。

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::apk::find_files;
use crate::widgets::symbol;
use crate::{AndroidSdk, MIN_SDK, PackageError, tool};

/// 受け口をまとめる外側のクラス。
pub(crate) const OUTER: &str = "AppWidgets";

/// ホストの classes.dex にある親クラスの代役。型の照合だけに使い、アプリには入れない。
const PARENT: &str = "package dev.ruvo.shell;\n\
	public class WidgetProvider extends android.appwidget.AppWidgetProvider {}\n";

/// 受け口のソースを作る。前置きがあるので、名前が Java の予約語でもよい。
fn source(names: &[&str]) -> String {
	let classes: String = names
		.iter()
		.map(|name| {
			format!(
				"\t/** {name} の受け口。 */\n\
				 \tpublic static final class W_{} extends WidgetProvider {{}}\n",
				symbol(name)
			)
		})
		.collect();

	format!("package dev.ruvo.shell;\npublic final class {OUTER} {{\n{classes}}}\n")
}

impl AndroidSdk {
	/// 受け口のクラスを `output` の `classes.dex` にする。
	pub fn compile_widgets(&self, names: &[&str], output: &Path) -> Result<(), PackageError> {
		let work = tempfile::tempdir().map_err(PackageError::io(output))?;
		let classes = work.path().join("classes");
		let mut files = Vec::new();

		fs::create_dir(&classes).map_err(PackageError::io(&classes))?;

		for (name, text) in [
			("WidgetProvider", PARENT.to_owned()),
			(OUTER, source(names)),
		] {
			let path = work.path().join(format!("{name}.java"));

			fs::write(&path, text).map_err(PackageError::io(&path))?;
			files.push(path);
		}

		tool::run(
			"javac",
			Command::new(self.java_tool("javac"))
				.args(["-encoding", "UTF-8", "--release", "11", "-Xlint:-options"])
				.arg("-classpath")
				.arg(self.android_jar())
				.arg("-d")
				.arg(&classes)
				.args(&files),
		)?;

		let parent = classes.join("dev/ruvo/shell/WidgetProvider.class");

		fs::remove_file(&parent).map_err(PackageError::io(&parent))?;

		let archive = work.path().join("widgets.jar");

		tool::run(
			"jar",
			Command::new(self.java_tool("jar"))
				.arg("cf0M")
				.arg(&archive)
				.arg("-C")
				.arg(&classes)
				.arg("."),
		)?;
		tool::run(
			"d8",
			Command::new(self.java_tool("java"))
				.arg("-cp")
				.arg(self.build_jar("d8.jar"))
				.args(["com.android.tools.r8.D8", "--release", "--min-api"])
				.arg(MIN_SDK.to_string())
				.arg("--lib")
				.arg(self.android_jar())
				.arg("--output")
				.arg(output)
				.arg(&archive),
		)
	}
}

/// 変換した dex を、`code` にあるアプリの dex の後ろの番号で加える。
///
/// ホストが classes.dex なので、最初は classes2.dex になる。
pub fn add_dex(dex: &Path, code: &Path) -> Result<(), PackageError> {
	let target = code.join(format!("classes{}.dex", find_files(code, "dex")?.len() + 2));

	fs::copy(dex, target).map_err(PackageError::io(dex))?;
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 受け口の名前が、マニフェストに書く名前と同じになる。
	#[test]
	fn declares_one_class_per_widget() {
		let text = source(&["new", "this-week"]);

		assert!(text.contains("class W_new extends WidgetProvider {}"));
		assert!(text.contains("class W_this_week extends WidgetProvider {}"));
	}

	/// アプリの dex がないときと、すでに2つあるときの番号が続く。
	#[test]
	fn numbers_follow_the_application_dex() {
		let work = tempfile::tempdir().unwrap();
		let dex = work.path().join("widgets.bin");
		let code = work.path().join("code");

		fs::write(&dex, "dex").unwrap();
		fs::create_dir(&code).unwrap();
		add_dex(&dex, &code).unwrap();
		assert!(code.join("classes2.dex").is_file());
		fs::write(code.join("classes3.dex"), "").unwrap();
		add_dex(&dex, &code).unwrap();
		assert_eq!(fs::read(code.join("classes4.dex")).unwrap(), b"dex");
	}
}
