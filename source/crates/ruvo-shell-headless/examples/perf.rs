//! 起動、更新、描画の時間と、長時間の更新でのメモリを、実際のホストと同じ処理で測る。
//!
//! 文字計測(parley)とCPU描画を含む。ウィンドウ、画面への転送、ファイル監視、通信は含まない。
//!
//! - `cargo run --release -p ruvo-shell-headless --example perf`: 時間を測る。
//! - `... --example perf -- cold <更新.json>`: 更新の書き出し。起動をプロセスごと測るときに使う。
//! - `... --example perf -- soak [回数]`: 文字が毎回変わる画面を描き続けて、常駐量を記録する。
//! - `... --example perf -- remount plain 100`: 一覧を作り直し、毎回破棄した後に測る。
//!   `virtual` も同じ行数、同じ大きさで試せる。

#[path = "perf/memory.rs"]
mod memory;

#[path = "../src/app.rs"]
#[allow(dead_code)]
mod app;
#[path = "../src/host.rs"]
#[allow(dead_code)]
mod host;
#[path = "../src/picture.rs"]
#[allow(dead_code)]
mod picture;

use std::fs;
use std::time::{Duration, Instant};

use ruvo_compiler::Compiler;
use ruvo_platform::{Event, Viewport, WheelEvent};
use ruvo_protocol::{ServerMessage, Update};

use app::App;

/// 失敗の説明。取り込んだホストの部品もこの型を使う。
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const ENTRY: &str = "src/App.tsx";
const STYLE: &str = "src/App.css";
/// 集計に含めない最初の回数。
const WARMUP: usize = 3;
/// 一つの区間を測る回数。
const SAMPLES: usize = 30;
/// 画面の大きさ。高精細な画面を想定して、倍率は2にする。
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 800.0;
const SCALE: f32 = 2.0;

const COUNTER: &str = include_str!("../../../examples/counter/src/App.tsx");
const COUNTER_CSS: &str = include_str!("../../../examples/counter/src/App.css");

const LIST: &str = r#"
	import { Button, Text, View, state } from "ruvo";
	import "./App.css";
	export default function App() {
		const count = state(0);
		return <View className="page">
			<Button onPress={() => count.value++}>増やす</Button>
			<View className="list">
				<Text>{"値 " + count.value}</Text>
				{Array.from({ length: COUNT }, (_, i) => <Text className="row" key={i}>{"項目 " + i}</Text>)}
			</View>
		</View>;
	}
"#;
const LIST_CSS: &str =
	".page{height:100%}.list{flex:1;overflow:auto}.row{padding:4px;color:#111111}";

const SPINNER: &str = r#"
	import { Text, View } from "ruvo";
	import "./App.css";
	export default function App() {
		return <View className="page"><View className="box"><Text>回転</Text></View></View>;
	}
"#;
const SPINNER_CSS: &str = "@keyframes spin{from{transform:rotate(0deg)}to{transform:rotate(360deg)}}\
	.page{padding:40px}.box{width:120px;height:120px;background:#2563eb;animation:spin 1s linear infinite}";

/// 長時間試験の画面。文字が毎回変わるので、文字計測と字形の描画がキャッシュをためないか分かる。
const CHURN: &str = r#"
	import { Button, Text, View, state } from "ruvo";
	import "./App.css";
	export default function App() {
		const count = state(0);
		const letters = () => Array.from({ length: 8 }, (_, i) =>
			String.fromCharCode(0x4e00 + (count.value * 8 + i) % 4000)).join("");
		return <View className="page">
			<Button onPress={() => count.value++}>増やす</Button>
			<Text>{"値 " + count.value + " " + letters()}</Text>
		</View>;
	}
"#;

/// 中央値、p95、平均、最小、最大。単位は渡した値のまま。
#[derive(Debug, PartialEq)]
struct Summary {
	median: f64,
	p95: f64,
	mean: f64,
	min: f64,
	max: f64,
}

/// 集計する。p95 は小さい順に並べて、件数の95%を切り上げた順位。
fn summarize(mut values: Vec<f64>) -> Summary {
	assert!(!values.is_empty());
	values.sort_by(f64::total_cmp);
	let count = values.len();

	Summary {
		median: (values[(count - 1) / 2] + values[count / 2]) / 2.0,
		p95: values[(count * 95).div_ceil(100) - 1],
		mean: values.iter().sum::<f64>() / count as f64,
		min: values[0],
		max: values[count - 1],
	}
}

/// 集計を1行のJSONで出す。
fn report(app: &str, name: &str, values: Vec<f64>) {
	let repeat = values.len();
	let summary = summarize(values);

	println!(
		"{}",
		serde_json::json!({
			"app": app, "name": name, "unit": "ms", "repeat": repeat,
			"median": summary.median, "p95": summary.p95, "mean": summary.mean,
			"min": summary.min, "max": summary.max,
		})
	);
}

/// ミリ秒にする。
fn ms(duration: Duration) -> f64 {
	duration.as_secs_f64() * 1000.0
}

/// 実際のSDKとコンパイラで、`source` と `css` の更新を作る。
fn compile(source: &str, css: &str) -> Result<Update> {
	let dir = tempfile::tempdir()?;
	let root = dir.path();

	fs::create_dir(root.join("src"))?;
	fs::write(root.join(ENTRY), source)?;
	fs::write(root.join(STYLE), css)?;
	Ok(Compiler::new(root, ENTRY).build_all()?.into_update(1))
}

/// アプリの例外があれば失敗にする。壊れた画面の時間を記録しないため。
fn check(app: &mut App) -> Result<()> {
	for message in app.take_messages() {
		if let ruvo_protocol::EngineMessage::Error(error) = message {
			return Err(format!("アプリでエラーが起きました: {}", error.message).into());
		}
	}

	Ok(())
}

/// 空の画面を作り、更新を反映して最初の1枚を描く。時計は手で進める。
fn mount(update: &Update) -> Result<App> {
	let viewport = Viewport::new(WIDTH, HEIGHT, SCALE);
	let mut app = App::new(viewport, Some(0.0))?;

	app.engine.apply_update(update.clone());
	app.advance(Duration::ZERO)?;
	check(&mut app)?;
	Ok(app)
}

/// `label` を持つ要素の番号を返す。
fn find(app: &mut App, label: &str) -> Result<ruvo_platform::NodeId> {
	let nodes = app.engine.semantics();
	let node = nodes.iter().find(|node| node.label == label);

	Ok(node.ok_or_else(|| format!("{label} がありません"))?.id)
}

/// ボタンを一度押し、JSの処理と描画の時間を分けて返す。
fn press(app: &mut App, label: &str) -> Result<(Duration, Duration)> {
	let id = find(app, label)?;
	let start = Instant::now();

	if !app.engine.accessibility_activate(id) {
		return Err(format!("{label} を押せません").into());
	}

	let handled = start.elapsed();
	let start = Instant::now();

	app.advance(Duration::from_millis(16))?;
	let drawn = start.elapsed();

	check(app)?;
	Ok((handled, drawn))
}

/// 版番号を進めて更新を反映し、描き終わるまでの時間を返す。
fn apply(app: &mut App, mut update: Update, rev: u64) -> Result<Duration> {
	update.rev = rev;
	let start = Instant::now();

	app.engine.apply_update(update);
	app.advance(Duration::from_millis(16))?;
	let elapsed = start.elapsed();

	check(app)?;
	Ok(elapsed)
}

/// 一つのアプリについて、起動、状態の更新、CSSとTSXの差し替えを測る。
fn measure(name: &str, source: &str, css: &str, button: &str, edit: (&str, &str)) -> Result<()> {
	let update = compile(source, css)?;
	let mut mounts = Vec::new();

	for index in 0..WARMUP + SAMPLES {
		let start = Instant::now();
		let app = mount(&update)?;
		let elapsed = start.elapsed();

		drop(app);

		if index >= WARMUP {
			mounts.push(ms(elapsed));
		}
	}

	report(name, "mount", mounts);

	let mut app = mount(&update)?;
	let (mut events, mut draws) = (Vec::new(), Vec::new());

	for index in 0..WARMUP + SAMPLES {
		let (handled, drawn) = press(&mut app, button)?;

		if index >= WARMUP {
			events.push(ms(handled));
			draws.push(ms(drawn));
		}
	}

	report(name, "state-event", events);
	report(name, "state-draw", draws);

	let changed_css = css
		.replace("#111111", "#222222")
		.replace("#2563eb", "#047857");
	let changed_source = source.replace(edit.0, edit.1);

	assert_ne!(changed_css, css, "{name}: CSSが変わっていません");
	assert_ne!(changed_source, source, "{name}: TSXが変わっていません");
	// 開発サーバーと同じく、CSSの更新には変更したスタイルだけを含める。
	let styles = |css: &str| {
		let full = compile(source, css)?;

		Ok::<_, Box<dyn std::error::Error>>(Update {
			entry: full.entry,
			styles: full.styles,
			..Update::default()
		})
	};
	let css_versions = [styles(css)?, styles(&changed_css)?];
	let tsx_versions = [update.clone(), compile(&changed_source, css)?];
	let mut rev = 1;

	for (label, versions) in [("css-apply", css_versions), ("tsx-apply", tsx_versions)] {
		let mut times = Vec::new();

		for index in 0..WARMUP + SAMPLES {
			rev += 1;
			let elapsed = apply(&mut app, versions[(index + 1) % 2].clone(), rev)?;

			if index >= WARMUP {
				times.push(ms(elapsed));
			}
		}

		report(name, label, times);
	}

	Ok(())
}

/// 一覧を指の代わりにホイールで送り、1枚ごとの描画時間を測る。
fn scroll(name: &str, source: &str, css: &str) -> Result<()> {
	let mut app = mount(&compile(source, css)?)?;
	let mut times = Vec::new();

	for index in 0..WARMUP + SAMPLES {
		let start = Instant::now();

		app.engine.handle(Event::Wheel(WheelEvent {
			x: WIDTH / 2.0,
			y: HEIGHT / 2.0,
			delta_x: 0.0,
			delta_y: 24.0,
		}));
		app.advance(Duration::from_millis(16))?;
		let elapsed = start.elapsed();

		check(&mut app)?;

		if index >= WARMUP {
			times.push(ms(elapsed));
		}
	}

	report(name, "scroll-frame", times);
	Ok(())
}

/// 回転し続ける画面の1枚ごとの時間を測る。
fn animation() -> Result<()> {
	let mut app = mount(&compile(SPINNER, SPINNER_CSS)?)?;
	let mut times = Vec::new();

	for index in 0..WARMUP + SAMPLES {
		let start = Instant::now();

		app.advance(Duration::from_millis(16))?;
		let elapsed = start.elapsed();

		if index >= WARMUP {
			times.push(ms(elapsed));
		}
	}

	report("spinner", "animation-frame", times);
	Ok(())
}

/// すべての時間を測る。
fn timings() -> Result<()> {
	measure(
		"counter",
		COUNTER,
		COUNTER_CSS,
		"＋",
		("My first Ruvo app", "カウンター"),
	)?;

	for count in [1000, 10_000] {
		let source = LIST.replace("COUNT", &count.to_string());
		let name = format!("list-{count}");

		measure(&name, &source, LIST_CSS, "増やす", ("項目 ", "番号 "))?;
		scroll(&name, &source, LIST_CSS)?;
	}

	animation()
}

/// 引数で測る内容を選ぶ。
fn main() -> Result<()> {
	// ホストは保存先があると毎回 PNG を書くので、その時間を測定に混ぜない。
	if std::env::var_os("RUVO_HEADLESS_OUT").is_some() {
		return Err("RUVO_HEADLESS_OUT を外して実行してください".into());
	}

	let arguments: Vec<String> = std::env::args().skip(1).collect();
	let words: Vec<&str> = arguments.iter().map(String::as_str).collect();

	match words.as_slice() {
		[] => timings(),
		["cold", path] => {
			let message = ServerMessage::Update(compile(COUNTER, COUNTER_CSS)?);

			Ok(fs::write(path, serde_json::to_string(&message)?)?)
		}
		["soak"] => memory::soak(10_000),
		["soak", total] => memory::soak(total.parse()?),
		["remount", mode, total] => memory::remount(mode, total.parse()?),
		_ => Err("引数は cold <保存先>、soak [回数]、remount <plain|virtual> <回数> です".into()),
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 偶数件と奇数件の中央値と、p95の順位を確かめる。
	#[test]
	fn summarizes() {
		let even = summarize(vec![4.0, 1.0, 3.0, 2.0]);

		assert_eq!((even.median, even.p95, even.mean), (2.5, 4.0, 2.5));
		assert_eq!((even.min, even.max), (1.0, 4.0));
		let many = summarize((1..=30).map(f64::from).collect());

		assert_eq!((many.median, many.p95), (15.5, 29.0));
	}

	/// 測定に使う画面がすべて読み込め、ボタンとCSSの差し替えが動く。
	#[test]
	fn measured_screens_work() {
		let list = LIST.replace("COUNT", "20");

		for (source, css, button) in [
			(COUNTER, COUNTER_CSS, "＋"),
			(list.as_str(), LIST_CSS, "増やす"),
			(CHURN, "", "増やす"),
		] {
			let mut app = mount(&compile(source, css).unwrap()).unwrap();

			press(&mut app, button).unwrap_or_else(|error| panic!("{button} {source}: {error}"));
		}

		mount(&compile(SPINNER, SPINNER_CSS).unwrap()).unwrap();
	}
}
