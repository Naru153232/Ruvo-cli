//! 保存した変換結果を使う条件と、使わない条件を一時ディレクトリで確かめる。

use std::fs;
use std::path::{Path, PathBuf};

use super::{CacheStats, DEFAULT_CACHE_LIMIT, EXTENSION, VERSION};
use crate::{Compiler, UpdateSet};

const ENTRY: &str = "src/App.tsx";
const APP: &str = r#"import { state, View, Text } from "ruvo";
import { label } from "./label";
import "./App.css";
export default function App() {
	const count = state(0);
	return <View><Text>{label(count.value)}</Text></View>;
}
"#;
const LABEL: &str = "export const label = (n: number): string => `数 ${n}`;\n";

/// アプリと保存先を持つ一時プロジェクト。
struct Project {
	folder: tempfile::TempDir,
}

impl Project {
	/// エントリ、依存 1 件、スタイル 1 件を書き出す。
	fn new() -> Self {
		let folder = tempfile::tempdir().unwrap();
		let project = Project { folder };

		project.write(ENTRY, APP);
		project.write("src/label.ts", LABEL);
		project.write("src/App.css", ".title { color: red; }\n");
		project
	}

	/// プロジェクトのルート。
	fn root(&self) -> PathBuf {
		self.folder.path().join("app")
	}

	/// 保存先。
	fn cache(&self) -> PathBuf {
		self.folder.path().join("cache")
	}

	/// ルートからの相対パスに書く。
	fn write(&self, file: &str, text: &str) {
		let path = self.root().join(file);

		fs::create_dir_all(path.parent().unwrap()).unwrap();
		fs::write(path, text).unwrap();
	}

	/// 新しいプロセスに相当するコンパイラで全変換する。
	fn build(&self, version: &str, entry: &str) -> (UpdateSet, CacheStats) {
		let mut compiler = Compiler::new(self.root(), entry).with_cache_options(
			self.cache(),
			version,
			DEFAULT_CACHE_LIMIT,
		);
		let update = compiler.build_all().unwrap();

		(update, compiler.cache_stats())
	}

	/// 保存先を使わない変換結果。
	fn plain(&self) -> UpdateSet {
		Compiler::new(self.root(), ENTRY).build_all().unwrap()
	}

	/// 保存ファイルの一覧。
	fn entries(&self) -> Vec<PathBuf> {
		let mut files: Vec<PathBuf> = fs::read_dir(self.cache())
			.unwrap()
			.map(|entry| entry.unwrap().path())
			.filter(|path| super::is_entry(path))
			.collect();

		files.sort();
		files
	}
}

/// 利用状況を (利用, なし, 不採用, 保存) の順で比べる。
fn counts(stats: CacheStats) -> (u64, u64, u64, u64) {
	(stats.hits, stats.misses, stats.rejected, stats.stored)
}

/// 2 回目は変換せず、コード、状態保持のキー、ソースマップが保存なしの結果と一致する。
#[test]
fn second_start_reuses_identical_output() {
	let project = Project::new();
	let (first, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (0, 2, 0, 2));
	let (second, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (2, 0, 0, 0));
	assert_eq!(first, second);
	assert_eq!(second, project.plain());
	let app = second.modules.iter().find(|m| m.id == ENTRY).unwrap();

	assert!(app.code.contains("$$ruvo") && app.code.contains("\"count\""));
	assert!(app.map.as_ref().is_some_and(|map| map.contains(ENTRY)));
}

/// 内容が変わったファイルだけを変換し直し、保存ファイルは増やさずに置き換える。
#[test]
fn changed_source_is_recompiled() {
	let project = Project::new();

	project.build(VERSION, ENTRY);
	project.write("src/label.ts", &LABEL.replace("数", "回"));
	let (update, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (1, 0, 1, 1));
	assert_eq!(update, project.plain());
	assert_eq!(project.entries().len(), 2);
	// 元に戻しても、置き換えた後の古い結果は使わない。
	project.write("src/label.ts", LABEL);
	let (update, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (1, 0, 1, 1));
	assert_eq!(update, project.plain());
}

/// コンパイラの版が違う保存結果は 1 件も使わない。
#[test]
fn other_compiler_version_is_ignored() {
	let project = Project::new();

	project.build("0.1.0-old", ENTRY);
	let (update, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (0, 0, 2, 2));
	assert_eq!(update, project.plain());
	assert_eq!(counts(project.build(VERSION, ENTRY).1), (2, 0, 0, 0));
}

/// エントリの指定が変わると、起動処理の有無が違う 2 つのモジュールを変換し直す。
#[test]
fn entry_setting_is_part_of_the_key() {
	let project = Project::new();

	project.write(
		"src/Other.tsx",
		"import App from \"./App\";\nexport default App;\n",
	);
	project.build(VERSION, ENTRY);
	let (update, stats) = project.build(VERSION, "src/Other.tsx");

	// label.ts だけを再利用し、App.tsx は不採用、Other.tsx は新規。
	assert_eq!(counts(stats), (1, 1, 1, 2));
	let plain = Compiler::new(project.root(), "src/Other.tsx")
		.build_all()
		.unwrap();

	assert_eq!(update, plain);
}

/// ファイルの追加で import の解決先が変わったら、内容が同じでも使わない。
#[test]
fn moved_import_target_is_recompiled() {
	let project = Project::new();

	project.build(VERSION, ENTRY);
	// 同じ指定子で .tsx が .ts より先に見つかる。
	project.write(
		"src/label.tsx",
		"export const label = (n: number) => `新 ${n}`;\n",
	);
	let (update, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (0, 1, 1, 2));
	assert!(update.modules.iter().any(|m| m.id == "src/label.tsx"));
	assert!(!update.modules.iter().any(|m| m.id == "src/label.ts"));
	assert_eq!(update, project.plain());
}

/// 壊した内容を 1 種類ずつ試し、どれも変換し直して正しい結果に置き換える。
#[test]
fn damaged_entries_are_rebuilt() {
	let project = Project::new();
	let (expected, _) = project.build(VERSION, ENTRY);
	let damage: [fn(&Path); 6] = [
		|path| fs::write(path, b"").unwrap(),
		|path| fs::write(path, b"\xff\xfe not text").unwrap(),
		|path| {
			let bytes = fs::read(path).unwrap();

			fs::write(path, &bytes[..bytes.len() / 2]).unwrap();
		},
		|path| {
			let mut bytes = fs::read(path).unwrap();
			let last = bytes.len() - 20;

			bytes[last] ^= 1;
			fs::write(path, bytes).unwrap();
		},
		|path| {
			let mut bytes = fs::read(path).unwrap();

			bytes.extend_from_slice(b"0\n\n");
			fs::write(path, bytes).unwrap();
		},
		|path| {
			fs::remove_file(path).unwrap();
			fs::create_dir(path).unwrap();
		},
	];

	for (index, breaker) in damage.iter().enumerate() {
		for path in project.entries() {
			breaker(&path);
		}

		let (update, stats) = project.build(VERSION, ENTRY);

		assert_eq!(update, expected, "damage {index}");
		assert_eq!(stats.hits, 0, "damage {index}");

		if index < 5 {
			assert_eq!(counts(stats), (0, 0, 2, 2), "damage {index}");
			assert_eq!(counts(project.build(VERSION, ENTRY).1), (2, 0, 0, 0));
		} else {
			// ディレクトリに置き換わった場所には保存できないが、変換は続ける。
			assert_eq!(counts(stats), (0, 2, 0, 0), "damage {index}");
		}
	}
}

/// 保存先を作れなくても、変換結果は保存なしと同じになる。
#[test]
fn unusable_directory_does_not_stop_compilation() {
	let project = Project::new();

	fs::write(project.cache(), "ファイル").unwrap();
	let (update, stats) = project.build(VERSION, ENTRY);

	assert_eq!(counts(stats), (0, 2, 0, 0));
	assert_eq!(update, project.plain());
}

/// 保存後の変更は次の起動で使い、変換エラーは保存しない。
#[test]
fn incremental_changes_are_saved_but_errors_are_not() {
	let project = Project::new();
	let mut compiler = Compiler::new(project.root(), ENTRY).with_cache(project.cache());

	compiler.build_all().unwrap();
	project.write(
		"src/label.ts",
		"export const label = (n: number) => `変更 ${n}`;\n",
	);
	compiler.apply_changes(&["src/label.ts".into()]).unwrap();
	assert_eq!(compiler.cache_stats().stored, 3);
	assert_eq!(counts(project.build(VERSION, ENTRY).1), (2, 0, 0, 0));

	project.write("src/label.ts", "export const label = (;\n");
	assert!(compiler.apply_changes(&["src/label.ts".into()]).is_err());
	assert_eq!(compiler.cache_stats().stored, 3);
	project.write("src/label.ts", LABEL);
	let fixed = compiler.apply_changes(&["src/label.ts".into()]).unwrap();

	assert_eq!(fixed.modules.len(), 1);
	assert_eq!(compiler.snapshot().unwrap(), project.plain());
}

/// 上限を超えると古い順に消し、中断で残った古い一時ファイルも消す。無関係なファイルは残す。
#[test]
fn prune_removes_oldest_entries_and_stale_temporaries() {
	let project = Project::new();

	project.build(VERSION, ENTRY);
	let files = project.entries();
	let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
	let age = |path: &Path| {
		let file = fs::File::options().write(true).open(path).unwrap();

		file.set_modified(old).unwrap();
	};

	age(&files[0]);
	let stale = project.cache().join(".tmp-1-0");
	let active = project.cache().join(".tmp-1-1");
	let other = project.cache().join("notes.txt");

	for path in [&stale, &active, &other] {
		fs::write(path, "x").unwrap();
	}

	age(&stale);
	let keep = fs::metadata(&files[1]).unwrap().len();

	super::prune::run(&project.cache(), keep);
	assert!(!files[0].exists() && files[1].exists());
	assert!(!stale.exists() && active.exists() && other.exists());

	// 上限 0 では全変換のたびに全件を消すが、結果は変わらない。
	let mut compiler = Compiler::new(project.root(), ENTRY).with_cache_limit(project.cache(), 0);

	assert_eq!(compiler.build_all().unwrap(), project.plain());
	assert!(project.entries().is_empty());
	assert!(other.exists());
	assert_eq!(EXTENSION, "vxc");
}
