//! JS の変更を分けて受け取り、順序と件数を保つことを確認する。

use super::*;
use ruvo_js_quickjs::QuickJsEngine;

/// 変更が複数回に分かれても、ログとタイマーを受け取り、次の変更と混ぜない。
fn check_batches(mut js: impl JsEngine) {
	start(&mut js).unwrap();
	js.eval(
		"list.js",
		r#"
		const ops = Array.from({length: 10000}, (_, i) => ["text", i + 1, "項目 " + i]);
		__ruvo.commit(ops);
		console.log("一覧");
		setTimeout(() => {}, 1000);
		requestAnimationFrame(() => {});
		const drainOps = __ruvoHost.drainOps;
		let calls = 0;
		__ruvoHost.drainOps = () => {
			if (++calls === 1) {
				ops.at(-1)[2] = "変更";
				__ruvo.commit([["text", 10001, "次"]]);
			}
			return drainOps();
		};
		"#,
	)
	.unwrap();
	let scripts = Scripts::default();
	let (output, errors) = scripts.drain(&mut js).unwrap();

	assert!(errors.is_empty());
	assert!(output.frame && output.wake.is_some());
	assert_eq!(output.logs.len(), 1);
	assert_eq!(output.logs[0].1, "一覧");
	assert_eq!(output.ops.len(), 10000);

	for (i, op) in output.ops.iter().enumerate() {
		assert_eq!(
			op,
			&[
				Value::from("text"),
				(i + 1).into(),
				format!("項目 {i}").into()
			]
		);
	}

	let (next, errors) = scripts.drain(&mut js).unwrap();

	assert!(errors.is_empty() && next.logs.is_empty());
	assert_eq!(next.ops.len(), 1);
	assert_eq!(next.ops[0][2], "次");
	assert!(scripts.drain(&mut js).unwrap().0.ops.is_empty());
}

/// QuickJS で大量の操作を読み取る。
#[test]
fn batches_in_quickjs() {
	check_batches(QuickJsEngine::new().unwrap());
}

/// JavaScriptCore でも同じ操作を読み取る。
#[cfg(target_vendor = "apple")]
#[test]
fn batches_in_jsc() {
	check_batches(ruvo_js_jsc::JscEngine::new().unwrap());
}

/// 分割を指定しない呼び出しには、従来通り全件を一度に返す。
#[test]
fn legacy_drain_returns_all_ops() {
	let mut js = QuickJsEngine::new().unwrap();

	start(&mut js).unwrap();
	js.eval(
		"list.js",
		r#"__ruvo.commit(Array(10000).fill(["text", 1, "項目"]));"#,
	)
	.unwrap();
	let result: Output = serde_json::from_str(&js.call("drain", "").unwrap()).unwrap();

	assert_eq!(result.ops.len(), 10000);
	assert_eq!(result.remaining, 0);
}

/// 続きの件数が合わない場合は一部を返さず、次の読み取りに持ち越さない。
#[test]
fn rejects_incomplete_batches() {
	let mut js = QuickJsEngine::new().unwrap();

	start(&mut js).unwrap();
	js.eval(
		"list.js",
		r#"
		__ruvo.commit(Array(10000).fill(["text", 1, "項目"]));
		const drainOps = __ruvoHost.drainOps;
		__ruvoHost.drainOps = () => "[]";
		"#,
	)
	.unwrap();
	let scripts = Scripts::default();

	assert!(scripts.drain(&mut js).is_err());
	js.eval("recover.js", "__ruvoHost.drainOps = drainOps;")
		.unwrap();
	assert!(scripts.drain(&mut js).unwrap().0.ops.is_empty());
	assert_eq!(js.call("drainOps", "").unwrap(), "");
}

/// 作られない番号や同じ番号を余分に数えず、最初の削除までを見積もる。
#[test]
fn reserves_only_distinct_initial_nodes() {
	let ops: Vec<Vec<Value>> = serde_json::from_value(json!([
		[],
		["create"],
		["create", 0, "view"],
		["create", "1", "view"],
		["text", 2, null],
		["create", 1, "view"],
		["text", 1, "duplicate"],
		["text", 3, "項目"],
		["create", 2, "view"],
		["insert", 1, 3],
		["text", u64::MAX, "末尾"],
		["remove", 1],
		["create", 4, "view"]
	]))
	.unwrap();

	assert_eq!(initial_nodes(&ops), 3);
	assert_eq!(initial_nodes(&ops[12..]), 1);
	assert_eq!(initial_nodes(&ops[11..]), 0);
}
