//! ブラウザ側の関数の宣言と、安全に呼ぶための包み。
//!
//! 追加のツールを必要としないよう、wasm-bindgen を使わずに数値と、線形メモリ上の
//! バイト列だけをやり取りする。並びは `web/wasm-host.js` と一致させること。

use std::cell::RefCell;

/// 線形メモリ上の配列を指す、先頭の番地と要素数。
macro_rules! slice {
	($value:expr) => {{
		let value = $value;
		(value.as_ptr(), value.len())
	}};
}

mod raw;

/// 角丸の四角形を表す、x、y、幅、高さ、4つの角の横と縦の半径。
pub type Shape = [f32; 12];

thread_local! {
	/// ブラウザ側の関数が返した文字列。`ruvo_set_result` が書き込む。
	static RESULT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// ブラウザ側が書き込むための領域を確保する。必ず [`take_string`] で受け取って解放する。
pub fn allocate(len: usize) -> *mut u8 {
	Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// [`allocate`] した領域を引き取り、文字列にする。
///
/// # Safety
/// `pointer` は同じ `len` で [`allocate`] が返したもので、まだ引き取られていないこと。
pub unsafe fn take_string(pointer: *mut u8, len: usize) -> String {
	let bytes = std::ptr::slice_from_raw_parts_mut(pointer, len);
	// SAFETY: 呼び出し条件により、この領域の所有者はここだけになる。
	let bytes = unsafe { Box::from_raw(bytes) };

	String::from_utf8(bytes.into_vec())
		.unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// ブラウザ側の関数の戻り値を置く。
pub fn set_result(value: String) {
	RESULT.set(value);
}

/// 直前の呼び出しの結果を取り出す。
fn take_result() -> String {
	RESULT.take()
}

// 以下の unsafe はすべて同じ条件で安全になる。
// 渡す番地は呼び出しの間だけ有効な借用から作り、ブラウザ側は戻る前に読み終えて保持しない。
// 配列の長さは型で固定するか、要素数を一緒に渡す。WebAssembly は1スレッドで動く。

/// ページを開いてからの時刻をミリ秒で返す。
pub fn now() -> f64 {
	// SAFETY: 引数がない。
	unsafe { raw::now() }
}

/// 次の画面更新で `ruvo_frame` を呼ぶよう頼む。
pub fn request_frame() {
	// SAFETY: 引数がない。
	unsafe { raw::request_frame() }
}

/// 指定したミリ秒の後に `ruvo_wake` を呼ぶよう頼む。負の値は取り消し。
pub fn wake_after(delay: f64) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::wake_after(delay) }
}

/// 開発サーバーへ送る。
#[cfg(not(feature = "packaged"))]
pub fn send(text: &str) {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::send(pointer, len) }
}

/// 表示内容が変わったときだけ、読み上げ一覧をブラウザへ渡す。
pub fn semantics(text: &str) {
	let (pointer, len) = slice!(text);

	// SAFETY: text は呼び出し中有効で、JS はこの範囲を同期的に文字列へコピーする。
	unsafe { raw::semantics(pointer, len) }
}

/// 行の範囲と、最後に全件を渡した位置からの差を伝える。
pub fn shift_semantics(rows: &std::ops::Range<usize>, count: usize, offset: f32) -> bool {
	// SAFETY: 数値だけを渡す。JS は要素を動かすだけで、Wasm に再入しない。
	unsafe { raw::shift_semantics(rows.start, rows.end, count, offset) != 0 }
}

/// スクロールが落ち着いてから `ruvo_semantics` を呼ぶよう頼む。
pub fn semantics_later() {
	// SAFETY: 引数がない。
	unsafe { raw::semantics_later() }
}

/// ブラウザのスクロールの枠と中身の位置を伝える。枠は x、y、幅、高さ。
pub fn native_layout(place: [f32; 4], height: f32, top: f32, margin: f32) {
	let [x, y, width, view] = place;

	// SAFETY: 数値だけを渡す。
	unsafe { raw::native_layout(x, y, width, view, height, top, margin) }
}

/// ブラウザのスクロールに任せるのをやめる。
pub fn native_end() {
	// SAFETY: 引数がない。
	unsafe { raw::native_end() }
}

/// 続く描画の命令の先を選ぶ。0は画面全体、1はブラウザのスクロールの中の面。
pub fn draw_target(target: u32) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::draw_target(target) }
}

/// コンソールに書く。`level` は0から順に debug、info、warn、error。
pub fn log(level: u32, text: &str) {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::log(level, pointer, len) }
}

/// 画面に診断を出す。空文字列なら消す。
pub fn diagnostic(text: &str) {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::diagnostic(pointer, len) }
}

/// CSS の名前でカーソルを変える。
pub fn set_cursor(name: &str) {
	let (pointer, len) = slice!(name);

	// SAFETY: 上記のとおり。
	unsafe { raw::set_cursor(pointer, len) }
}

/// クリップボードに書く。
pub fn write_clipboard(text: &str) {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::write_clipboard(pointer, len) }
}

/// 使える端末の機能をビット和で返す。
pub fn device_support() -> u32 {
	// SAFETY: 引数がない。
	unsafe { raw::device_support() }
}

/// 短く振動させ、ブラウザが受け付けたかを返す。
pub fn impact(style: u32) -> bool {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::impact(style) != 0 }
}

/// 画面の向きと、画面を消さない設定を変える。
pub fn set_screen(orientation: u32, keep_awake: bool) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::set_screen(orientation, keep_awake.into()) }
}

/// 入力欄の外の選択範囲を伝える。
///
/// `numbers` は、先頭と末尾それぞれの x、y、高さ。選択が終わったら空にする。
pub fn text_selection(numbers: &[f32]) {
	// SAFETY: 呼び出し中だけ借用し、JS は値を複製する。
	unsafe { raw::text_selection(numbers.as_ptr(), numbers.len()) }
}

/// 文字入力を始めるか、続いている入力の値と位置を更新する。
///
/// `numbers` は、選択の始まりと終わり、キャレットの x、y、幅、高さ、種類、隠すか、
/// 複数行か、確定キー、大文字化、自動修正、自動入力。
pub fn text_input_start(id: u64, text: &str, numbers: &[f32; 13]) {
	let (pointer, len) = slice!(text);

	// SAFETY: UI スレッドで同期中だけ借用する。JS は本文と配列を複製してから操作する。
	// 番号は上位と下位を別々に渡し、JS の Number で桁を失わないようにする。
	unsafe {
		raw::text_input_start(
			pointer,
			len,
			numbers.as_ptr(),
			numbers.len(),
			id as u32,
			(id >> 32) as u32,
		)
	}
}

/// 文字入力を終える。
pub fn text_input_stop() {
	// SAFETY: 引数がない。
	unsafe { raw::text_input_stop() }
}

/// 画像の読み込みを始める。
pub fn load_image(id: u64, source: &str) {
	let (pointer, len) = slice!(source);

	// SAFETY: 上記のとおり。番号は1から順に付くため、f64 で正確に表せる。
	unsafe { raw::load_image(id as f64, pointer, len) }
}

/// 画像ファイルの中身から読み込みを始める。
pub fn load_image_data(id: u64, data: &[u8], shared: bool) {
	let (pointer, len) = slice!(data);

	// SAFETY: 上記のとおり。
	unsafe { raw::load_image_data(id as f64, pointer, len, u32::from(shared)) }
}

/// 画像を手放す。
pub fn release_image(id: u64) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::release_image(id as f64) }
}

/// グローバルで評価する。失敗したら、エラーを表す文字列を返す。
#[cfg(not(feature = "packaged"))]
pub fn js_eval(name: &str, code: &str) -> Result<(), String> {
	let ((name, name_len), (code, code_len)) = (slice!(name), slice!(code));
	// SAFETY: 上記のとおり。
	let is_ok = unsafe { raw::js_eval(name, name_len, code, code_len) } != 0;
	let result = take_result();

	if is_ok { Ok(()) } else { Err(result) }
}

/// 共通の JS の関数を呼ぶ。失敗したら、エラーを表す文字列を返す。
pub fn js_call(function: &str, argument: &str) -> Result<String, String> {
	let ((name, name_len), (arg, arg_len)) = (slice!(function), slice!(argument));
	// SAFETY: 上記のとおり。
	let is_ok = unsafe { raw::js_call(name, name_len, arg, arg_len) } != 0;
	let result = take_result();

	if is_ok { Ok(result) } else { Err(result) }
}

/// CSS の font を登録し、番号を受け取る。
pub fn font_register(css: &str) -> u32 {
	let (pointer, len) = slice!(css);

	// SAFETY: 上記のとおり。
	unsafe { raw::font_register(pointer, len) }
}

/// フォントファイルを、1つの書体の名前で使えるようにする。ブラウザが読めなければ false を返す。
pub fn font_add(key: u32, family: &str, weight: &str, is_italic: bool, data: &[u8]) -> bool {
	let ((family, family_len), (weight, weight_len)) = (slice!(family), slice!(weight));
	let (data, len) = slice!(data);
	// SAFETY: 上記のとおり。
	let result = unsafe {
		raw::font_add(
			family,
			family_len,
			weight,
			weight_len,
			is_italic.into(),
			data,
			len,
			key,
		)
	};

	result != 0
}

/// `@font-face` の書体を登録する。`local` が空でなければ、端末の書体を使う。
pub fn font_face(
	key: u32,
	family: &str,
	weight: &str,
	is_italic: bool,
	range: &str,
	local: &str,
	data: &[u8],
) -> bool {
	let ((family, family_len), (weight, weight_len)) = (slice!(family), slice!(weight));
	let ((range, range_len), (local, local_len)) = (slice!(range), slice!(local));
	let (data, len) = slice!(data);
	// SAFETY: 画面スレッドで同期して呼ぶ。文字列とバイト列は呼び出しの間だけ読まれる。
	let result = unsafe {
		raw::font_face(
			key,
			family,
			family_len,
			weight,
			weight_len,
			is_italic.into(),
			range,
			range_len,
			local,
			local_len,
			data,
			len,
		)
	};

	result != 0
}

/// 素材の番号を伝え、そのファイルで登録した書体をすべて取り除く。
pub fn font_release(key: u32) {
	// SAFETY: 画面スレッドから番号だけを渡す。ブラウザが所有する書体の参照は受け取らない。
	unsafe { raw::font_release(key) }
}

/// フォントの指定を作り直すため、古い CSS の一覧を手放す。
pub fn font_reset() {
	// SAFETY: 画面スレッドで同期して呼ぶ。ブラウザとポインターをやり取りしない。
	unsafe { raw::font_reset() }
}

/// 文字列の幅を測る。
pub fn font_width(font: u32, letter_spacing: f32, text: &str) -> f32 {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::font_width(font, letter_spacing, pointer, len) }
}

/// 基線より上と下の長さを測る。
pub fn font_metrics(font: u32) -> (f32, f32) {
	// SAFETY: 数値だけを渡す。
	unsafe { (raw::font_ascent(font), raw::font_descent(font)) }
}

/// 描画面の大きさを物理ピクセルで決める。
pub fn draw_resize(width: u32, height: u32) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::draw_resize(width, height) }
}

/// 描画側のキャッシュを捨てる。
pub fn draw_trim() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_trim() }
}

/// 1画面分の描画を始める。
pub fn draw_begin(scale: f32, background: u32) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::draw_begin(scale, background) }
}

/// 図形を塗る。
pub fn draw_fill(shape: &Shape, color: u32) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_fill(shape.as_ptr(), color) }
}

/// 続く図形を1色で塗るようにする。
pub fn draw_brush_color(color: u32) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::draw_brush_color(color) }
}

/// 続く図形をグラデーションで塗るようにする。`offsets` と `colors` は同じ長さであること。
///
/// `place` は、線形なら始点と終点、円形なら中心と横と縦の半径。
pub fn draw_brush_gradient(is_radial: bool, place: &[f32; 4], offsets: &[f32], colors: &[u32]) {
	let count = offsets.len().min(colors.len());

	// SAFETY: 上記のとおり。要素数は短いほうに合わせた。
	unsafe {
		raw::draw_brush_gradient(
			is_radial.into(),
			place.as_ptr(),
			offsets.as_ptr(),
			colors.as_ptr(),
			count,
		)
	}
}

/// 続く図形を、中心のまわりを1周するグラデーションで塗るようにする。`angle` は右向きを0とする
/// 時計回りのラジアン。
pub fn draw_brush_conic(center: (f32, f32), angle: f32, offsets: &[f32], colors: &[u32]) {
	let count = offsets.len().min(colors.len());

	// SAFETY: 上記のとおり。要素数は短いほうに合わせた。
	unsafe {
		raw::draw_brush_conic(
			center.0,
			center.1,
			angle,
			offsets.as_ptr(),
			colors.as_ptr(),
			count,
		)
	}
}

/// 選んだ塗り方で図形を塗る。
pub fn draw_shape(shape: &Shape) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_shape(shape.as_ptr()) }
}

/// 選んだ塗り方で、パスの内側を塗る。
pub fn draw_path(path: &[f32], is_even_odd: bool) {
	let (pointer, len) = slice!(path);

	// SAFETY: 上記のとおり。
	unsafe { raw::draw_path(pointer, len, is_even_odd.into()) }
}

/// 選んだ塗り方で、パスに沿って線を引く。
///
/// `options` は、太さ、miterの上限、破線のずれ、端の形、角の形の番号。
pub fn draw_stroke(path: &[f32], options: &[f32; 5], dash: &[f32]) {
	let (pointer, len) = slice!(path);
	let (dash, dash_len) = slice!(dash);

	// SAFETY: 上記のとおり。
	unsafe { raw::draw_stroke(pointer, len, options.as_ptr(), dash, dash_len) }
}

/// 2つの図形の間を塗る。
pub fn draw_ring(outer: &Shape, inner: &Shape, color: u32) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_ring(outer.as_ptr(), inner.as_ptr(), color) }
}

/// 四角形を塗る。
pub fn draw_quad(points: &[f32; 8], color: u32) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_quad(points.as_ptr(), color) }
}

/// 影を描く。
pub fn draw_shadow(shape: &Shape, blur: f32, color: u32, cutout: Option<&Shape>) {
	let cutout = cutout.map_or(std::ptr::null(), |shape| shape.as_ptr());

	// SAFETY: 上記のとおり。null は「除く部分なし」を表す。
	unsafe { raw::draw_shadow(shape.as_ptr(), blur, color, cutout) }
}

/// 1行の文字を描く。
pub fn draw_text(font: u32, text: &str, x: f32, y: f32, color: u32, letter_spacing: f32) {
	let (pointer, len) = slice!(text);

	// SAFETY: 上記のとおり。
	unsafe { raw::draw_text(font, pointer, len, x, y, color, letter_spacing) }
}

/// 画像を描く。
pub fn draw_image(id: u64, rect: &[f32; 4], clip: &Shape) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_image(id as f64, rect.as_ptr(), clip.as_ptr()) }
}

/// 描く範囲を狭める。
pub fn draw_push_clip(shape: &Shape) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_push_clip(shape.as_ptr()) }
}

/// 描く範囲をパスの内側に狭める。`draw_pop` で戻す。
pub fn draw_push_clip_path(path: &[f32]) {
	let (pointer, len) = slice!(path);

	// SAFETY: 上記のとおり。
	unsafe { raw::draw_push_clip_path(pointer, len) }
}

/// 描く範囲を、重なりの規則を選んでパスの内側に狭める。`draw_pop` で戻す。
pub fn draw_push_clip_shape(path: &[f32], is_even_odd: bool) {
	let (pointer, len) = slice!(path);

	// SAFETY: 上記のとおり。
	unsafe { raw::draw_push_clip_shape(pointer, len, is_even_odd.into()) }
}

/// まとめた描画に掛けるマスクを描き始める。`draw_pop_opacity` で、描いた部分だけを残す。
pub fn draw_begin_mask() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_begin_mask() }
}

/// 変形を重ねる。
pub fn draw_push_transform(matrix: &[f32; 6]) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_push_transform(matrix.as_ptr()) }
}

/// 奥行きのある平面の中身を、別の描画面に描き始める。`matrix` は、その描画面の画素から外側の
/// 座標への変形。`place` は、中身の座標から描画面の画素への変形。
pub fn draw_push_projection(matrix: &[f32; 9], place: &[f32; 6], width: u32, height: u32) {
	// SAFETY: 上記のとおり。
	unsafe { raw::draw_push_projection(matrix.as_ptr(), place.as_ptr(), width, height) }
}

/// 平面の中身を描き終え、外側に写す。
pub fn draw_pop_projection() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_pop_projection() }
}

/// 直前の範囲または変形を取り消す。
pub fn draw_pop() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_pop() }
}

/// 以降の描画を1枚にまとめ始める。
pub fn draw_push_opacity(opacity: f32) {
	// SAFETY: 数値だけを渡す。
	unsafe { raw::draw_push_opacity(opacity) }
}

/// 効果をかける描画をまとめ始める。
pub fn draw_push_filter(filters: &[f32]) {
	let (pointer, len) = slice!(filters);

	// SAFETY: 配列は呼び出しの間だけ読まれる。
	unsafe { raw::draw_push_filter(pointer, len) }
}

/// まとめた描画に効果をかけて重ねる。
pub fn draw_pop_filter() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_pop_filter() }
}

/// 描いた内容に効果をかける。範囲は直前のクリップで決める。
pub fn draw_backdrop(filters: &[f32]) {
	let (pointer, len) = slice!(filters);

	// SAFETY: 配列は呼び出しの間だけ読まれる。
	unsafe { raw::draw_backdrop(pointer, len) }
}

/// まとめた描画を重ねる。
pub fn draw_pop_opacity() {
	// SAFETY: 引数がない。
	unsafe { raw::draw_pop_opacity() }
}
