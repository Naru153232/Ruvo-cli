//! SDK が送る警告、操作の一覧、メニューの依頼を読み、利用者の答えをアプリに伝える。

use ruvo_platform::{
	DialogAnswer, DialogButton, DialogInput, DialogKind, DialogMoment, DialogRequest, DialogRole,
	JsEngine, Platform, PopoverSpec, TextSystem, WheelColumn, parse_date, parse_month, parse_time,
};
use ruvo_protocol::{EngineMessage, msg};
use serde_json::{Value, json};

use crate::Engine;

/// ボタンの数と、1つの文字列の大きさの上限。
pub(super) const MAX_BUTTONS: usize = 256;
pub(super) const MAX_TEXT: usize = 16 * 1024;

/// 開発時のエラーの警告に使う番号。SDK の番号は小さい値から数えるので重ならない。
pub(super) const DIAGNOSTIC_ID: u32 = u32::MAX;
/// 警告に出すエラーの文字数の上限。全文はターミナルに出る。
const MAX_DIAGNOSTIC: usize = 4000;

/// すべての値が正しい依頼だけを受け付ける。1つでも形が違えば `None`。
pub(super) fn parse(id: u32, value: &Value) -> Option<DialogRequest> {
	let buttons = value.get("buttons")?.as_array()?;

	if buttons.len() > MAX_BUTTONS {
		return None;
	}

	let kind = match value.get("kind")?.as_str()? {
		"alert" => DialogKind::Alert,
		"sheet" => DialogKind::Sheet,
		"menu" => DialogKind::Menu,
		"popover" => DialogKind::Popover,
		"date" => DialogKind::Date,
		"time" => DialogKind::Time,
		"month" => DialogKind::Month,
		"color" => DialogKind::Color,
		_ => return None,
	};

	if buttons.is_empty() != (kind == DialogKind::Popover) {
		return None;
	}

	let popover = if kind == DialogKind::Popover {
		let anchor = value.get("anchor")?;
		if side(anchor.get(2)?)? <= 0.0 || side(anchor.get(3)?)? <= 0.0 {
			return None;
		}
		Some(parse_popover(value.get("popover")?)?)
	} else {
		None
	};

	Some(DialogRequest {
		popover,
		id,
		kind,
		title: text(value, "title")?,
		message: text(value, "message")?,
		buttons: buttons.iter().map(button).collect::<Option<_>>()?,
		cancelable: flag(value, "cancelable"),
		input: match value.get("input") {
			None | Some(Value::Null) => None,
			Some(input) => Some(DialogInput {
				value: text(input, "value")?,
				placeholder: text(input, "placeholder")?,
				secure: flag(input, "secure"),
			}),
		},
		at: match value.get("at") {
			None | Some(Value::Null) => None,
			Some(at) => Some([side(at.get(0)?)?, side(at.get(1)?)?]),
		},
		anchor: match value.get("anchor") {
			None | Some(Value::Null) => None,
			Some(rect) => Some([
				side(rect.get(0)?)?,
				side(rect.get(1)?)?,
				side(rect.get(2)?)?,
				side(rect.get(3)?)?,
			]),
		},
		moment: match kind {
			DialogKind::Date => moment(value.get("moment")?, parse_date)?,
			DialogKind::Time => moment(value.get("moment")?, parse_time)?,
			DialogKind::Month => moment(value.get("moment")?, parse_month)?,
			_ => DialogMoment::default(),
		},
	})
}

/// 数値の範囲を検証し、行ごとの文字列は作らずに渡す。
fn parse_popover(spec: &Value) -> Option<PopoverSpec> {
	let columns = spec.get("columns")?.as_array()?;
	let placement = text(spec, "placement")?;
	let width = u16::try_from(spec.get("width")?.as_u64()?).ok()?;
	let padding = u16::try_from(spec.get("padding")?.as_u64()?).ok()?;
	let row_height = u16::try_from(spec.get("rowHeight")?.as_u64()?).ok()?;
	if !(1..=8).contains(&columns.len())
		|| !matches!(placement.as_str(), "" | "top" | "bottom" | "left" | "right")
		|| !(80..=1024).contains(&width)
		|| padding > 64
		|| width <= 2 * padding
		|| !(20..=100).contains(&row_height)
	{
		return None;
	}
	Some(PopoverSpec {
		placement,
		arrow: spec.get("arrow")?.as_bool()?,
		width,
		padding,
		row_height,
		columns: columns.iter().map(wheel_column).collect::<Option<_>>()?,
	})
}

/// 1 列の行数と表示文字に上限を設ける。
fn wheel_column(column: &Value) -> Option<WheelColumn> {
	let integer = |name: &str| i32::try_from(column.get(name)?.as_i64()?).ok();
	let min = integer("min")?;
	let max = integer("max")?;
	let value = integer("value")?;
	let prefix = text(column, "prefix")?;
	let suffix = text(column, "suffix")?;
	if !(min..=max).contains(&value)
		|| max.abs_diff(min) >= 10_000
		|| prefix.len() > 128
		|| suffix.len() > 128
	{
		return None;
	}
	Some(WheelColumn {
		min,
		max,
		value,
		prefix,
		suffix,
	})
}

/// 日付か時刻の値と範囲を読む。範囲の外の値は、近い端に直す。
fn moment(value: &Value, parse: fn(&str) -> Option<i64>) -> Option<DialogMoment> {
	let limit = |name: &str| match value.get(name) {
		None | Some(Value::Null) => Some(None),
		Some(limit) => parse(limit.as_str()?).map(Some),
	};
	let (min, max) = (limit("min")?, limit("max")?);
	let step = value.get("step").and_then(Value::as_u64).unwrap_or(1);

	if min.zip(max).is_some_and(|(min, max)| min > max) {
		return None;
	}

	Some(DialogMoment {
		value: parse(value.get("value")?.as_str()?)?
			.max(min.unwrap_or(i64::MIN))
			.min(max.unwrap_or(i64::MAX)),
		min,
		max,
		// OS の選択画面は、60 を割り切る刻みだけを受け付ける。
		step: u8::try_from(step)
			.ok()
			.filter(|step| (1..=30).contains(step) && 60 % step == 0)?,
	})
}

/// ボタン1つ分を読む。
pub(crate) fn button(value: &Value) -> Option<DialogButton> {
	Some(DialogButton {
		label: text(value, "label")?,
		role: match value.get("role").and_then(Value::as_str) {
			Some("cancel") => DialogRole::Cancel,
			Some("destructive") => DialogRole::Destructive,
			_ if flag(value, "destructive") => DialogRole::Destructive,
			_ => DialogRole::Normal,
		},
		disabled: flag(value, "disabled"),
		checked: flag(value, "checked"),
		icon: text(value, "icon").unwrap_or_default(),
		separator_before: flag(value, "separatorBefore"),
	})
}

/// 省略できる文字列を読む。長すぎるものと、文字列でないものは受け付けない。
fn text(value: &Value, name: &str) -> Option<String> {
	match value.get(name) {
		None | Some(Value::Null) => Some(String::new()),
		Some(Value::String(text)) if text.len() <= MAX_TEXT => Some(text.clone()),
		Some(_) => None,
	}
}

/// 省略できる真偽値を読む。
fn flag(value: &Value, name: &str) -> bool {
	value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// 位置の片方を読む。
fn side(value: &Value) -> Option<f32> {
	let side = value.as_f64()? as f32;

	side.is_finite().then_some(side)
}

impl<P: Platform, J: JsEngine, T: TextSystem> Engine<P, J, T> {
	/// 警告、操作の一覧、メニューを利用者が閉じたことを伝える。ボタンの押下と同じく扱う。
	pub fn answer_dialog(&mut self, id: u32, answer: DialogAnswer) {
		if id == DIAGNOSTIC_ID {
			// ボタンは「コピー」「再読み込み」「閉じる」の順。
			// 閉じた内容は覚えておき、同じエラーは出し直さない。
			match answer.button {
				Some(0) => {
					// OS の警告はボタンを押すと閉じるので、全文を写してから出し直す。
					if let Some(message) = self.diagnostic.take() {
						self.platform.write_clipboard(&message);
						self.show_diagnostic(Some(message));
					}
				}
				Some(1) => {
					self.diagnostic = None;
					self.platform.send(EngineMessage::Reload);
				}
				_ => {}
			}

			return;
		}

		self.dialog_answered(id);
		self.emit(
			0,
			"dialog",
			json!({ "id": id, "button": answer.button, "text": answer.text }),
		);
		self.settle();
	}

	/// ホストがたまった依頼を取り出す前に呼ぶ。エラーを OS の警告で出せる端末では、
	/// ここで警告を開閉し、ホストには自分の表示を消すよう返す。出せなければそのまま返す。
	pub fn present_diagnostic(
		&mut self,
		update: Option<Result<(), String>>,
	) -> Option<Result<(), String>> {
		if !self.platform.dialog_support().alert {
			return update;
		}

		update.map(|result| {
			self.show_diagnostic(result.err());
			Ok(())
		})
	}

	/// 「コピー」「再読み込み」「閉じる」のある警告でエラーを出す。`None` なら閉じる。
	fn show_diagnostic(&mut self, message: Option<String>) {
		if self.diagnostic == message {
			return;
		}

		if self.diagnostic.is_some() {
			self.platform.close_dialog(DIAGNOSTIC_ID);
		}

		self.diagnostic.clone_from(&message);
		let Some(message) = message else {
			return;
		};
		let button = |label: &str, role| DialogButton {
			label: label.to_owned(),
			role,
			disabled: false,
			checked: false,
			icon: String::new(),
			separator_before: false,
		};

		self.platform.open_dialog(DialogRequest {
			id: DIAGNOSTIC_ID,
			kind: DialogKind::Alert,
			title: msg!("diagnostic.title").to_owned(),
			message: message.chars().take(MAX_DIAGNOSTIC).collect(),
			buttons: vec![
				button(msg!("diagnostic.copy"), DialogRole::Normal),
				button(msg!("diagnostic.reload"), DialogRole::Normal),
				button(msg!("diagnostic.dismiss"), DialogRole::Cancel),
			],
			cancelable: true,
			input: None,
			at: None,
			anchor: None,
			popover: None,
			moment: DialogMoment::default(),
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 起点と範囲を検査し、行数に比例するデータを要求しない。
	#[test]
	fn reads_popover_ranges() {
		let mut input = json!({
			"kind":"popover", "buttons":[], "anchor":[4, 5, 60, 30],
			"popover":{"width":280, "padding":12, "rowHeight":40, "arrow":true, "placement":"bottom",
				"columns":[{"min":-5,"max":9994,"value":4,"suffix":"本"},{"min":0,"max":2,"value":2}]}
		});
		let spec = parse(7, &input).unwrap().popover.unwrap();
		assert_eq!(spec.columns.len(), 2);
		assert_eq!(spec.columns[0].suffix, "本");
		for (path, invalid) in [
			("/popover/columns/0/max", json!(9995)),
			("/popover/columns/0/min", json!(-2147483648_i64)),
			("/popover/columns/1/value", json!(3)),
			("/popover/columns/1/value", json!(1.5)),
			("/popover/columns", json!([])),
			(
				"/popover/columns",
				json!(vec![input["popover"]["columns"][0].clone(); 9]),
			),
			("/popover/padding", json!(65)),
			("/popover/placement", json!("diagonal")),
			("/anchor/2", json!(0)),
			("/anchor", Value::Null),
		] {
			let old = std::mem::replace(input.pointer_mut(path).unwrap(), invalid);
			assert!(parse(7, &input).is_none(), "{path}");
			*input.pointer_mut(path).unwrap() = old;
		}
	}

	/// 省略した値は標準に、役割と位置は型に直す。
	#[test]
	fn reads_a_request() {
		let request = parse(
			3,
			&json!({
				"kind": "menu", "at": [10, 20], "cancelable": true,
				"buttons": [{ "label": "消す", "role": "destructive" }, { "label": "写す", "checked": true }],
			}),
		)
		.expect("正しい依頼");

		assert_eq!(request.kind, DialogKind::Menu);
		assert_eq!(request.at, Some([10.0, 20.0]));
		assert_eq!(request.buttons[0].role, DialogRole::Destructive);
		assert!(request.buttons[1].checked && request.title.is_empty());
	}

	/// 日付は範囲に収め、暦にない日と逆の範囲、割り切れない刻みは受け付けない。
	#[test]
	fn reads_moments() {
		let read = |kind: &str, moment: Value| {
			let value = json!({ "kind": kind, "buttons": [{ "label": "OK" }], "moment": moment });

			parse(1, &value).map(|request| request.moment)
		};
		let day = |text| parse_date(text).expect("暦にある日");
		let found = read(
			"date",
			json!({ "value": "2026-01-01", "min": "2026-03-01" }),
		);

		assert_eq!(found.map(|found| found.value), Some(day("2026-03-01")));
		assert_eq!(
			read("time", json!({ "value": "09:30", "step": 15 })),
			Some(DialogMoment {
				value: 34_200,
				min: None,
				max: None,
				step: 15
			})
		);
		assert_eq!(read("date", json!({ "value": "2026-02-30" })), None);
		assert_eq!(
			read(
				"date",
				json!({ "value": "2026-01-01", "min": "2026-02-01", "max": "2026-01-01" })
			),
			None
		);
		assert_eq!(read("time", json!({ "value": "09:30", "step": 7 })), None);
	}

	/// ボタンのない依頼と、形の違う依頼は受け付けない。
	#[test]
	fn rejects_broken_requests() {
		assert!(parse(1, &json!({ "kind": "alert", "buttons": [] })).is_none());
		assert!(parse(1, &json!({ "kind": "x", "buttons": [{ "label": "a" }] })).is_none());
		assert!(parse(1, &json!({ "kind": "alert", "buttons": [{ "label": 1 }] })).is_none());
	}
}
