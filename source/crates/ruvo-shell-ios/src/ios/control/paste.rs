//! 許可を尋ねずに貼り付ける、OS のボタン。iOS 16 以降の UIPasteControl を使う。
//!
//! 部品のビューは自前の UIView で、UIPasteControl はその中に同じ大きさで置く。貼り付けたものは、
//! 受け手に指定したこのビューの pasteItemProviders: に届く。

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, msg_send};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSError, NSItemProvider, NSObjectProtocol, NSProgress, NSString};
use objc2_ui_kit::{
	UIColor, UIPasteConfiguration, UIPasteConfigurationSupporting, UIPasteControl,
	UIPasteControlConfiguration, UIPasteControlDisplayMode, UIView,
};
use ruvo_platform::{Control, ControlEvent, ControlKind, ControlSupport};

use super::{Change, Moment, Part};
use crate::ios::controller::RootController;

/// ボタンの幅。
const WIDTH: f32 = 140.0;
/// ボタンの高さ。指で押せる最小の大きさでもある。
const HEIGHT: f32 = 44.0;

/// 受け取った文字と、その届け先。
struct Ivars {
	controller: Weak<RootController>,
	/// ウィンドウに入ってから作るボタン。
	button: OnceCell<Retained<UIPasteControl>>,
	/// 受け取って、まだ Engine に渡していない文字。
	pasted: RefCell<Option<String>>,
}

ruvo_host_apple::guarded_class!(
	/// UIPasteControl を載せ、貼り付けたものを受け取るビュー。
	// SAFETY: 上書きするメソッドは UIView と UIResponder の約束を守る。Drop はない。
	#[unsafe(super(UIView))]
	#[thread_kind = MainThreadOnly]
	#[ivars = Ivars]
	struct PasteView;

	// SAFETY: 継承した UIView が各メソッドの条件を満たす。
	unsafe impl NSObjectProtocol for PasteView {}

	impl PasteView {
		/// 画面に出るまで、OS はボタンの中身を組めない。出てから作る。
		#[unsafe(method(didMoveToWindow))]
		fn did_move_to_window(&self) {
			// SAFETY: UIView の同じ名前のメソッドで、引数はない。
			let _: () = unsafe { msg_send![super(self), didMoveToWindow] };

			if self.window().is_some() && self.ivars().button.get().is_none() {
				let button = button(self.mtm());

				button.setTarget(Some(ProtocolObject::from_ref(self)));
				button.setFrame(self.bounds());

				// 先に控える。足す途中で UIKit がここをもう一度呼んでも、二つ目を作らない。
				if self.ivars().button.set(button.clone()).is_ok() {
					self.addSubview(&button);
				}
			}
		}

		/// ボタンをビューと同じ大きさにする。
		#[unsafe(method(layoutSubviews))]
		fn layout(&self) {
			// SAFETY: UIView の同じ名前のメソッドで、引数はない。
			let _: () = unsafe { msg_send![super(self), layoutSubviews] };

			if let Some(button) = self.ivars().button.get() {
				button.setFrame(self.bounds());
			}
		}
	}

	// SAFETY: 残りのメソッドは UIResponder の実装を使う。引数の型は UIKit の宣言に合わせた。
	unsafe impl UIPasteConfigurationSupporting for PasteView {
		/// 貼り付けた。文字として読める最初のものを読む。
		#[unsafe(method(pasteItemProviders:))]
		fn paste(&self, providers: &NSArray<NSItemProvider>) {
			self.load(providers);
		}
	}
);

impl PasteView {
	/// 文字だけを受け付けるビューを作る。
	fn new(owner: &RootController) -> Retained<Self> {
		let mtm = owner.mtm();
		let this = Self::alloc(mtm).set_ivars(Ivars {
			controller: Weak::from_retained(&owner.retain()),
			button: OnceCell::new(),
			pasted: RefCell::default(),
		});
		// SAFETY: UIView の initWithFrame: の形と一致する。
		let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: CGRect::ZERO] };
		// SAFETY: NSString は NSItemProviderReading を満たす。
		let accepts = unsafe {
			UIPasteConfiguration::initWithTypeIdentifiersForAcceptingClass(
				UIPasteConfiguration::alloc(mtm),
				NSString::class(),
			)
		};

		this.setPasteConfiguration(Some(&accepts));
		this
	}

	/// 文字を読み始める。読み終えた知らせは任意のスレッドに届くので、メインスレッドへ戻す。
	fn load(&self, providers: &NSArray<NSItemProvider>) {
		let class = NSString::class();
		let provider = providers.iter().find(|provider| {
			// SAFETY: クラスを受け取り BOOL を返す、NSItemProvider の公開されたメソッド。
			unsafe { msg_send![&**provider, canLoadObjectOfClass: class] }
		});
		let Some(provider) = provider else {
			return;
		};
		let this = Arc::new(MainThreadBound::new(
			Weak::from_retained(&self.retain()),
			self.mtm(),
		));
		let loaded = RcBlock::new(move |object: *mut AnyObject, _error: *mut NSError| {
			ruvo_host_apple::callback(|| {
				// SAFETY: 読めたものか nil が、呼び出しの間だけ有効な形で届く。
				let object = unsafe { object.as_ref() };
				let Some(text) = object.and_then(|object| object.downcast_ref::<NSString>()) else {
					return;
				};
				let (this, text) = (this.clone(), text.to_string());

				DispatchQueue::main().exec_async(move || {
					ruvo_host_apple::callback(move || {
						let view = MainThreadMarker::new().and_then(|mtm| this.get(mtm).load());

						if let Some(view) = view {
							view.finish(text);
						}
					});
				});
			});
		});
		// SAFETY: NSString は NSItemProviderReading を満たし、block の引数の型は宣言に合わせた。
		// block は複製して持たれ、別のスレッドへ渡すのは文字と、メインスレッドでしか中身に
		// 触れられない MainThreadBound だけである。
		let _: Option<Retained<NSProgress>> =
			unsafe { msg_send![&*provider, loadObjectOfClass: class, completionHandler: &*loaded] };
	}

	/// 読めた文字を知らせる。その間に部品が消えていれば捨てる。
	fn finish(&self, text: String) {
		let ivars = self.ivars();

		*ivars.pasted.borrow_mut() = Some(text);

		if let Some(controller) = ivars.controller.load() {
			controller.control_moved(self, Moment::Changed);
		}
	}
}

/// アイコンと文字を見せるボタンを作る。中身が薄いと OS が描かないので、色ははっきりさせる。
fn button(mtm: MainThreadMarker) -> Retained<UIPasteControl> {
	let configuration = UIPasteControlConfiguration::new(mtm);

	configuration.setDisplayMode(UIPasteControlDisplayMode::IconAndLabel);
	configuration.setBaseForegroundColor(Some(&UIColor::whiteColor()));
	configuration.setBaseBackgroundColor(Some(&UIColor::systemBlueColor()));

	UIPasteControl::initWithConfiguration(UIPasteControl::alloc(mtm), &configuration)
}

/// 貼り付けるボタン。
pub struct Paste {
	view: Retained<PasteView>,
}

/// 大きさを返す。iOS 15 では None。文字は OS が端末の言語で入れる。
///
/// ボタンは内容に合う大きさを答えない。アイコンと文字が入りきらないと、OS は中身を描かず
/// 押せもしないので (100x35 では日本語の「ペースト」で起きた)、余裕のある大きさにする。
pub fn supported(_mtm: MainThreadMarker) -> Option<ControlSupport> {
	AnyClass::get(c"UIPasteControl")?;

	Some(ControlSupport {
		kind: ControlKind::Paste,
		variant: "",
		width: WIDTH,
		height: HEIGHT,
		options: &[],
	})
}

impl Paste {
	/// ボタンを作る。iOS 15 では None。
	pub fn new(owner: &RootController) -> Option<Self> {
		AnyClass::get(c"UIPasteControl")?;

		Some(Self {
			view: PasteView::new(owner),
		})
	}
}

impl Part for Paste {
	/// 部品のビュー。
	fn view(&self) -> &UIView {
		&self.view
	}

	/// 見せる値はない。
	fn update(&self, _control: &Control, _change: Change<'_>) {}

	/// 受け取った文字を一度だけ返す。
	fn event(&self) -> Option<ControlEvent> {
		self.view.ivars().pasted.take().map(ControlEvent::Text)
	}
}
