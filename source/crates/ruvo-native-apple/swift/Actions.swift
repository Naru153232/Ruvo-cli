// ライブアクティビティとウィジェットのボタン。押した出来事の保存と、ボタンが実行する App Intent。
// アプリと widgets の拡張機能の両方に入れる。実行はアプリのプロセスで行われる (LiveActivityIntent)。
#if os(iOS)
import ActivityKit
import AppIntents
import Foundation

/// 押した出来事を、JS が completeAction を呼ぶまで端末に残す。
final class RuvoActionStore {
	static let shared = RuvoActionStore()

	private static let key = "ruvo.actions"
	/// 受け取られないまま増え続けないようにする上限。超えたら古いものから捨てる。
	private static let limit = 100
	private let lock = NSLock()
	/// 受け取り口が登録された機能の、値の送り先。
	private var sinks: [String: ([String: Any]) -> Void] = [:]

	private func load() -> [[String: Any]] {
		return UserDefaults.standard.array(forKey: Self.key) as? [[String: Any]] ?? []
	}

	/// 保存してから、受け取り口があればすぐに渡す。押した順は lock で保つ。
	func add(_ module: String, _ values: [String: Any]) {
		var event = values
		event["eventId"] = UUID().uuidString
		event["at"] = (Date().timeIntervalSince1970 * 1000).rounded()

		lock.lock()
		defer { lock.unlock() }

		var stored = event
		stored["module"] = module
		UserDefaults.standard.set(Array((load() + [stored]).suffix(Self.limit)), forKey: Self.key)
		sinks[module]?(event)
	}

	/// 残っている出来事を押した順に渡し、以後はすぐに渡す。
	func open(_ module: String, _ sink: @escaping ([String: Any]) -> Void) {
		lock.lock()
		defer { lock.unlock() }

		sinks[module] = sink

		for var event in load() where event["module"] as? String == module {
			event["module"] = nil
			sink(event)
		}
	}

	/// 処理が済んだ出来事を消す。
	func complete(_ eventId: String) -> Bool {
		lock.lock()
		defer { lock.unlock() }

		let stored = load()
		let rest = stored.filter { $0["eventId"] as? String != eventId }
		UserDefaults.standard.set(rest, forKey: Self.key)
		return rest.count != stored.count
	}
}

/// 続けて押されても、表示の書き換えを押した順に一つずつ行う。
@available(iOS 17.0, *)
@MainActor
private enum PressQueue {
	static var last: Task<Void, Never>?

	static func run(_ work: @escaping @MainActor () async -> Void) async {
		let previous = last
		let next = Task { @MainActor in
			await previous?.value
			await work()
		}
		last = next
		await next.value
	}
}

/// ライブアクティビティのボタン。1 つだけを選び、選んでいるものをもう一度押すと解除する。
@available(iOS 17.0, *)
struct RuvoActivityActionIntent: LiveActivityIntent {
	static var title: LocalizedStringResource = "Live Activity button"
	static var isDiscoverable: Bool = false

	@Parameter(title: "Activity") var activityId: String
	@Parameter(title: "Action") var actionId: String
	/// 押したボタンを描いたときの種類の名前と、押した後の選択。活動が見つからないときに使う。
	@Parameter(title: "Name") var name: String?
	@Parameter(title: "Selected") var select: Bool?

	init() {}

	init(activityId: String, actionId: String, name: String, select: Bool) {
		self.activityId = activityId
		self.actionId = actionId
		self.name = name
		self.select = select
	}

	func perform() async throws -> some IntentResult {
		let activityId = self.activityId
		let actionId = self.actionId
		let drawnName = self.name ?? ""
		let drawnSelect = self.select ?? true

		await PressQueue.run {
			let activity = Activity<RuvoActivityAttributes>.activities.first { $0.id == activityId }
			var state = activity?.content.state
			var actions = state?.actions ?? []
			let current = actions.first { $0.id == actionId }
			// 今の内容にボタンがなければ、押した表示の値を使う。推測はしない。
			let selected = current.map { !($0.selected ?? false) } ?? drawnSelect

			// 表示の更新より先に保存し、途中で止められても押下を失わない。
			RuvoActionStore.shared.add("liveActivities", [
				"activityId": activityId, "name": activity?.attributes.name ?? drawnName,
				"actionId": actionId, "selected": selected,
			])

			// 古い表示のボタンで、今ある他の選択を消さない。
			guard let activity = activity, current != nil else {
				return
			}

			for index in actions.indices {
				actions[index].selected = actions[index].id == actionId && selected
			}

			state?.actions = actions

			if let state = state {
				await activity.update(ActivityContent(
					state: state, staleDate: activity.content.staleDate,
					relevanceScore: activity.content.relevanceScore))
			}
		}

		return .result()
	}
}

/// ウィジェットのボタン。押したことを保存して JS に渡す。表示は JS が送り直す。
@available(iOS 17.0, *)
struct RuvoWidgetActionIntent: LiveActivityIntent {
	static var title: LocalizedStringResource = "Widget button"
	static var isDiscoverable: Bool = false

	@Parameter(title: "Widget") var widget: String
	@Parameter(title: "Action") var actionId: String

	init() {}

	init(widget: String, actionId: String) {
		self.widget = widget
		self.actionId = actionId
	}

	func perform() async throws -> some IntentResult {
		RuvoActionStore.shared.add("widgetActions", ["widget": widget, "actionId": actionId])
		return .result()
	}
}
#endif
