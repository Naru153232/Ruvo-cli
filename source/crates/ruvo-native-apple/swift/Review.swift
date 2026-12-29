// App Store の評価を頼む画面。表示するかどうかと回数は OS が決める。
import StoreKit
import UIKit

final class ReviewModule: NativeModule {
	let name = "review"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		guard method == "request" else {
			return reply.fail(.invalid)
		}

		DispatchQueue.main.async {
			guard let scene = Bridge.scene() else {
				return reply.fail(.unavailable)
			}

			if #available(iOS 16.0, *) {
				AppStore.requestReview(in: scene)
			} else {
				SKStoreReviewController.requestReview(in: scene)
			}

			// 画面が出たかは OS が教えないので、頼めたことだけを返す。
			reply.ok(nil)
		}
	}
}
