//! 変更しない行と全行を書き換える場合を比較する。レイアウトや画面描画は計測に含めない。

use std::{fs, time::Instant};

use ruvo_compiler::Compiler;
use ruvo_js_quickjs::QuickJsEngine;
use ruvo_platform::JsEngine;
use serde_json::{Value, json};

const WARMUP: usize = 5;
const SAMPLES: usize = 30;
const APP: &str = r#"
	// キー入力ごとに同じ行の JSX を作り直し、末尾の数も一つ増やす。
	import { View, Text, onAppEvent, state } from "ruvo";
	const n = state(0);
	onAppEvent("keydown", () => n.value++);

	/** 行のキーと数を保ちながら、指定した部分だけテキストを変える。 */
	export default function App() {
		const rows = Array.from({ length: COUNT }, (_, i) =>
			<Text className="label" key={i}>{"項目 " + (i + OFFSET)}</Text>
		);
		rows.push(<Text className="value" key={COUNT}>{n.value}</Text>);
		return <View>{rows}</View>;
	}
"#;

/// 行を部品に分け、末尾の部品だけが変わる状態を読む画面。
const PARTS: &str = r#"
	// キー入力で変わる状態を読むのは Counter だけにする。
	import { View, Text, onAppEvent, state } from "ruvo";
	const n = state(0);
	onAppEvent("keydown", () => n.value++);

	/** 番号だけを受け取る行。 */
	function Row({ index }) {
		return <Text className="label">{"項目 " + index}</Text>;
	}

	/** 変わる値を表示する。 */
	function Counter() {
		return <Text className="value">{n.value}</Text>;
	}

	/** 行の後にカウンターを置く。 */
	export default function App() {
		return <View>
			{Array.from({ length: COUNT }, (_, i) => <Row key={i} index={i} />)}
			<Counter />
		</View>;
	}
"#;

/// 測定する画面の種類。
#[derive(Clone, Copy)]
enum Screen {
	/// 一つのコンポーネントが全行を作り直し、末尾だけを変える。
	Last,
	/// 一つのコンポーネントが全行の文字を変える。
	All,
	/// 行と末尾を別々のコンポーネントにする。
	Parts,
}

impl Screen {
	/// 結果に記録する名前。
	fn name(self) -> &'static str {
		match self {
			Self::Last => "last",
			Self::All => "all",
			Self::Parts => "parts",
		}
	}
}

/// 変換と圧縮の時間は除外し、配布用と同じ処理を各 JS エンジンに渡す。
fn bundle(count: usize, screen: Screen) -> String {
	let tmp = tempfile::tempdir().unwrap();
	let (app, offset) = match screen {
		Screen::Last => (APP, "0"),
		Screen::All => (APP, "n.value"),
		Screen::Parts => (PARTS, ""),
	};
	let source = app
		.replace("COUNT", &count.to_string())
		.replace("OFFSET", offset);

	fs::write(tmp.path().join("App.tsx"), source).unwrap();
	Compiler::new(tmp.path(), "App.tsx")
		.build_all()
		.unwrap()
		.bundle()
		.unwrap()
}

/// JS の結果を回収する。エラーが一件でもあれば記録しない。
fn output(js: &mut impl JsEngine) -> Value {
	let result: Value = serde_json::from_str(&js.call("drain", "").unwrap()).unwrap();

	assert_eq!(result["errors"], json!([]));
	result
}

/// イベントの受け取りから JS の更新が終わるまでの時間を測り、命令数と内容を照合する。
fn measure(name: &str, mut js: impl JsEngine, source: &str, count: usize, screen: Screen) {
	js.eval("application.js", source).unwrap();
	assert_eq!(js.call("start", "").unwrap(), "true");
	assert!(output(&mut js)["ops"].as_array().unwrap().len() > count);
	let expected = match screen {
		Screen::All => count + 1,
		Screen::Last | Screen::Parts => 1,
	};
	let mut samples = Vec::new();

	for index in 0..WARMUP + SAMPLES {
		let event = r#"{"now":0,"id":0,"type":"keydown","payload":{}}"#;
		let start = Instant::now();

		js.call("event", event).unwrap();
		let elapsed = start.elapsed().as_secs_f64() * 1000.0;
		let result = output(&mut js);
		let ops = result["ops"].as_array().unwrap();

		assert_eq!(ops.len(), expected);
		assert!(ops.iter().all(|op| op[0] == "setText"));
		assert_eq!(ops.last().unwrap()[2], (index + 1).to_string());

		if index >= WARMUP {
			samples.push(elapsed);
		}
	}

	samples.sort_by(f64::total_cmp);
	let median = (samples[SAMPLES / 2 - 1] + samples[SAMPLES / 2]) / 2.0;
	let p95 = samples[(SAMPLES * 95).div_ceil(100) - 1];

	println!(
		"{}",
		json!({
			"engine": name, "screen": screen.name(), "rows": count, "updates": expected, "samples": SAMPLES,
			"medianMs": median, "p95Ms": p95,
		})
	);
}

/// 同じ文字列を毎回新しいエンジンに読み込む。
fn main() {
	for (count, screen) in [
		(1000, Screen::Last),
		(1000, Screen::All),
		(1000, Screen::Parts),
		(10000, Screen::Last),
		(10000, Screen::Parts),
	] {
		let source = bundle(count, screen);

		measure(
			"QuickJS",
			QuickJsEngine::new().unwrap(),
			&source,
			count,
			screen,
		);
		#[cfg(target_vendor = "apple")]
		measure(
			"JavaScriptCore",
			ruvo_js_jsc::JscEngine::new().unwrap(),
			&source,
			count,
			screen,
		);
	}
}
