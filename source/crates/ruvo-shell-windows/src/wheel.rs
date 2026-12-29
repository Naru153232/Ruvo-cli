//! ホイールの移動量をピクセルに直す。

/// 1行分のピクセル数。標準の3行で、ブラウザと同じ 100 ピクセルになる。
const LINE: f32 = 100.0 / 3.0;

/// ホイールを1目盛り動かしたときに届く値。
const NOTCH: f32 = 120.0;

/// 「1画面ずつスクロールする」の設定を表す値。
const PAGE: u32 = u32::MAX;

/// OS から届いた値を、ピクセル数にする。符号は変えない。
///
/// `lines` は1目盛りで動かす行数の設定、`page` は1画面分の長さ。
pub fn pixels(delta: i16, lines: u32, page: f32) -> f32 {
	let notches = f32::from(delta) / NOTCH;

	if lines == PAGE {
		return notches * page;
	}

	notches * lines as f32 * LINE
}
