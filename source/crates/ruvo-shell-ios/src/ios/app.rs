//! アプリと画面の始まりから終わりまでを UIKit から受け取る。
//!
//! 主な機能
//! - UIScene の構成の指定
//! - ウィンドウの作成と破棄
//! - 前面、非アクティブ、背面の切り替わりの通知
//! - アプリを開いたリンクの受け取り

use std::cell::RefCell;

use objc2::rc::{Allocated, Retained};
#[cfg(any(feature = "notifications", feature = "native"))]
use objc2::runtime::AnyObject;
use objc2::{ClassType, DefinedClass, MainThreadOnly, msg_send};
#[cfg(feature = "native")]
use objc2_foundation::{NSData, NSError};
use objc2_foundation::{NSObject, NSObjectProtocol, NSSet, NSString};
use objc2_ui_kit::{
	UIApplication, UIApplicationDelegate, UIOpenURLContext, UIScene, UISceneConfiguration,
	UISceneConnectionOptions, UISceneDelegate, UISceneSession, UIWindow, UIWindowScene,
	UIWindowSceneDelegate,
};
use ruvo_platform::Lifecycle;

use super::controller::RootController;

ruvo_host_apple::guarded_class!(
	/// アプリ全体の代理。画面ごとの処理は [`SceneDelegate`] に任せる。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	pub struct AppDelegate;

	unsafe impl NSObjectProtocol for AppDelegate {}

	unsafe impl UIApplicationDelegate for AppDelegate {
		/// 停止中のアプリを通知から開いても受け取れるよう、起動の間に受け口を登録する。
		/// バックグラウンド処理も、起動が終わる前に登録しなければならない。
		#[cfg(any(feature = "notifications", feature = "native"))]
		#[unsafe(method(application:didFinishLaunchingWithOptions:))]
		fn did_finish_launching(
			&self,
			_application: &UIApplication,
			_options: Option<&AnyObject>,
		) -> bool {
			super::startup::launch_mark("delegate-start");
			#[cfg(feature = "notifications")]
			ruvo_notifications_apple::listen(self.mtm());

			#[cfg(feature = "native")]
			ruvo_native_apple::launch();
			super::startup::launch_mark("delegate-ready");

			true
		}

		/// APNs の端末トークンを、プッシュ通知の機能に渡す。
		#[cfg(feature = "native")]
		#[unsafe(method(application:didRegisterForRemoteNotificationsWithDeviceToken:))]
		fn did_register_push(&self, _application: &UIApplication, token: &NSData) {
			ruvo_native_apple::push_token(Some(&token.to_vec()));
		}

		/// 端末トークンを得られなかった。理由は渡さない。
		#[cfg(feature = "native")]
		#[unsafe(method(application:didFailToRegisterForRemoteNotificationsWithError:))]
		fn did_fail_push(&self, _application: &UIApplication, _error: &NSError) {
			ruvo_native_apple::push_token(None);
		}

		/// 画面の構成を返す。Info.plist にクラス名を書かず、ここで型から決める。
		#[unsafe(method_id(application:configurationForConnectingSceneSession:options:))]
		fn configuration(
			&self,
			_application: &UIApplication,
			session: &UISceneSession,
			_options: &UISceneConnectionOptions,
		) -> Retained<UISceneConfiguration> {
			// 構成がなければ画面を作れない。UIKit に無効な値を返さずに終える。
			on_panic!(std::process::abort());
			let configuration = UISceneConfiguration::configurationWithName_sessionRole(
				Some(&NSString::from_str("Ruvo")),
				&session.role(),
				self.mtm(),
			);
			// SAFETY: SceneDelegate は UIWindowSceneDelegate を実装している。
			unsafe { configuration.setDelegateClass(Some(SceneDelegate::class())) };
			configuration
		}
	}
);

/// 表示中のウィンドウと、その中身。
pub struct Screen {
	window: Retained<UIWindow>,
	controller: Retained<RootController>,
}

ruvo_host_apple::guarded_class!(
	/// 1つの画面の代理。ウィンドウを所有する。
	// SAFETY: NSObject は継承の条件を持たない。Drop も実装していない。
	#[unsafe(super(NSObject))]
	#[thread_kind = MainThreadOnly]
	#[ivars = RefCell<Option<Screen>>]
	pub struct SceneDelegate;

	impl SceneDelegate {
		/// UIKit が画面を作るときに呼ぶ初期化。
		#[unsafe(method_id(init))]
		fn init(this: Allocated<Self>) -> Retained<Self> {
			// 初期化に失敗したオブジェクトは返せない。
			on_panic!(std::process::abort());
			let this = this.set_ivars(RefCell::new(None));
			// SAFETY: NSObject の init の形と一致する。
			unsafe { msg_send![super(this), init] }
		}
	}

	unsafe impl NSObjectProtocol for SceneDelegate {}

	unsafe impl UISceneDelegate for SceneDelegate {
		/// ウィンドウを作って表示する。
		#[unsafe(method(scene:willConnectToSession:options:))]
		fn connect(
			&self,
			scene: &UIScene,
			_session: &UISceneSession,
			options: &UISceneConnectionOptions,
		) {
			let Some(scene) = scene.downcast_ref::<UIWindowScene>() else {
				return;
			};
			let mtm = self.mtm();
			super::startup::launch_mark("scene-connect");
			let controller = RootController::new(mtm);
			let window = UIWindow::initWithWindowScene(UIWindow::alloc(mtm), scene);
			window.setRootViewController(Some(&controller));
			// 前の画面があれば、借用を終えてから手放す。
			self.ivars().replace(Some(Screen { window: window.clone(), controller }));
			// 停止中のアプリをリンクで開いたときは、ここにだけ届く。
			if let Some(contexts) = url_contexts(options) {
				self.open_links(&contexts);
			}
			#[cfg(feature = "notifications")]
			if let Some(controller) = self.controller() {
				controller.watch_notifications();
			}
			window.makeKeyAndVisible();
		}

		/// 動いている間にリンクで開かれた。
		#[unsafe(method(scene:openURLContexts:))]
		fn open_urls(&self, _scene: &UIScene, contexts: &NSSet<UIOpenURLContext>) {
			self.open_links(contexts);
		}

		/// 画面が捨てられた。Engine と通信も終わらせる。
		#[unsafe(method(sceneDidDisconnect:))]
		fn disconnect(&self, _scene: &UIScene) {
			let screen = self.ivars().borrow_mut().take();
			if let Some(screen) = screen {
				screen.controller.shut_down();
				screen.window.setRootViewController(None);
			}
		}

		/// 前面に出る。まだ操作はできない。
		#[unsafe(method(sceneWillEnterForeground:))]
		fn enter_foreground(&self, _scene: &UIScene) {
			self.lifecycle(Lifecycle::Inactive);
		}

		/// 操作できるようになった。
		#[unsafe(method(sceneDidBecomeActive:))]
		fn become_active(&self, _scene: &UIScene) {
			self.lifecycle(Lifecycle::Active);
		}

		/// 通知センターや着信などで操作できなくなる。
		#[unsafe(method(sceneWillResignActive:))]
		fn resign_active(&self, _scene: &UIScene) {
			self.lifecycle(Lifecycle::Inactive);
		}

		/// 見えなくなった。この後まもなくアプリは止められる。
		#[unsafe(method(sceneDidEnterBackground:))]
		fn enter_background(&self, _scene: &UIScene) {
			self.lifecycle(Lifecycle::Background);
		}
	}

	unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

/// 起動のきっかけになったリンクを返す。
///
/// UIKit のヘッダーでは nil にならない宣言だが、リンクなしの起動で nil が返ることがある。
/// 生成された `URLContexts()` は nil で panic するため、nil を許す型で受け取る。
fn url_contexts(options: &UISceneConnectionOptions) -> Option<Retained<NSSet<UIOpenURLContext>>> {
	// SAFETY: URLContexts は引数のない取得用メソッドで、UIOpenURLContext の NSSet か nil を返す。
	// options は接続の処理中は有効で、MainThreadOnly の型なのでメインスレッドに限られる。
	// 戻り値は Retained が保持し、options より長く使っても無効にならない。
	unsafe { msg_send![options, URLContexts] }
}

impl SceneDelegate {
	/// 表示中の画面を返す。
	///
	/// 処理中に UIKit がこの代理を呼び返しても借用が重ならないよう、先に取り出す。
	fn controller(&self) -> Option<Retained<RootController>> {
		self.ivars()
			.borrow()
			.as_ref()
			.map(|screen| screen.controller.clone())
	}

	/// 状態の変化を画面に伝える。
	fn lifecycle(&self, state: Lifecycle) {
		if let Some(controller) = self.controller() {
			controller.lifecycle(state);
		}
	}

	/// リンクの文字列だけを画面に渡す。送り手の情報は使わない。
	fn open_links(&self, contexts: &NSSet<UIOpenURLContext>) {
		let Some(controller) = self.controller() else {
			return;
		};

		for context in contexts.to_vec() {
			if let Some(url) = context.URL().absoluteString() {
				controller.open_link(url.to_string());
			}
		}
	}
}
