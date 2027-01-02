//! Engineを動かし、依頼された描画と時刻を処理する。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ruvo_engine::Engine;
use ruvo_js_quickjs::QuickJsEngine;
use ruvo_platform::{
	Event, Modifiers, Platform, Point, PointerButton, PointerEvent, PointerKind, PointerPhase,
	Time, Viewport, msg,
};
use ruvo_protocol::EngineMessage;
use ruvo_render_cpu::{CpuRenderer, Frame};
use ruvo_text_parley::ParleyText;

use crate::Result;
use crate::host::{HeadlessPlatform, Requests};
use crate::picture::{read_again, write_png};

#[cfg(test)]
#[path = "app/scroll_tests.rs"]
mod scroll_tests;

/// 描画の間隔。
const FRAME: Duration = Duration::from_millis(16);
/// ドラッグの終わりで止めておく間の、描く回数。約 1 秒。
const HELD_FRAMES: usize = 60;
/// 終わらないアニメーションを待つのをやめるまでの、描く回数。
const MAX_FRAMES: usize = 600;

/// 動いているアプリ。
pub struct App {
	pub engine: Engine<HeadlessPlatform, QuickJsEngine, ParleyText>,
	requests: Rc<RefCell<Requests>>,
	renderer: CpuRenderer,
	output: Option<PathBuf>,
	last_frame: Instant,
}

impl App {
	/// 空の画面で始める。`fixed_time` があれば、時計をその時刻から手で進める。
	pub fn new(viewport: Viewport, fixed_time: Option<Time>) -> Result<Self> {
		let requests = Rc::new(RefCell::new(Requests {
			fixed_time,
			..Requests::default()
		}));
		let platform = HeadlessPlatform::new(requests.clone());
		let js = QuickJsEngine::new().map_err(|error| error.message)?;
		let engine = Engine::new(platform, js, ParleyText::new(), viewport);
		let mut renderer = CpuRenderer::new();

		renderer.set_decoder(Rc::new(read_again));

		Ok(Self {
			engine: engine.map_err(|error| error.message)?,
			requests,
			renderer,
			output: std::env::var_os("RUVO_HEADLESS_OUT").map(PathBuf::from),
			last_frame: Instant::now(),
		})
	}

	/// 開発サーバーとの接続の変化を覚える。つながっている間の記録は、CLIだけが表示する。
	pub fn set_connected(&mut self, is_connected: bool) {
		self.requests.borrow_mut().is_connected = is_connected;
	}

	/// 次に処理が必要になるまでの時間を返す。
	pub fn time_to_wait(&mut self) -> Duration {
		let now = self.engine.platform_mut().now();
		let requests = self.requests.borrow();

		if requests.frame {
			return FRAME.saturating_sub(self.last_frame.elapsed());
		}

		let wait = requests
			.wake
			.map_or(3_600_000.0, |wake| (wake - now).max(0.0));

		Duration::from_secs_f64(wait / 1000.0)
	}

	/// 手で進める時計なら `step` だけ進め、頼まれたことを処理する。
	pub fn advance(&mut self, step: Duration) -> Result<()> {
		if let Some(time) = &mut self.requests.borrow_mut().fixed_time {
			*time += step.as_secs_f64() * 1000.0;
		}

		let now = self.engine.platform_mut().now();

		if self.requests.borrow().wake.is_some_and(|wake| wake <= now) {
			// 期限を取り除いてから通知する。次の時刻は Engine が必要な場合だけ登録する。
			self.requests.borrow_mut().wake = None;
			self.engine.handle(Event::Wake);
		}

		let images = std::mem::take(&mut self.requests.borrow_mut().images);

		for (id, result) in images.install(&mut self.renderer, || msg!("image.pass").to_owned()) {
			self.engine.handle(Event::ImageLoaded { id, result });
		}

		for id in std::mem::take(&mut self.requests.borrow_mut().released) {
			self.renderer.remove_image(id);
		}

		if std::mem::take(&mut self.requests.borrow_mut().frame) {
			self.draw()?;
		}

		Ok(())
	}

	/// 描いて、保存先があれば画像にする。
	fn draw(&mut self) -> Result<Frame<'_>> {
		self.last_frame = Instant::now();
		self.engine.enable_scroll_layer();
		self.engine.frame();
		self.renderer.set_scroll_layer(self.engine.scroll_layer());

		let frame = self.renderer.draw(self.engine.last_frame());

		if let Some(path) = &self.output {
			write_png(path, frame.width, frame.height, frame.pixels)?;
		}

		Ok(frame)
	}

	/// 動きが終わるまで時計を進めて描く。
	pub fn finish_motion(&mut self) -> Result<()> {
		for _ in 0..MAX_FRAMES {
			self.advance(FRAME)?;
			let waits = self.engine.has_delayed_motion();
			let requests = self.requests.borrow();

			if !waits && !requests.frame && requests.images.is_empty() {
				break;
			}
		}

		Ok(())
	}

	/// 指で押して離す。
	pub fn tap(&mut self, point: Point) {
		for phase in [PointerPhase::Down, PointerPhase::Up] {
			self.engine.handle(Event::Pointer(PointerEvent {
				id: 1,
				kind: PointerKind::Touch,
				phase,
				x: point.x,
				y: point.y,
				button: PointerButton::Primary,
				modifiers: Modifiers::default(),
				pen: Default::default(),
			}));
		}
	}

	/// マウスで押したまま動かし、しばらく止めてから離す。止めている間の自動スクロールも進める。
	pub fn drag(&mut self, from: Point, to: Point) -> Result<()> {
		self.mouse(PointerPhase::Down, from);
		self.mouse(PointerPhase::Move, to);

		for _ in 0..HELD_FRAMES {
			self.advance(FRAME)?;
		}

		self.mouse(PointerPhase::Up, to);
		Ok(())
	}

	/// マウスのイベントを1つ送る。
	fn mouse(&mut self, phase: PointerPhase, point: Point) {
		self.engine.handle(Event::Pointer(PointerEvent {
			id: 1,
			kind: PointerKind::Mouse,
			phase,
			x: point.x,
			y: point.y,
			button: PointerButton::Primary,
			modifiers: Modifiers::default(),
			pen: Default::default(),
		}));
	}

	/// 開発サーバーに送る返事を取り出す。
	pub fn take_messages(&mut self) -> Vec<EngineMessage> {
		std::mem::take(&mut self.requests.borrow_mut().messages)
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use ruvo_protocol::{Module, Update};

	/// 一度だけのタイマーの通知後に、次の待ち時間が 0 のままにならないことを確認する。
	#[test]
	fn consumes_wake_once() {
		let mut app = App::new(Viewport::new(10.0, 10.0, 1.0), Some(0.0)).unwrap();

		app.output = None;
		app.engine.apply_update(Update {
			allow_http: false,
			entry: "timer.ts".into(),
			rev: 1,
			reset_state: false,
			full_assets: false,
			modules: vec![Module {
				id: "timer.ts".into(),
				code: "setTimeout(() => {}, 25);".into(),
				map: None,
			}],
			styles: vec![],
			assets: vec![],
			removed: vec![],
		});
		app.advance(Duration::ZERO).unwrap();
		// JS の初期化から登録までの実時間を含む期限まで、手動の時計を進める。
		let wait = app.time_to_wait();

		assert!(wait >= Duration::from_millis(25) && wait < Duration::from_secs(1));
		app.advance(wait + Duration::from_millis(1)).unwrap();
		assert!(app.time_to_wait() > Duration::from_secs(1));
	}
}
