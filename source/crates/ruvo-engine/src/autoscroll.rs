//! 文字の選択を端までドラッグしたときに、自動でスクロールする速さを決める。

use ruvo_platform::{Point, Rect};

/// 端からこの距離より近づくと動き始める。ウィンドウの外へ出られない指でも使えるように内側に取る。
const EDGE: f32 = 24.0;
/// 近づいた1ピクセルごとに増える速さ(1ミリ秒あたりのピクセル数)。
const GAIN: f32 = 0.01;
/// 最も速いときの速さ。
const MAX_SPEED: f32 = 1.2;

/// `area` の端に近い点から、縦と横の速さを求める。端から離れていれば0になる。
pub fn speed(area: Rect, point: Point) -> Point {
	Point {
		x: axis(area.x, area.right(), point.x),
		y: axis(area.y, area.bottom(), point.y),
	}
}

/// 1つの向きの速さを返す。小さい枠では、真ん中に動かない所を残す。
fn axis(start: f32, end: f32, at: f32) -> f32 {
	let edge = EDGE.min((end - start).max(0.0) / 4.0);
	let before = (start + edge - at).max(0.0);
	let after = (at - (end - edge)).max(0.0);

	((after - before) * GAIN).clamp(-MAX_SPEED, MAX_SPEED)
}
