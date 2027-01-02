//! スイッチや日付の選択などを、UIKit の部品で表示する。
//!
//! 値はアプリが持つ。部品が動いたら Engine に知らせ、次の一覧で届いた値に合わせ直す。
//!
//! どの部品も支援技術には見せない。読み上げの対象は、描画面と同じ親が並べる代理要素だけで、
//! 暦の日や輪も、Ruvo が描く形の要素が代理になる。両方を見せると同じものを二度読む。

mod basic;
mod button;
mod color;
mod days;
mod drag;
mod moment;
mod paste;
mod search;
mod segments;
mod slider;
mod touch_guard;
mod wheel;

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_ui_kit::{UIControl, UIControlEvents, UITextField, UIView};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};
use ruvo_shell_ios::viewport::control_changed;

pub use color::{hex, parse as parse_color};
pub use drag::ControlDrag;
pub use touch_guard::TouchGuard;

use super::controller::RootController;
use color::ui_color;

/// 値を合わせるときの、前との違い。
#[derive(Clone, Copy)]
pub struct Change<'a> {
	/// 最後に反映した値。作った直後は None。
	last: Option<&'a Control>,
	/// アプリの値が変わったか、利用者が動かした後か。
	///
	/// 回している輪を別の部品の更新で止めないよう、これが false なら部品の値に触れない。
	sync: bool,
}

/// UIKit の部品一つ。
trait Part {
	/// 部品のビュー。
	fn view(&self) -> &UIView;

	/// 値を合わせる。
	fn update(&self, control: &Control, change: Change<'_>);

	/// 色を合わせる。None は OS の標準に戻す。
	fn recolor(&self, control: &Control) {
		// SAFETY: 色か、親の色に戻す nil を受け取る公開されたプロパティ。
		unsafe { self.view().setTintColor(ui_color(control.tint).as_deref()) };
	}

	/// 要素の枠の中での大きさ。
	fn size(&self, frame: CGSize, _last: Option<&Control>) -> CGSize {
		frame
	}

	/// 利用者が動かした後の値を、Engine に渡す形で返す。まだ伝えないときは None。
	fn event(&self) -> Option<ControlEvent> {
		None
	}

	/// 操作を受ける部品か。
	fn is_interactive(&self) -> bool {
		true
	}

	/// キーボードで入力する部品なら、その欄。
	fn field(&self) -> Option<&UITextField> {
		None
	}
}

/// 表示している部品と、最後に反映した値。
pub struct SystemControl {
	kind: ControlKind,
	variant: String,
	part: Box<dyn Part>,
	last: Option<Control>,
	/// 最後に値を合わせた後で、利用者が動かしたか。
	moved: Cell<bool>,
}

/// このホストが OS の部品で見せる種類と大きさを返す。UIKit にないものは載せない。
///
/// iOS の版で大きさが違うので、どの部品も実物に尋ねる。
pub fn supported(mtm: MainThreadMarker) -> Vec<ControlSupport> {
	let mut list = basic::supported(mtm);

	list.push(wheel::supported(mtm));
	list.extend(moment::supported(mtm));
	list.extend(days::supported(mtm));
	list.extend(color::supported(mtm));
	list.extend(button::supported(mtm));
	list.push(search::supported(mtm));
	list.extend(paste::supported(mtm));

	// 止まる高さを自由に指定できるのは iOS 16 から。部品は作らず、sheet.rs が扱う。
	if objc2::available!(ios = 16.0, ..) {
		list.push(ControlSupport {
			kind: ControlKind::Sheet,
			variant: "",
			width: 0.0,
			height: 0.0,
			options: ruvo_shell_ios::presentation::OPTIONS,
		});
	}

	list
}

/// 部品の、内容に合う大きさを尋ねる。どちらの尋ね方でも答えのない側は `other` にする。
fn measured(view: &UIView, width: f64, other: CGSize) -> CGSize {
	let target = CGSize::new(width, 0.0);
	let size = view.sizeThatFits(target);

	if size.width >= 1.0 && size.height >= 1.0 {
		return answered(size, other);
	}

	// 中を制約で組む部品は、制約から求めないと 0 を返す。
	answered(
		size,
		answered(view.systemLayoutSizeFittingSize(target), other),
	)
}

/// 尋ねた答えの、使えない側を `other` にする。
fn answered(size: CGSize, other: CGSize) -> CGSize {
	let known = |value: f64, other: f64| {
		if value.is_finite() && value >= 1.0 {
			value.ceil()
		} else {
			other
		}
	};

	CGSize::new(
		known(size.width, other.width),
		known(size.height, other.height),
	)
}

/// 部品の操作を `owner` に知らせるようにする。
fn listen(control: &UIControl, owner: &RootController, action: Sel, events: UIControlEvents) {
	// SAFETY: RootController は同じ形のメソッドを持つ。UIControl は相手を保持しないが、
	// 部品のビューは RootController のビューの中だけにあり、先に破棄される。
	unsafe { control.addTarget_action_forControlEvents(Some(owner), action, events) };
}

impl SystemControl {
	/// 部品を作り、操作を `owner` に知らせるようにする。UIKit にない種類なら None。
	pub fn create(owner: &RootController, control: &Control) -> Option<Self> {
		let mtm = owner.mtm();
		let variant = control.variant.as_str();
		let part: Box<dyn Part> = match control.kind {
			ControlKind::Wheel => Box::new(wheel::Wheel::new(owner)),
			ControlKind::Date | ControlKind::Time | ControlKind::DateTime => {
				Box::new(moment::Moments::new(owner, control.kind, variant)?)
			}
			ControlKind::Days => Box::new(days::Days::new(owner)?),
			ControlKind::Color => Box::new(color::Well::new(owner, variant)),
			ControlKind::Button => match variant.strip_prefix("menu-") {
				Some(style) => Box::new(button::Dropdown::new(owner, style)),
				None => Box::new(button::Press::new(owner, variant)),
			},
			ControlKind::Select => Box::new(button::Select::new(owner)),
			ControlKind::Search => Box::new(search::Search::new(owner)),
			ControlKind::Paste => Box::new(paste::Paste::new(owner)?),
			kind => Box::new(basic::Basic::create(owner, kind, mtm)?),
		};

		// SAFETY: UIView の公開されたプロパティで、真偽値だけを渡す。
		let _: () = unsafe { msg_send![part.view(), setAccessibilityElementsHidden: true] };

		Some(Self {
			kind: control.kind,
			variant: control.variant.clone(),
			part,
			last: None,
			moved: Cell::new(false),
		})
	}

	/// 同じ部品のまま、この値を見せられるか。種類か見せ方が違えば作り直す。
	pub fn fits(&self, control: &Control) -> bool {
		self.kind == control.kind && self.variant == control.variant
	}

	/// 部品のビュー。
	pub fn view(&self) -> &UIView {
		self.part.view()
	}

	/// 値と見た目を合わせる。前と同じでも、利用者が動かした後は値がずれているので確かめる。
	pub fn update(&mut self, control: &Control) {
		let last = self.last.as_ref();

		// 位置だけが変わった輪は、候補の複製や値の再設定をせず追従させる。
		// 利用者が動かした直後は同じ値でもアプリの選択へ戻す必要がある。
		if self.kind == ControlKind::Wheel && !self.moved.get() && last == Some(control) {
			return;
		}

		let recolor = last.is_none_or(|last| {
			(last.tint, last.track, last.thumb) != (control.tint, control.track, control.thumb)
		});
		let sync = self.moved.take()
			|| last.is_none_or(|last| {
				(last.value, &last.text) != (control.value, &control.text)
					|| (&last.min, &last.max, last.step)
						!= (&control.min, &control.max, control.step)
					|| last.items != control.items
			});

		self.view().setAlpha(f64::from(control.opacity));

		if recolor {
			self.part.recolor(control);
		}

		self.part.update(control, Change { last, sync });
		self.last = Some(control.clone());
	}

	/// 切り抜きのビューの中の `frame` に置く。大きさの決まった部品は中央に置く。
	pub fn place(&self, frame: CGRect) {
		let view = self.view();
		let size = self.part.size(frame.size, self.last.as_ref());
		let bounds = view.bounds();

		// 親がスクロールするときは切り抜きが動くだけで、輪の内部配置は変わらない。
		if control_changed(
			(bounds.size.width, bounds.size.height),
			(size.width, size.height),
		) {
			view.setBounds(CGRect::new(CGPoint::ZERO, size));
		}

		let previous = view.center();
		let center = CGPoint::new(
			frame.origin.x + frame.size.width / 2.0,
			frame.origin.y + frame.size.height / 2.0,
		);

		if control_changed((previous.x, previous.y), (center.x, center.y)) {
			view.setCenter(center);
		}
	}

	/// 操作を受ける部品か。
	pub fn is_interactive(&self) -> bool {
		self.part.is_interactive()
	}

	/// 操作を知らせてきた相手が、この部品か。
	pub fn is(&self, sender: &AnyObject) -> bool {
		let view: &AnyObject = self.view();

		std::ptr::eq(view, sender)
	}

	/// 利用者が動かした後の値を、Engine に渡す形で返す。
	pub fn moved(&self) -> Option<ControlEvent> {
		let event = self.part.event()?;

		self.moved.set(true);
		Some(event)
	}

	/// キーボードの入力を受けている欄。
	pub fn active_field(&self) -> Option<Retained<UITextField>> {
		use objc2::Message;

		self.part
			.field()
			.filter(|field| field.isFirstResponder())
			.map(Message::retain)
	}
}

/// 部品の操作で、Engine に知らせるもの。
#[derive(Clone, Copy)]
pub enum Moment {
	Began,
	Changed,
	Ended,
}

impl RootController {
	/// 動いた部品を探し、要素の番号と値を Engine に知らせる。
	pub(super) fn control_moved(&self, sender: &AnyObject, moment: Moment) {
		if self.revert_taken_switch(sender) {
			return;
		}

		let read = matches!(moment, Moment::Changed);
		// 部品を並べ直す途中に UIKit から届いた知らせは、アプリの値に合わせるので捨ててよい。
		let found = match self.ivars().overlays.try_borrow() {
			Ok(overlays) => overlays.find_control(sender, read),
			Err(_) => None,
		};
		let Some((node, value)) = found else {
			return;
		};
		let event = match moment {
			Moment::Began => ControlEvent::Start,
			Moment::Ended => ControlEvent::End,
			Moment::Changed => match value {
				Some(value) => value,
				None => return,
			},
		};

		self.drive(move |host| host.engine.control_event(node, event));
	}
}
