//! メインスレッドで、Engine の操作と OS への反映を一組ずつ順に実行する。

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use super::callback;

/// 保留するのは所有した入力だけ。画面の参照は実行時に外側の呼び出しから借りる。
type Action<V> = Box<dyn FnOnce(&V)>;

/// OS が同期的に呼び返した処理だけを待たせる。通常の入力にはヒープ確保が要らない。
pub struct Events<V, H> {
	host: RefCell<Option<H>>,
	running: Cell<bool>,
	waiting: RefCell<VecDeque<Action<V>>>,
	frame: Cell<Option<fn(&V)>>,
	drawing: Cell<bool>,
}

impl<V, H> Default for Events<V, H> {
	/// 起動前は画面を持たず、待ち行列も空にする。
	fn default() -> Self {
		Self {
			host: RefCell::default(),
			running: Cell::new(false),
			waiting: RefCell::default(),
			frame: Cell::new(None),
			drawing: Cell::new(false),
		}
	}
}

impl<V, H> Events<V, H> {
	/// 初期化が完了したホストを登録する。
	pub fn install(&self, host: H) {
		self.host.replace(Some(host));
	}

	/// 破棄も待ち行列を通して呼ぶ。ホストを取り出して借用を解いてから解放する。
	pub fn close(&self) {
		self.frame.take();
		self.host.take();
	}

	/// 処理中はホストが存在する。借用の重なりを未起動と取り違えない。
	pub fn ready(&self) -> bool {
		!self.host.try_borrow().is_ok_and(|host| host.is_none())
	}

	/// ほかの処理の途中かを返す。結果を同期で返せない入力の扱いを、入口で決めるために使う。
	pub fn busy(&self) -> bool {
		self.running.get()
	}

	/// 完了まで待てない OS の問い合わせだけは、その場で読める範囲で答える。
	/// 通常の変更は必ず dispatch で順番を取ってからこの関数でホストを借りる。
	pub fn with_host<R>(&self, view: &V, action: impl FnOnce(&mut H) -> R) -> Option<R> {
		let read = || self.host.try_borrow_mut().ok()?.as_mut().map(action);

		if self.running.get() {
			read()
		} else {
			self.run(view, read).flatten()
		}
	}

	/// 先に処理中の入力があれば、後から届いた入力をその場で追い越させない。
	/// 再入時は結果を同期で返せない。結果に応じた後処理も action に含める。
	pub fn dispatch<R>(&self, view: &V, action: impl FnOnce(&V) -> R + 'static) -> Option<R> {
		if self.running.get() {
			self.waiting.borrow_mut().push_back(Box::new(move |view| {
				action(view);
			}));
			return None;
		}

		self.run(view, || action(view))
	}

	/// 描画待ちは一件にまとめ、処理中に届いた入力をすべて反映してから描く。
	pub fn draw(&self, view: &V, draw: fn(&V)) {
		if self.drawing.get() {
			return;
		}

		if self.running.get() {
			self.frame.set(Some(draw));
		} else {
			self.run(view, || self.present(view, draw));
		}
	}

	/// 同じ描画の途中に OS が求めた表示は、進行中の描画で満たす。
	fn present(&self, view: &V, draw: fn(&V)) {
		self.drawing.set(true);
		callback(|| draw(view));
		self.drawing.set(false);
	}

	/// 一件の失敗で続く入力を失わない。処理中も次の追加に備えて列の借用を解く。
	fn run<R>(&self, view: &V, first: impl FnOnce() -> R) -> Option<R> {
		self.running.set(true);
		let result = callback(|| Some(first()));

		loop {
			let next = self.waiting.borrow_mut().pop_front();

			if let Some(next) = next {
				callback(|| next(view));
			} else if let Some(draw) = self.frame.take() {
				self.present(view, draw);
			} else {
				break;
			}
		}

		self.running.set(false);
		result
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[derive(Default)]
	struct View {
		events: Events<View, Vec<u8>>,
		frames: Cell<usize>,
	}

	impl View {
		/// 画面へ届く操作の代役。
		fn send(&self, value: u8) {
			self.events.dispatch(self, move |view| {
				view.events.with_host(view, |host| {
					host.push(value);

					if value == 1 {
						view.send(3);
					}
				});
			});
		}

		/// 描画中の再入と、描画時点の操作順を記録する。
		fn draw(&self) {
			self.frames.set(self.frames.get() + 1);
			self.events.draw(self, Self::draw);
			self.send(4);
		}
	}

	/// ホストの借用中と OS への反映中の入力を同じ順番で処理する。
	#[test]
	fn queued_actions_keep_their_order_and_share_a_frame() {
		let view = View::default();
		let events = &view.events;

		events.install(Vec::new());
		let nested = events.dispatch(&view, |view| {
			let events = &view.events;
			let busy = events.with_host(view, |host| {
				host.push(0);
				view.send(1);
				events.draw(view, View::draw);
				events.with_host(view, |host| host.len())
			});

			view.send(2);
			events.draw(view, View::draw);
			busy
		});

		assert_eq!(nested, Some(Some(None)));
		assert_eq!(view.frames.get(), 1);
		assert_eq!(
			events.with_host(&view, |v| v.clone()),
			Some(vec![0, 1, 2, 3, 4])
		);
	}

	/// 途中で失敗しても借用と実行中の印を戻し、後続の入力を捨てない。
	#[test]
	fn panic_releases_the_host_and_keeps_later_input() {
		let view = View::default();
		let events = &view.events;

		events.install(Vec::new());
		let result = events.with_host::<()>(&view, |_| {
			view.send(2);
			panic!("入力中の失敗");
		});

		view.send(3);
		assert_eq!(result, None);
		assert_eq!(events.with_host(&view, |v| v.clone()), Some(vec![2, 3]));
	}

	/// 破棄は借用が終わってから行い、破棄後の呼び出しは無視する。
	#[test]
	fn closing_during_an_event_releases_the_host_once() {
		let view = View::default();
		let events = &view.events;

		events.install(Vec::new());
		let ready = events.with_host(&view, |_| {
			events.dispatch(&view, |view| view.events.close());
			view.send(1);
			events.ready()
		});

		assert_eq!(ready, Some(true));
		assert!(!events.ready());
	}
}
