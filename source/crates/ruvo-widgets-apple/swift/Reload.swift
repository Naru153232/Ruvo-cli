// アプリの本体から呼ぶ、描き直しの依頼。WidgetCenter は Swift からしか使えない。
import Foundation
import WidgetKit

#if os(macOS)
import AppKit

private let leaving = NSApplication.willResignActiveNotification
#else
import UIKit

private let leaving = UIApplication.willResignActiveNotification
#endif

/// 前面にいる間に変わったウィジェットを、アプリを離れる直前にもう一度頼む。
///
/// WidgetKit は依頼を断っても知らせず、開いた直後の依頼を遅らせることがある。
/// 前面での依頼は 1 日の回数に数えられないので、ホーム画面に戻る前に最後の中身へそろえる。
private final class Changed {
	/// メインスレッドだけで使う。
	static let shared = Changed()

	private var names: Set<String> = []

	/// アプリを離れる通知を受け取る。アプリの終了まで外さない。
	private init() {
		_ = NotificationCenter.default.addObserver(forName: leaving, object: nil, queue: nil) { _ in
			Changed.shared.reload()
		}
	}

	/// 離れるときに頼み直す名前を加える。
	func insert(_ name: String) {
		names.insert(name)
	}

	/// たまった名前の描き直しを頼む。
	private func reload() {
		names.forEach { WidgetCenter.shared.reloadTimelines(ofKind: $0) }
		names.removeAll()
	}
}

/// 保存名から WidgetKit の登録名を引く。名前を兼用する場合は項目を持たない。
private let kinds = Bundle.main.object(forInfoDictionaryKey: "RuvoWidgetKinds") as? [String: String] ?? [:]

/// 指定した名前のウィジェットに、保存し直した表示データを読ませる。メインスレッドで呼ぶ。
@_cdecl("ruvo_widgets_reload")
public func reload(_ name: UnsafePointer<CChar>) {
	let key = String(cString: name)
	let kind = kinds[key] ?? key

	WidgetCenter.shared.reloadTimelines(ofKind: kind)
	Changed.shared.insert(kind)
}
