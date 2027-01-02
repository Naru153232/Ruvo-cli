// ライブアクティビティ (ロック画面と Dynamic Island) の開始、更新、終了。
// 表示は widgets の拡張機能に入る LiveActivityViews.swift が受け持つ。
import ActivityKit
import Foundation

/// 引数から表示内容を作る。title は必須。
@available(iOS 16.1, *)
private func state(_ args: Args) -> RuvoActivityAttributes.ContentState? {
	guard let title = args.string("title"), !title.isEmpty else {
		return nil
	}

	let progress = args.double("progress").map { min(max($0, 0), 1) }

	return RuvoActivityAttributes.ContentState(
		title: title, subtitle: args.string("subtitle"), value: args.string("value"),
		progress: progress, endsAt: args.date("endsAt"), symbol: args.string("symbol"),
		tint: args.string("tint"))
}

@available(iOS 16.1, *)
private func encode(_ state: RuvoActivityAttributes.ContentState) -> [String: Any] {
	return [
		"title": state.title, "subtitle": state.subtitle ?? NSNull(), "value": state.value ?? NSNull(),
		"progress": state.progress ?? NSNull(), "endsAt": millis(state.endsAt),
		"symbol": state.symbol ?? NSNull(), "tint": state.tint ?? NSNull(),
	]
}

/// SDK が公開する状態名だけを渡す。iOS 26 の開始待ちは、従来どおり unknown とする。
@available(iOS 16.1, *)
private func phase(_ state: ActivityState) -> String {
	switch state {
	case .active:
		return "active"
	case .ended:
		return "ended"
	case .dismissed:
		return "dismissed"
	case .stale:
		return "stale"
	#if compiler(>=6.2)
	case .pending:
		return "unknown"
	#endif
	@unknown default:
		return "unknown"
	}
}

final class LiveActivitiesModule: NativeModule {
	let name = "liveActivities"
	/// 変化を見ている活動の識別子。同じ活動を二重に見ない。
	private var watched = Set<String>()
	private let events = HeldEvents("liveActivities")

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		if method == "listen" {
			return events.listen(args, reply)
		}

		// 内容の指定に ActivityContent を使うため、iOS 16.2 以上に限る。
		guard #available(iOS 16.2, *) else {
			return reply.fail(.unavailable)
		}

		switch method {
		case "available":
			reply.ok(ActivityAuthorizationInfo().areActivitiesEnabled)
		case "start":
			start(args, reply)
		case "update":
			update(args, reply)
		case "end":
			end(args, reply)
		case "list":
			reply.ok(Activity<RuvoActivityAttributes>.activities.map { activity in
				["id": activity.id, "name": activity.attributes.name, "state": phase(activity.activityState), "content": encode(activity.content.state)]
			})
		default:
			reply.fail(.invalid)
		}
	}

	func launch() {
		guard #available(iOS 16.2, *) else {
			return
		}

		// アプリが終わっている間に始まった活動 (プッシュでの開始) も見る。
		for activity in Activity<RuvoActivityAttributes>.activities {
			watch(activity)
		}

		if #available(iOS 17.2, *) {
			Task { [events] in
				for await data in Activity<RuvoActivityAttributes>.pushToStartTokenUpdates {
					events.emit("pushToStartToken", key: "", ["token": hexToken(data)])
				}
			}
		}
	}

	/// 状態とプッシュ用トークンの変化を、イベントで知らせる。
	@available(iOS 16.2, *)
	private func watch(_ activity: Activity<RuvoActivityAttributes>) {
		guard watched.insert(activity.id).inserted else {
			return
		}

		let id = activity.id

		Task { [events] in
			for await value in activity.activityStateUpdates {
				events.emit("state", key: id, ["id": id, "state": phase(value)])
			}
		}
		Task { [events] in
			for await data in activity.pushTokenUpdates {
				events.emit("pushToken", key: id, ["id": id, "token": hexToken(data)])
			}
		}
	}

	@available(iOS 16.2, *)
	private func find(_ args: Args) -> Activity<RuvoActivityAttributes>? {
		let id = args.string("id")

		return Activity<RuvoActivityAttributes>.activities.first { $0.id == id }
	}

	@available(iOS 16.2, *)
	private func start(_ args: Args, _ reply: Reply) {
		guard let content = state(args.object("content")), let name = args.string("name") else {
			return reply.fail(.invalid)
		}

		guard ActivityAuthorizationInfo().areActivitiesEnabled else {
			return reply.fail(.denied)
		}

		let attributes = RuvoActivityAttributes(name: name)
		let initial = ActivityContent(state: content, staleDate: args.date("staleDate"), relevanceScore: args.double("relevance") ?? 0)

		do {
			let activity = try Activity.request(
				attributes: attributes, content: initial,
				pushType: args.bool("push") == true ? .token : nil)

			watch(activity)
			reply.ok(["id": activity.id])
		} catch {
			reply.fail(.unavailable)
		}
	}

	@available(iOS 16.2, *)
	private func update(_ args: Args, _ reply: Reply) {
		guard let activity = find(args) else {
			return reply.fail(.invalid)
		}

		guard let content = state(args.object("content")) else {
			return reply.fail(.invalid)
		}

		let next = ActivityContent(state: content, staleDate: args.date("staleDate"), relevanceScore: args.double("relevance") ?? 0)
		let alert = args.object("alert")
		let title = alert.string("title")

		Task {
			if let title = title {
				let body = alert.string("body") ?? ""
				let config = AlertConfiguration(title: LocalizedStringResource(stringLiteral: title), body: LocalizedStringResource(stringLiteral: body), sound: .default)

				await activity.update(next, alertConfiguration: config)
			} else {
				await activity.update(next)
			}

			reply.ok(nil)
		}
	}

	@available(iOS 16.2, *)
	private func end(_ args: Args, _ reply: Reply) {
		guard let activity = find(args) else {
			return reply.ok(false)
		}

		let final = state(args.object("content")).map { ActivityContent(state: $0, staleDate: nil) }
		let policy: ActivityUIDismissalPolicy

		if args.string("dismissal") == "immediate" {
			policy = .immediate
		} else if let date = args.date("dismissAt") {
			policy = .after(date)
		} else {
			policy = .default
		}

		Task {
			await activity.end(final, dismissalPolicy: policy)
			reply.ok(true)
		}
	}
}
