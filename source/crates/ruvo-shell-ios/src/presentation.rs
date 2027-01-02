//! iOS のシートと、同じ描画面を使う全画面・中央・左右の表示の指定を読む。

use ruvo_platform::{Control, ControlKind, Overlay, OverlayContent, Rect};

/// SDK に知らせる `sheet` の追加の表示。指定がないときは従来の下から出すシート。
pub const OPTIONS: &[&str] = &["modal", "dialog", "drawer", "drawer-right"];

/// SDK が面に付けた印の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
	Sheet,
	Modal,
	Dialog,
	Left,
	Right,
}

/// 奥から手前の順で表示指示を取り出す。背面に隠れた親の印も残す。
pub fn take_all<T>(list: &mut Vec<(Overlay, T)>) -> Vec<Overlay> {
	list.extract_if(.., |(overlay, _)| {
		matches!(&overlay.content, OverlayContent::Control(c) if c.kind == ControlKind::Sheet)
	})
	.map(|(overlay, _)| overlay)
	.collect()
}

/// 開いている面のうち最前面のものを優先する。退場中の印も含め、印自体は部品にしない。
/// 動画のレイヤーを含む他の部品は、順番を変えずに一覧に残す。
pub fn take<T>(list: &mut Vec<(Overlay, T)>) -> Option<Overlay> {
	let mut panels = take_all(list);
	let index = foremost(&panels)?;
	Some(panels.swap_remove(index))
}

/// 退場中の面より開いている面、背後の面より見える面を優先する。
pub fn foremost(panels: &[Overlay]) -> Option<usize> {
	panels
		.iter()
		.enumerate()
		.max_by_key(|(_, panel)| {
			let open = matches!(&panel.content, OverlayContent::Control(c) if c.text != "closing");
			(open, panel.visible)
		})
		.map(|(index, _)| index)
}

/// 止まる高さを読む。中身の高さが分かる前の 0 があるときは空にする。
pub fn heights(control: &Control) -> Vec<f64> {
	let list: Vec<f64> = (control.items.iter())
		.filter_map(|item| item.parse::<f64>().ok())
		.filter(|height| height.is_finite() && *height > 0.0)
		.collect();

	if list.len() == control.items.len() {
		list
	} else {
		Vec::new()
	}
}

/// 開ける状態なら、表示の種類と最初の高さの番号を返す。シート以外は印が面全体の位置を伝える。
pub fn opening(control: &Control, frame: Rect) -> Option<(Kind, usize)> {
	if control.text == "closing" {
		return None;
	}

	let kind = match control.variant.as_str() {
		"" => {
			let last = heights(control).len().checked_sub(1)?;
			let index = control.value.unwrap_or(0.0).max(0.0) as usize;

			return Some((Kind::Sheet, index.min(last)));
		}
		"modal" => Kind::Modal,
		"dialog" => Kind::Dialog,
		"drawer" => Kind::Left,
		"drawer-right" => Kind::Right,
		_ => return None,
	};
	let ready = frame.width > 0.0
		&& frame.height > 0.0
		&& [frame.x, frame.y, frame.width, frame.height]
			.into_iter()
			.all(f32::is_finite);

	ready.then_some((kind, 0))
}

/// シートを引くかを決める指の向き。速さが 0 なら移動量を使い、どちらも 0 なら `None`。
///
/// UIKit の認識器が、指が動いていても速さ 0 で尋ねる場合に備える。
pub fn sheet_motion(velocity: (f64, f64), moved: (f64, f64)) -> Option<(f64, f64)> {
	[velocity, moved]
		.into_iter()
		.find(|(x, y)| *x != 0.0 || *y != 0.0)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 開く面と閉じる面の順番にかかわらず、新しい面を選ぶ。他の部品を消さない。
	#[test]
	fn a_closing_marker_never_obscures_the_next_one() {
		let frame = Rect::new(0.0, 40.0, 200.0, 214.0);
		let make = |node, kind, text: &str| {
			let mut control = Control::new(kind);

			control.text = text.into();

			Overlay {
				node,
				content: OverlayContent::Control(control),
				frame,
				clip: frame,
				visible: true,
				blocked: false,
				lifted: false,
			}
		};
		let open = make(1, ControlKind::Sheet, "0");
		let closed = make(2, ControlKind::Sheet, "closing");
		let other = make(3, ControlKind::Button, "確定");
		let front = make(4, ControlKind::Sheet, "1");

		for (a, b) in [(&closed, &open), (&open, &closed), (&open, &front)] {
			let mut list = vec![(a.clone(), 0), (other.clone(), 1), (b.clone(), 2)];
			let expected = if b == &closed { a } else { b };

			assert_eq!(take(&mut list).as_ref(), Some(expected));
			assert_eq!(list, [(other.clone(), 1)]);
		}
	}

	/// 従来のシートは左上の小さな印と高さの一覧で開く。高さの番号は元の並びのまま。
	#[test]
	fn detents_are_independent_of_marker_size() {
		let mut control = Control::new(ControlKind::Sheet);
		let frame = Rect::new(0.0, 400.0, 1.0, 1.0);

		control.items = vec!["400".into(), "0".into()];
		assert_eq!(opening(&control, frame), None);
		control.items[1] = "229.5".into();
		control.value = Some(7.0);
		assert_eq!(opening(&control, frame), Some((Kind::Sheet, 1)));
		assert_eq!(heights(&control), [400.0, 229.5]);
		control.items[1] = "inf".into();
		assert_eq!(opening(&control, frame), None);
	}

	/// 追加の表示は高さの一覧を使わない。配置前と退場中、未知の指定では開かない。
	#[test]
	fn all_panels_wait_for_their_bounds() {
		let mut control = Control::new(ControlKind::Sheet);
		let frame = Rect::new(50.0, 320.0, 290.0, 160.0);

		for (name, kind) in OPTIONS
			.iter()
			.zip([Kind::Modal, Kind::Dialog, Kind::Left, Kind::Right])
		{
			control.variant = (*name).to_owned();
			control.text = "0".into();
			assert_eq!(opening(&control, Rect::default()), None);
			assert_eq!(opening(&control, frame), Some((kind, 0)));
			control.text = "closing".into();
			assert_eq!(opening(&control, frame), None);
		}

		control.variant = "unknown".into();
		control.text = "1".into();
		assert_eq!(opening(&control, frame), None);
	}

	/// 速さ 0 で尋ねられても、移動量から向きを決める。
	#[test]
	fn sheet_motion_falls_back_to_movement() {
		assert_eq!(sheet_motion((0.0, 500.0), (0.0, 10.0)), Some((0.0, 500.0)));
		assert_eq!(sheet_motion((0.0, 0.0), (0.0, 10.0)), Some((0.0, 10.0)));
		assert_eq!(sheet_motion((0.0, 0.0), (0.0, 0.0)), None);
	}
}
