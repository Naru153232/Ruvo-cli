//! ブラウザから提供される WASM の関数宣言。型変換は親モジュールで行う。

// SAFETY: wasm-host.js の宣言と合わせ、渡した領域の参照は同期呼び出し中に限る。
// 非同期で使用するデータはブラウザ側で複製する。
#[link(wasm_import_module = "ruvo")]
unsafe extern "C" {
	/// ブラウザの単調増加時計をミリ秒で読む。
	pub fn now() -> f64;
	/// 次の描画フレームを予約する。
	pub fn request_frame();
	/// 指定した遅延時間の後に処理を再開する。
	pub fn wake_after(delay: f64);
	#[cfg(not(feature = "packaged"))]
	/// 開発サーバーへ UTF-8 のメッセージを送る。
	pub fn send(text: *const u8, len: usize);
	/// 指定したレベルでコンソールへ出力する。
	pub fn log(level: u32, text: *const u8, len: usize);
	/// 診断表示の内容を差し替える。
	pub fn diagnostic(text: *const u8, len: usize);
	/// 読み上げ要素の一覧をブラウザへ渡す。
	pub fn semantics(text: *const u8, len: usize);
	/// 公開済みの一覧で連続する文字の位置だけを動かす。更新できなければ 0 を返す。
	pub fn shift_semantics(start: usize, end: usize, count: usize, offset: f32) -> u32;
	/// 読み上げ情報の更新を、スクロールが落ち着いた後に頼み直す。
	pub fn semantics_later();
	/// ブラウザのスクロールの枠と中身の位置を渡す。
	pub fn native_layout(x: f32, y: f32, width: f32, view: f32, height: f32, top: f32, margin: f32);
	/// ブラウザのスクロールを外す。
	pub fn native_end();
	/// 描画の命令の先を選ぶ。
	pub fn draw_target(target: u32);
	/// ポインターの表示を変更する。
	pub fn set_cursor(name: *const u8, len: usize);
	/// クリップボードにテキストを書き込む。
	pub fn write_clipboard(text: *const u8, len: usize);
	/// 使える端末の機能をビット和で返す。
	pub fn device_support() -> u32;
	/// 短く振動させ、受け付けたら 1 を返す。
	pub fn impact(style: u32) -> u32;
	/// 画面の向きと、画面を消さない設定を変える。
	pub fn set_screen(orientation: u32, keep_awake: u32);
	/// 入力欄の外の選択範囲の両端を渡す。選択が終わったら空の配列にする。
	pub fn text_selection(numbers: *const f32, count: usize);
	/// 入力欄を開始し、テキストと位置情報を反映する。
	pub fn text_input_start(
		text: *const u8,
		len: usize,
		numbers: *const f32,
		count: usize,
		low: u32,
		high: u32,
	);
	/// 入力欄の編集を終了する。
	pub fn text_input_stop();
	/// 指定された画像の読み込みを開始する。
	pub fn load_image(id: f64, source: *const u8, len: usize);
	/// 画像のバイト列をブラウザでデコードする。
	pub fn load_image_data(id: f64, data: *const u8, len: usize, shared: u32);
	/// 画像 ID に対応するブラウザ側の資源を解放する。
	pub fn release_image(id: f64);
	#[cfg(not(feature = "packaged"))]
	/// 開発時に限り、名前付きのモジュールを評価する。
	pub fn js_eval(name: *const u8, name_len: usize, code: *const u8, code_len: usize) -> u32;
	/// 登録した JS 関数に文字列を渡して呼び出す。
	pub fn js_call(name: *const u8, name_len: usize, arg: *const u8, arg_len: usize) -> u32;
	/// 指定した CSS 書体を登録して参照番号を取得する。
	pub fn font_register(css: *const u8, len: usize) -> u32;
	/// フォントデータを指定の書体名や太さで登録する。
	pub fn font_add(
		family: *const u8,
		family_len: usize,
		weight: *const u8,
		weight_len: usize,
		is_italic: u32,
		data: *const u8,
		len: usize,
		key: u32,
	) -> u32;
	/// `@font-face` の書体を、ファイルか端末の書体の名前から登録する。
	pub fn font_face(
		key: u32,
		family: *const u8,
		family_len: usize,
		weight: *const u8,
		weight_len: usize,
		is_italic: u32,
		range: *const u8,
		range_len: usize,
		local: *const u8,
		local_len: usize,
		data: *const u8,
		len: usize,
	) -> u32;
	/// 素材の番号を指定し、その書体を取り除く。
	pub fn font_release(key: u32);
	/// 使用しなくなった CSS 文字列の一覧を捨てる。
	pub fn font_reset();
	/// 字間を含む文字列の幅を計測する。
	pub fn font_width(font: u32, letter_spacing: f32, text: *const u8, len: usize) -> f32;
	/// ベースラインより上の寸法を返す。
	pub fn font_ascent(font: u32) -> f32;
	/// ベースラインより下の寸法を返す。
	pub fn font_descent(font: u32) -> f32;
	/// Canvas の物理ピクセル数を変更する。
	pub fn draw_resize(width: u32, height: u32);
	/// 再作成できる描画用キャッシュを解放する。
	pub fn draw_trim();
	/// 拡大率と背景色を設定してフレームを開始する。
	pub fn draw_begin(scale: f32, background: u32);
	/// 指定の角丸矩形を単色で塗りつぶす。
	pub fn draw_fill(shape: *const f32, color: u32);
	/// 続く図形を単色で塗るように選ぶ。
	pub fn draw_brush_color(color: u32);
	/// 続く図形を、色と位置の配列によるグラデーションで塗るように選ぶ。
	pub fn draw_brush_gradient(
		is_radial: u32,
		place: *const f32,
		offsets: *const f32,
		colors: *const u32,
		count: usize,
	);
	/// 続く図形を、中心のまわりを1周するグラデーションで塗るように選ぶ。
	pub fn draw_brush_conic(
		x: f32,
		y: f32,
		angle: f32,
		offsets: *const f32,
		colors: *const u32,
		count: usize,
	);
	/// 選んだ塗り方で角丸矩形を塗る。
	pub fn draw_shape(shape: *const f32);
	/// 選んだ塗り方でパスの内側を塗る。
	pub fn draw_path(path: *const f32, len: usize, is_even_odd: u32);
	/// 選んだ塗り方でパスに沿って線を引く。
	pub fn draw_stroke(
		path: *const f32,
		len: usize,
		options: *const f32,
		dash: *const f32,
		dash_len: usize,
	);
	/// 外側と内側の矩形の間を塗る。
	pub fn draw_ring(outer: *const f32, inner: *const f32, color: u32);
	/// 四つの頂点が示す凸四角形を塗る。
	pub fn draw_quad(points: *const f32, color: u32);
	/// 切り抜きとぼかしを指定して影を描く。
	pub fn draw_shadow(shape: *const f32, blur: f32, color: u32, cutout: *const f32);
	/// 登録した書体を使い指定の位置に文字列を描く。
	pub fn draw_text(
		font: u32,
		text: *const u8,
		len: usize,
		x: f32,
		y: f32,
		color: u32,
		letter_spacing: f32,
	);
	/// 画像を目的の矩形に合わせて切り抜きながら描く。
	pub fn draw_image(id: f64, rect: *const f32, clip: *const f32);
	/// クリップ領域を設定して以前の状態を保存する。
	pub fn draw_push_clip(shape: *const f32);
	/// 描く範囲をパスの内側に狭める。
	pub fn draw_push_clip_path(path: *const f32, length: usize);
	/// 描く範囲を、重なりの規則を選んでパスの内側に狭める。
	pub fn draw_push_clip_shape(path: *const f32, length: usize, is_even_odd: u32);
	/// まとめた描画に掛けるマスクのレイヤーを開始する。
	pub fn draw_begin_mask();
	/// 座標変換を追加し以前の状態を保存する。
	pub fn draw_push_transform(matrix: *const f32);
	/// 奥行きのある平面の中身を描くレイヤーを開始する。
	pub fn draw_push_projection(matrix: *const f32, place: *const f32, width: u32, height: u32);
	/// レイヤーを平面として写す。
	pub fn draw_pop_projection();
	/// 保存したクリップまたは座標変換の状態を戻す。
	pub fn draw_pop();
	/// 半透明のレイヤーを開始する。
	pub fn draw_push_opacity(opacity: f32);
	/// 半透明のレイヤーを合成する。
	pub fn draw_pop_opacity();
	/// 効果をかけるレイヤーを開始する。
	pub fn draw_push_filter(filters: *const f32, length: usize);
	/// レイヤーに効果をかけて合成する。
	pub fn draw_pop_filter();
	/// 描いた内容に効果をかける。
	pub fn draw_backdrop(filters: *const f32, length: usize);
}
