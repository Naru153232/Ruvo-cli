//! 言語ごとの受け口を作り、C++ はこの PC のコンパイラで実際に動かして検証する。

use std::fs;
use std::path::Path;

use super::NativeCode;
use super::{jvm, swift};

/// `src/N.拡張子` だけを import したアプリの、ネイティブコードを読む。
fn load(root: &Path, extension: &str, source: &str) -> NativeCode {
	let id = format!("src/N.{extension}");
	// 実際の呼び出し元と同じく実体のパスを渡す。macOS の一時フォルダーはリンクの先にある。
	let root = &root.canonicalize().unwrap();

	fs::create_dir(root.join("src")).unwrap();
	fs::write(root.join(&id), source).unwrap();
	NativeCode::load(root, [id.as_str()]).unwrap()
}

/// `#if` の枝の関数は、受け口でも同じ条件で囲む。
#[test]
fn swift_adapters_repeat_conditions() {
	let root = tempfile::tempdir().unwrap();
	let source = "public final class N {\n#if os(iOS)\npublic func a() -> Int { 1 }\n#else\n\
		public func a() -> Int { 2 }\n#endif\n}\n";
	let text = swift::adapters(&load(root.path(), "swift", source));
	let find = |part: &str| text.find(part).unwrap_or_else(|| panic!("{part}\n{text}"));

	assert_eq!(text.matches("case \"a\":").count(), 2);
	assert!(find("#if (os(iOS))\n") < find("case \"a\":"));
	assert!(find("#if !(os(iOS))\n") > find("case \"a\":"));
	// インスタンスを使う関数が一つもない OS では、クラスを参照しない。
	assert!(text.contains("#if ((os(iOS))) || (!(os(iOS)))\n\t@MainActor"));
}

/// クラスの外の関数は、`@file:JvmName` のクラスから探す。
#[test]
fn kotlin_file_class_name_is_used() {
	let root = tempfile::tempdir().unwrap();
	let source =
		"@file:JvmName(\"Tools\")\npackage a.b\n\nfun out() {}\nclass N { fun inner() {} }\n";
	let text = jvm::table(&load(root.path(), "kt", source));

	assert!(text.contains(r#""out", "a.b.Tools", "0""#), "{text}");
	assert!(text.contains(r#""inner", "a.b.N", "0""#), "{text}");
}

/// 作ったライブラリを開き、関数を順に呼んで返事を表示するプログラム。
#[cfg(target_os = "linux")]
const DRIVER: &str = r#"
#include <condition_variable>
#include <cstdint>
#include <cstdio>
#include <dlfcn.h>
#include <mutex>
using Done = void (*)(uint64_t, int, const char*);
static std::mutex lock;
static std::condition_variable ready;
static bool finished;
static void done(uint64_t, int status, const char* data) {
	std::lock_guard<std::mutex> guard(lock);
	std::printf("%d %s\n", status, data == nullptr ? "" : data);
	finished = true;
	ready.notify_one();
}
int main(int count, char** values) {
	void* library = dlopen(values[1], RTLD_NOW);
	if (library == nullptr) { std::puts(dlerror()); return 1; }
	auto start = reinterpret_cast<void (*)(uint64_t, const char*, const char*, const char*, Done)>(
		dlsym(library, "ruvo_native_start"));
	for (int index = 2; index + 1 < count; index += 2) {
		std::unique_lock<std::mutex> guard(lock);
		finished = false;
		guard.unlock();
		start(1, "app_N", values[index], values[index + 1], done);
		guard.lock();
		ready.wait(guard, [] { return finished; });
	}
}
"#;

/// C++ の関数を、渡した引数の JSON で呼んだ返事。
#[cfg(target_os = "linux")]
fn call_cpp(source: &str, calls: &[(&str, &str)]) -> Vec<String> {
	use std::process::Command;

	let root = tempfile::tempdir().unwrap();
	let code = load(root.path(), "cpp", source);
	let library = root.path().join("libn.so");
	let driver = root.path().join("driver");
	let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

	super::cpp::build(&repository, &code, &library, false).unwrap();
	fs::write(root.path().join("driver.cpp"), DRIVER).unwrap();
	super::compile(
		Command::new("c++")
			.args([
				"-std=c++17",
				"-pthread",
				"driver.cpp",
				"-ldl",
				"-o",
				"driver",
			])
			.current_dir(root.path()),
		"",
	)
	.unwrap();

	let output = Command::new(driver)
		.arg(&library)
		.args(calls.iter().flat_map(|(name, args)| [*name, *args]))
		.output()
		.unwrap();
	let text = String::from_utf8(output.stdout).unwrap();

	assert!(output.status.success(), "{text}");
	text.lines().map(str::to_owned).collect()
}

/// 配布するライブラリには、内部の関数の名前とソースの場所を残さず、開発用には残す。
#[cfg(target_os = "linux")]
#[test]
fn packaged_cpp_hides_names_and_paths() {
	let source = r#"#include <ruvo.h>
		__attribute__((noinline)) std::string hidden_helper() { return __FILE__; }
		RUVO_EXPORT std::string where() { return hidden_helper(); }
	"#;
	let root = tempfile::tempdir().unwrap();
	let code = load(root.path(), "cpp", source);
	let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
	let place = root.path().canonicalize().unwrap();

	for strip in [false, true] {
		let library = root.path().join(format!("{strip}/libn.so"));

		super::cpp::build(&repository, &code, &library, strip).unwrap();

		let bytes = fs::read(&library).unwrap();
		let has = |text: &str| {
			bytes
				.windows(text.len())
				.any(|part| part == text.as_bytes())
		};

		assert_eq!(has("hidden_helper"), !strip);
		assert_eq!(has(place.to_str().unwrap()), !strip);
		assert!(has("ruvo_native_start"));
	}
}

/// 列挙型と、後に書いた構造体や自分自身を持つ構造体を、受け取って返せる。
#[cfg(target_os = "linux")]
#[test]
fn cpp_structs_and_enums_round_trip() {
	let source = r#"#include <ruvo.h>
		struct Late;
		struct Tree { int size{3}; std::vector<Tree> children; std::vector<Late> late; };
		enum class Color { Red = 1 << 0, Blue = 1 << 1 };
		struct Late { Color color = Color::Red; std::optional<Color> other; };
		[[nodiscard]] RUVO_EXPORT Tree echo([[maybe_unused]] const Tree& tree) { return tree; }
		RUVO_EXPORT Color color(Late late) { return late.color; }
		#ifdef _WIN32
		RUVO_EXPORT int system_name() { return 1; }
		#else
		RUVO_EXPORT int system_name() { return 2; }
		#endif
	"#;
	let tree = r#"{"size":5,"children":[{"size":1,"children":[],"late":[]}],"late":[{"color":"Blue","other":null}]}"#;
	let replies = call_cpp(
		source,
		&[
			("echo", &format!("[{tree}]")),
			("color", r#"[{"color":"Blue"}]"#),
			("color", r#"[{"color":"Green"}]"#),
			("system_name", "[]"),
		],
	);

	assert_eq!(replies[0], format!("0 {{\"value\":{tree}}}"));
	assert_eq!(replies[1], r#"0 {"value":"Blue"}"#);
	assert!(
		replies[2].contains("Color の値ではありません"),
		"{}",
		replies[2]
	);
	assert_eq!(replies[3], r#"0 {"value":2}"#);
}

/// 項目の多いオブジェクトでも、書き換え、順番、写し、読み取りが正しい。
#[cfg(target_os = "linux")]
#[test]
fn cpp_large_objects_keep_order_and_replace_values() {
	let source = r#"#include <ruvo.h>
		RUVO_EXPORT ruvo::Json many(int count) {
			ruvo::Json table;
			for (int index = 0; index < count; index++) { table.set("k" + std::to_string(index), index); }
			ruvo::Json copy = table;
			copy.set("k1", -1).set("new", 1);
			table.set("k0", -5);
			return ruvo::Json::array({static_cast<double>(table.keys().size()), table["k0"], table["k1"],
				table["new"], copy["k1"], copy["new"], copy.keys().back(), table["k" + std::to_string(count - 1)]});
		}
	"#;
	let replies = call_cpp(source, &[("many", "[3]"), ("many", "[100000]")]);

	assert_eq!(replies[0], r#"0 {"value":[3,-5,1,null,-1,1,"new",2]}"#);
	assert_eq!(
		replies[1],
		r#"0 {"value":[100000,-5,1,null,-1,1,"new",99999]}"#
	);
}

/// `BottomTab` だけを使うアプリも、開発中に OS のタブバーを組み込む。
#[test]
fn bottom_tabs_rebuild_the_development_host() {
	assert!(super::is_related("ruvo/bottom-tab"));
	assert!(super::is_related("ruvo/bottom-tabs"));
	assert!(super::is_related("ruvo/native-tabs"));
	assert!(!super::is_related("ruvo/view"));
}
