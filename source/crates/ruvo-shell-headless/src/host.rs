//! ウィンドウのないホスト。Engineの依頼を覚えておき、呼び出し元が後で処理する。

use std::cell::RefCell;
use std::fs::File;
use std::io::BufReader;
use std::rc::Rc;
use std::time::Instant;

use ruvo_platform::{ImageId, LogLevel, Platform, Time};
use ruvo_protocol::EngineMessage;
use ruvo_render_cpu::ImageBatch;

use crate::picture::{read_picture, read_png};

/// Engineの依頼と、その処理に使う値。
#[derive(Default)]
pub struct Requests {
	pub frame: bool,
	pub wake: Option<Time>,
	pub messages: Vec<EngineMessage>,
	/// 開発サーバーにつながっていて、記録をCLIが表示するか。
	pub is_connected: bool,
	/// 読み込みが済んだ画像と、解放してよい画像。
	pub images: ImageBatch,
	pub released: Vec<ImageId>,
	/// 実際の時計の代わりに使う時刻。
	pub fixed_time: Option<Time>,
}

/// Engineに渡すホスト。
pub struct HeadlessPlatform {
	start: Instant,
	requests: Rc<RefCell<Requests>>,
}

impl HeadlessPlatform {
	/// 依頼を書き込む場所を受け取って作る。
	pub fn new(requests: Rc<RefCell<Requests>>) -> Self {
		Self {
			start: Instant::now(),
			requests,
		}
	}
}

impl Platform for HeadlessPlatform {
	/// 開発サーバーに伝える名前を返す。
	fn name(&self) -> &str {
		"headless"
	}

	/// 決められた時刻か、起動からの時間を返す。
	fn now(&self) -> Time {
		let fixed = self.requests.borrow().fixed_time;

		fixed.unwrap_or_else(|| self.start.elapsed().as_secs_f64() * 1000.0)
	}

	/// 描画の依頼を覚える。
	fn request_frame(&mut self) {
		self.requests.borrow_mut().frame = true;
	}

	/// 起こす時刻を覚える。
	fn wake_at(&mut self, time: Option<Time>) {
		self.requests.borrow_mut().wake = time;
	}

	/// 返事をためる。
	fn send(&mut self, message: EngineMessage) {
		self.requests.borrow_mut().messages.push(message);
	}

	/// 記録を標準エラー出力に出す。CLIが同じ内容を表示する間は出さない。
	fn log(&mut self, level: LogLevel, message: &str) {
		if !self.requests.borrow().is_connected {
			eprintln!("[{}] {message}", level.name());
		}
	}

	/// PNGのファイルを読む。結果は次に処理が回ったときに渡す。
	fn load_image(&mut self, id: ImageId, source: &str) {
		let file = File::open(source).map_err(|error| error.to_string());
		let result = file.and_then(|file| read_png(BufReader::new(file)));

		self.requests
			.borrow_mut()
			.images
			.push(id, result.map(Into::into));
	}

	/// PNG と JPEG の中身を読む。ほかの形式は断る。
	fn load_image_data(&mut self, id: ImageId, data: &[u8]) -> bool {
		if !data.starts_with(b"\x89PNG") && !data.starts_with(b"\xff\xd8\xff") {
			return false;
		}

		let result = read_picture(data).map(Into::into);

		self.requests
			.borrow_mut()
			.images
			.push_shared([id], result, Some(data.into()));
		true
	}

	/// SVG を描画命令に直す。
	fn read_svg(&mut self, data: &[u8]) -> Option<Result<ruvo_platform::VectorImage, String>> {
		Some(ruvo_svg::parse(data))
	}

	/// 解放する画像を覚える。
	fn release_image(&mut self, id: ImageId) {
		self.requests.borrow_mut().released.push(id);
	}
}
