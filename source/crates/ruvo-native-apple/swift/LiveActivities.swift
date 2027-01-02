// ライブアクティビティ (ロック画面と Dynamic Island) の開始、更新、終了。
// 表示は widgets の拡張機能に入る LiveActivityViews.swift が受け持つ。
import ActivityKit
import Foundation

/// ボタンの指定を読む。4 個まで、id は重ねない。誤りなら nil。
@available(iOS 16.1, *)
private func actions(_ value: Any?) -> [RuvoActivityAttributes.Action]? {
	guard let list = value as? [Any], list.count <= 4 else {
		return nil
	}

	var result: [RuvoActivityAttributes.Action] = []

	for item in list.map({ Args(value: $0) }) {
		guard let id = item.string("id"), !id.isEmpty, let label = item.string("label"),
			!result.contains(where: { $0.id == id })
		else {
			return nil
		}

		result.append(RuvoActivityAttributes.Action(
			id: id, label: label, symbol: item.string("symbol"), tint: item.string("tint"),
			selected: item.bool("selected")))
	}

	return result
}

/// 引数から表示内容を作る。title は必須。
@available(iOS 16.1, *)
private func state(_ args: Args) -> RuvoActivityAttributes.ContentState? {
	guard let title = args.string("title"), !title.isEmpty else {
		return nil
	}

	let progress = args.double("progress").map { min(max($0, 0), 1) }
	let buttons = args["actions"].map { actions($0) }

	if case .some(.none) = buttons {
		return nil
	}

	return RuvoActivityAttributes.ContentState(
		title: title, subtitle: args.string("subtitle"), value: args.string("value"),
		progress: progress, endsAt: args.date("endsAt"), symbol: args.string("symbol"),
		tint: args.string("tint"), actions: buttons ?? nil, staleTitle: args.string("staleTitle"),
		staleSubtitle: args.string("staleSubtitle"))
}

@available(iOS 16.1, *)
private func encode(_ state: RuvoActivityAttributes.ContentState) -> [String: Any] {
	let buttons: [[String: Any]] = (state.actions ?? []).map { action in
		return [
			"id": action.id, "label": action.label, "symbol": action.symbol ?? NSNull(),
			"tint": action.tint ?? NSNull(), "selected": action.selected ?? false,
		]
	}

	return [
		"title": state.title, "subtitle": state.subtitle ?? NSNull(), "value": state.value ?? NSNull(),
		"progress": state.progress ?? NSNull(), "endsAt": millis(state.endsAt),
		"symbol": state.symbol ?? NSNull(), "tint": state.tint ?? NSNull(),
		"staleTitle": state.staleTitle ?? NSNull(), "staleSubtitle": state.staleSubtitle ?? NSNull(),
		"actions": buttons,
	]
}

/// SDK が公開する状態名だけを渡す。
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
		return "pending"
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
			// ボタンの出来事は端末に保存したものから渡すので、別の送り口を使う。
			if args.string("name") == "action" {
				RuvoActionStore.shared.open("liveActivities") { Bridge.emit("liveActivities", "action", $0) }
				return reply.ok(nil)
			}

			return events.listen(args, reply)
		}

		if method == "completeAction" {
			guard let id = args.string("eventId") else {
				return reply.fail(.invalid)
			}

			return reply.ok(RuvoActionStore.shared.complete(id))
		}

		// 内容の指定に ActivityContent を使うため、iOS 16.2 以上に限る。
		guard #available(iOS 16.2, *) else {
			return reply.fail(.unavailable)
		}

		switch method {
		case "available":
			reply.ok(ActivityAuthorizationInfo().areActivitiesEnabled)
		case "canSchedule":
			reply.ok(canSchedule())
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

	/// 開始時刻を予約できる版か。利用者が許していないときも false。
	@available(iOS 16.2, *)
	private func canSchedule() -> Bool {
		#if compiler(>=6.2)
		if #available(iOS 26.0, *) {
			return ActivityAuthorizationInfo().areActivitiesEnabled
		}
		#endif

		return false
	}

	/// 予約して始める。alert は OS の決まりで必須。予約できない版では unavailable。
	@available(iOS 16.2, *)
	private func request(
		_ attributes: RuvoActivityAttributes,
		_ content: ActivityContent<RuvoActivityAttributes.ContentState>, _ args: Args
	) throws -> Activity<RuvoActivityAttributes> {
		let pushType: PushType? = args.bool("push") == true ? .token : nil

		guard let start = args.date("startsAt") else {
			return try Activity.request(attributes: attributes, content: content, pushType: pushType)
		}

		let alert = args.object("alert")

		guard let title = alert.string("title") else {
			throw NativeError.invalid
		}

		#if compiler(>=6.2)
		if #available(iOS 26.0, *) {
			let config = AlertConfiguration(
				title: LocalizedStringResource(stringLiteral: title),
				body: LocalizedStringResource(stringLiteral: alert.string("body") ?? ""), sound: .default)

			return try Activity.request(
				attributes: attributes, content: content, pushType: pushType, style: .standard,
				alertConfiguration: config, start: start)
		}
		#endif

		throw NativeError.unavailable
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
			let activity = try request(attributes, initial, args)

			watch(activity)
			reply.ok(["id": activity.id])
		} catch let error as ActivityAuthorizationError {
			switch error {
			case .targetMaximumExceeded, .globalMaximumExceeded:
				// 同時に出せる数の上限。予約中のものも数に入る。
				reply.fail(.busy)
			case .denied:
				reply.fail(.denied)
			case .attributesTooLarge:
				reply.fail(.tooLarge)
			default:
				reply.fail(.unavailable)
			}
		} catch {
			reply.fail(error)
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

		// 予約中のものは、まだ出ていないので、ロック画面に残さず取り消す。
		if args.string("dismissal") == "immediate" || phase(activity.activityState) == "pending" {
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
