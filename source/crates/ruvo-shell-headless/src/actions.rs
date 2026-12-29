//! 画面サイズ、位置、表示テキストに基づいた自動テスト操作。

use ruvo_platform::msg;
use ruvo_platform::{Point, Role, Viewport};

use crate::{Result, app::App};

/// テスト設定の誤りで巨大な描画領域を作らないよう物理ピクセル数まで検査する。
pub(super) fn viewport(size: &str, scale: &str) -> Result<Viewport> {
	let (width, height) = size.split_once('x').ok_or(msg!("headless.size_form"))?;
	let width: f32 = width.parse()?;
	let height: f32 = height.parse()?;
	let scale: f32 = scale.parse()?;

	if !(1.0..=8192.0).contains(&width)
		|| !(1.0..=8192.0).contains(&height)
		|| !(0.1..=8.0).contains(&scale)
		|| (width * scale).ceil() * (height * scale).ceil() > 16_777_216.0
	{
		return Err(msg!("headless.size_range").into());
	}

	Ok(Viewport::new(width, height, scale))
}

/// 同名の操作先があるときは任意のボタンを選ばず、テストを失敗させる。
fn press(app: &mut App, label: &str) -> Result<()> {
	let mut matches = app.engine.semantics().into_iter().filter(|node| {
		matches!(node.role, Role::Button | Role::Tab | Role::TreeItem) && node.label == label
	});
	let button = matches
		.next()
		.ok_or_else(|| msg!("headless.no_button", label))?;

	if matches.next().is_some() {
		return Err(msg!("headless.many_buttons", label).into());
	}

	if !app.engine.accessibility_activate(button.id) {
		return Err(msg!("headless.disabled", label).into());
	}

	Ok(())
}

/// `x1,y1,x2,y2` を2つの点にする。
fn segment(value: &str) -> Result<(Point, Point)> {
	let numbers = value
		.split(',')
		.map(str::parse)
		.collect::<std::result::Result<Vec<f32>, _>>()?;
	let [x1, y1, x2, y2] = numbers[..] else {
		return Err(msg!("headless.drag").into());
	};

	if !numbers.iter().all(|number| number.is_finite()) {
		return Err(msg!("headless.coordinate").into());
	}

	Ok((Point { x: x1, y: y1 }, Point { x: x2, y: y2 }))
}

/// 順に操作し、各操作後の描画が終了してから次へ進む。
pub(super) fn execute(app: &mut App, arguments: &[String]) -> Result<()> {
	for pair in arguments.chunks(2) {
		let [flag, value] = pair else {
			return Err(msg!("headless.no_value", pair[0]).into());
		};

		match flag.as_str() {
			"--tap" => {
				let (x, y) = value.split_once(',').ok_or(msg!("headless.tap"))?;
				let point = Point {
					x: x.parse()?,
					y: y.parse()?,
				};

				if !point.x.is_finite() || !point.y.is_finite() {
					return Err(msg!("headless.coordinate").into());
				}

				app.tap(point);
			}
			"--drag" => {
				let (from, to) = segment(value)?;

				app.drag(from, to)?;
			}
			"--press" => press(app, value)?,
			"--expect-selected" => {
				let selected = app.engine.selected_text().unwrap_or_default();

				if selected != *value {
					return Err(msg!("headless.selected", selected).into());
				}
			}
			"--expect" => {
				if !app
					.engine
					.semantics()
					.iter()
					.any(|node| node.label == *value)
				{
					return Err(msg!("headless.expected", value).into());
				}
			}
			_ => return Err(msg!("headless.argument", flag).into()),
		}

		app.finish_motion()?;
	}

	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 負数や無限大、極端な倍率は描画前に検出する。
	#[test]
	fn restrict_viewport() {
		assert!(viewport("390x844", "3").is_ok());

		for (size, scale) in [
			("0x1", "1"),
			("8192x8192", "2"),
			("1x1", "NaN"),
			("infx8", "1"),
		] {
			assert!(viewport(size, scale).is_err());
		}
	}
}
