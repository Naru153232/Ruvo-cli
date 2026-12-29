// カレンダーの予定とリマインダーの読み書き。
import EventKit
import UIKit

/// 色を #rrggbb にする。
private func hex(_ color: CGColor?) -> String {
	guard let color = color, let parts = color.converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil)?.components, parts.count >= 3 else {
		return "#000000"
	}

	let value = parts.prefix(3).map { Int(($0 * 255).rounded()) }

	return String(format: "#%02x%02x%02x", value[0], value[1], value[2])
}

final class CalendarModule: NativeModule {
	let name = "calendar"
	private let store = EKEventStore()

	/// 予定やリマインダーを読み書きする手続きは、まだ尋ねていなければ先に許可を求める。
	func call(_ method: String, _ args: Args, _ reply: Reply) {
		let events = ["events", "createEvent", "updateEvent", "removeEvent"]
		let reminders = ["reminders", "createReminder", "updateReminder", "removeReminder"]
		let entity: EKEntityType = reminders.contains(method) || args.string("entity") == "reminder" ? .reminder : .event
		let needsAccess = method == "calendars" || events.contains(method) || reminders.contains(method)

		guard needsAccess, EKEventStore.authorizationStatus(for: entity) == .notDetermined else {
			return perform(method, args, reply)
		}

		let answer: (Bool, Error?) -> Void = { granted, _ in
			DispatchQueue.main.async {
				guard reply.isPending else {
					return
				}

				granted ? self.perform(method, args, reply) : reply.fail(.denied)
			}
		}

		if #available(iOS 17.0, *) {
			if entity == .reminder {
				store.requestFullAccessToReminders(completion: answer)
			} else {
				store.requestFullAccessToEvents(completion: answer)
			}
		} else {
			store.requestAccess(to: entity, completion: answer)
		}
	}

	private func perform(_ method: String, _ args: Args, _ reply: Reply) {
		let entity: EKEntityType = args.string("entity") == "reminder" ? .reminder : .event

		switch method {
		case "status":
			reply.ok(permission(EKEventStore.authorizationStatus(for: entity).rawValue, fourth: "writeOnly"))
		case "requestAccess":
			requestAccess(entity, writeOnly: args.bool("writeOnly") == true, reply)
		case "calendars":
			calendars(entity, reply)
		case "events":
			events(args, reply)
		case "createEvent":
			saveEvent(args, reply, existing: nil)
		case "updateEvent":
			saveEvent(args, reply, existing: args.string("id"))
		case "removeEvent":
			removeEvent(args, reply)
		case "reminders":
			reminders(args, reply)
		case "createReminder":
			saveReminder(args, reply, existing: nil)
		case "updateReminder":
			saveReminder(args, reply, existing: args.string("id"))
		case "removeReminder":
			removeReminder(args, reply)
		default:
			reply.fail(.invalid)
		}
	}

	/// iOS 17 からは、読み書きと書き込みだけの許可を分けて求める。
	private func requestAccess(_ entity: EKEntityType, writeOnly: Bool, _ reply: Reply) {
		let finish: (Bool, Error?) -> Void = { granted, _ in reply.ok(granted) }

		if #available(iOS 17.0, *) {
			if entity == .reminder {
				store.requestFullAccessToReminders(completion: finish)
			} else if writeOnly {
				store.requestWriteOnlyAccessToEvents(completion: finish)
			} else {
				store.requestFullAccessToEvents(completion: finish)
			}
		} else {
			store.requestAccess(to: entity, completion: finish)
		}
	}

	/// 読み取りを許されているか。書き込みだけの許可では読めない。
	private func readable(_ entity: EKEntityType) -> Bool {
		return EKEventStore.authorizationStatus(for: entity).rawValue == 3
	}

	private func writable(_ entity: EKEntityType) -> Bool {
		let raw = EKEventStore.authorizationStatus(for: entity).rawValue

		return raw == 3 || (raw == 4 && entity == .event)
	}

	private func calendars(_ entity: EKEntityType, _ reply: Reply) {
		guard readable(entity) else {
			return reply.fail(.denied)
		}

		let fallback = entity == .event ? store.defaultCalendarForNewEvents : store.defaultCalendarForNewReminders()

		reply.ok(store.calendars(for: entity).map { calendar in
			[
				"id": calendar.calendarIdentifier,
				"title": calendar.title,
				"color": hex(calendar.cgColor),
				"writable": calendar.allowsContentModifications,
				"isDefault": calendar.calendarIdentifier == fallback?.calendarIdentifier,
			]
		})
	}

	/// 識別子から書き込み先を選ぶ。なければ既定のカレンダー。
	private func calendar(_ id: String?, _ entity: EKEntityType) -> EKCalendar? {
		if let id = id {
			return store.calendar(withIdentifier: id)
		}

		return entity == .event ? store.defaultCalendarForNewEvents : store.defaultCalendarForNewReminders()
	}

	private func describe(_ event: EKEvent) -> [String: Any] {
		return [
			"id": event.eventIdentifier ?? "",
			"calendarId": event.calendar?.calendarIdentifier ?? "",
			"title": event.title ?? "",
			"start": millis(event.startDate),
			"end": millis(event.endDate),
			"allDay": event.isAllDay,
			"location": event.location ?? NSNull(),
			"notes": event.notes ?? NSNull(),
			"url": event.url?.absoluteString ?? NSNull(),
		]
	}

	/// 期間内の予定を返す。OS の制限で、期間は 4 年以内。
	private func events(_ args: Args, _ reply: Reply) {
		guard readable(.event) else {
			return reply.fail(.denied)
		}

		guard let start = args.date("start"), let end = args.date("end"), end > start else {
			return reply.fail(.invalid)
		}

		let chosen = args.strings("calendarIds")?.compactMap { store.calendar(withIdentifier: $0) }

		DispatchQueue.global(qos: .userInitiated).async {
			let predicate = self.store.predicateForEvents(withStart: start, end: end, calendars: chosen)

			reply.ok(self.store.events(matching: predicate).map(self.describe))
		}
	}

	private func saveEvent(_ args: Args, _ reply: Reply, existing: String?) {
		guard writable(.event) else {
			return reply.fail(.denied)
		}

		let event: EKEvent

		if let id = existing {
			guard let found = store.event(withIdentifier: id) else {
				return reply.fail(.invalid)
			}

			event = found

			// 指定があれば、別のカレンダーへ移す。
			if let calendarId = args.string("calendarId") {
				guard let target = calendar(calendarId, .event) else {
					return reply.fail(.unavailable)
				}

				event.calendar = target
			}
		} else {
			event = EKEvent(eventStore: store)

			guard let target = calendar(args.string("calendarId"), .event) else {
				return reply.fail(.unavailable)
			}

			event.calendar = target
		}

		if let title = args.string("title") {
			event.title = title
		}

		if let start = args.date("start") {
			event.startDate = start
		}

		if let end = args.date("end") {
			event.endDate = end
		}

		if let allDay = args.bool("allDay") {
			event.isAllDay = allDay
		}

		if let location = args.string("location") {
			event.location = location
		}

		if let notes = args.string("notes") {
			event.notes = notes
		}

		if let url = args.string("url") {
			event.url = URL(string: url)
		}

		if let alarms = args["alarms"] as? [NSNumber] {
			event.alarms = alarms.map { EKAlarm(relativeOffset: -$0.doubleValue * 60) }
		}

		guard event.startDate != nil, event.endDate != nil, event.endDate >= event.startDate else {
			return reply.fail(.invalid)
		}

		do {
			try store.save(event, span: .thisEvent, commit: true)
			reply.ok(["id": event.eventIdentifier ?? ""])
		} catch {
			reply.fail(.io)
		}
	}

	private func removeEvent(_ args: Args, _ reply: Reply) {
		guard writable(.event) else {
			return reply.fail(.denied)
		}

		guard let id = args.string("id"), let event = store.event(withIdentifier: id) else {
			return reply.ok(false)
		}

		do {
			try store.remove(event, span: args.bool("future") == true ? .futureEvents : .thisEvent, commit: true)
			reply.ok(true)
		} catch {
			reply.fail(.io)
		}
	}

	private func describe(_ reminder: EKReminder) -> [String: Any] {
		let due = reminder.dueDateComponents.flatMap { Calendar.current.date(from: $0) }

		return [
			"id": reminder.calendarItemIdentifier,
			"calendarId": reminder.calendar?.calendarIdentifier ?? "",
			"title": reminder.title ?? "",
			"due": millis(due),
			"completed": reminder.isCompleted,
			"completedAt": millis(reminder.completionDate),
			"priority": reminder.priority,
			"notes": reminder.notes ?? NSNull(),
		]
	}

	/// 未完了か完了済みのリマインダーを返す。completed がなければすべて。
	private func reminders(_ args: Args, _ reply: Reply) {
		guard readable(.reminder) else {
			return reply.fail(.denied)
		}

		let chosen = args.strings("calendarIds")?.compactMap { store.calendar(withIdentifier: $0) }
		let predicate: NSPredicate

		switch args.bool("completed") {
		case .some(true):
			predicate = store.predicateForCompletedReminders(withCompletionDateStarting: nil, ending: nil, calendars: chosen)
		case .some(false):
			predicate = store.predicateForIncompleteReminders(withDueDateStarting: nil, ending: nil, calendars: chosen)
		case .none:
			predicate = store.predicateForReminders(in: chosen)
		}

		store.fetchReminders(matching: predicate) { found in
			reply.ok((found ?? []).map(self.describe))
		}
	}

	private func saveReminder(_ args: Args, _ reply: Reply, existing: String?) {
		guard writable(.reminder) else {
			return reply.fail(.denied)
		}

		let reminder: EKReminder

		if let id = existing {
			guard let found = store.calendarItem(withIdentifier: id) as? EKReminder else {
				return reply.fail(.invalid)
			}

			reminder = found

			// 指定があれば、別のカレンダーへ移す。
			if let calendarId = args.string("calendarId") {
				guard let target = calendar(calendarId, .reminder) else {
					return reply.fail(.unavailable)
				}

				reminder.calendar = target
			}
		} else {
			reminder = EKReminder(eventStore: store)

			guard let target = calendar(args.string("calendarId"), .reminder) else {
				return reply.fail(.unavailable)
			}

			reminder.calendar = target
		}

		if let title = args.string("title") {
			reminder.title = title
		}

		if let due = args.date("due") {
			reminder.dueDateComponents = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute], from: due)
			reminder.alarms = args.bool("alarm") == true ? [EKAlarm(absoluteDate: due)] : reminder.alarms
		}

		if let notes = args.string("notes") {
			reminder.notes = notes
		}

		if let priority = args.int("priority") {
			reminder.priority = min(max(priority, 0), 9)
		}

		if let completed = args.bool("completed") {
			reminder.isCompleted = completed
		}

		do {
			try store.save(reminder, commit: true)
			reply.ok(["id": reminder.calendarItemIdentifier])
		} catch {
			reply.fail(.io)
		}
	}

	private func removeReminder(_ args: Args, _ reply: Reply) {
		guard writable(.reminder) else {
			return reply.fail(.denied)
		}

		guard let id = args.string("id"), let reminder = store.calendarItem(withIdentifier: id) as? EKReminder else {
			return reply.ok(false)
		}

		do {
			try store.remove(reminder, commit: true)
			reply.ok(true)
		} catch {
			reply.fail(.io)
		}
	}
}
