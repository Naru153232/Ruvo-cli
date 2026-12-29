// リモート通知 (APNs) の端末トークン。届いた通知の表示と押下は notifications の機能が受け持つ。
//
// トークンはアプリの代理 (Rust の app.rs) が受け取り、ruvo_native_push_token で渡す。
// 実機では aps-environment の署名設定が要る。
import UIKit

final class PushModule: NativeModule {
	let name = "push"
	private let lock = NSLock()
	private var waiting: [Reply] = []

	init() {
		Bridge.pushToken = { [weak self] token in
			self?.received(token)
		}
	}

	private func received(_ token: Data?) {
		lock.lock()
		let replies = waiting
		waiting = []
		lock.unlock()

		for reply in replies {
			if let token = token {
				reply.ok(["token": hexToken(token)])
			} else {
				reply.fail(.unavailable)
			}
		}

		if let token = token {
			Bridge.emit("push", "token", ["token": hexToken(token)])
		}
	}

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "register":
			lock.lock()
			waiting.append(reply)
			lock.unlock()
			DispatchQueue.main.async {
				UIApplication.shared.registerForRemoteNotifications()
			}
		case "unregister":
			DispatchQueue.main.async {
				UIApplication.shared.unregisterForRemoteNotifications()
				reply.ok(nil)
			}
		case "isRegistered":
			DispatchQueue.main.async {
				reply.ok(UIApplication.shared.isRegisteredForRemoteNotifications)
			}
		default:
			reply.fail(.invalid)
		}
	}
}
