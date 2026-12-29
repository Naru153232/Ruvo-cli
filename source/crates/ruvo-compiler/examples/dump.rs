//! プロジェクト全体の update を JSON で出力する。
//! `cargo run -p ruvo-compiler --example dump -- examples/hello src/App.tsx`

use ruvo_compiler::Compiler;
use ruvo_protocol::ServerMessage;

/// 引数のプロジェクトを変換して出力する。
fn main() {
	let mut args = std::env::args().skip(1);
	let root = args.next().expect("usage: dump <project root> [entry]");
	let entry = args.next().unwrap_or_else(|| "src/App.tsx".to_string());

	match Compiler::new(root, &entry).build_all() {
		Ok(update) => println!("{}", ServerMessage::Update(update.into_update(1)).to_json()),
		Err(errors) => {
			eprintln!("{errors}");
			std::process::exit(1);
		}
	}
}
