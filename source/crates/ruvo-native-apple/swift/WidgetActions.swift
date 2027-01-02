// ウィジェットのボタンの出来事を、TS (ruvo/widget-actions) に渡す。
import Foundation

final class WidgetActionsModule: NativeModule {
	let name = "widgetActions"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "listen":
			RuvoActionStore.shared.open("widgetActions") { Bridge.emit("widgetActions", "action", $0) }
			reply.ok(nil)
		case "completeAction":
			guard let id = args.string("eventId") else {
				return reply.fail(.invalid)
			}

			reply.ok(RuvoActionStore.shared.complete(id))
		default:
			reply.fail(.invalid)
		}
	}
}
