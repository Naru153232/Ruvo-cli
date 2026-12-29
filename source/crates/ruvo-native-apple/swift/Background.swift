// バックグラウンドでの更新と処理 (BGTaskScheduler)。
//
// 識別子は「アプリの識別子.refresh」と「アプリの識別子.processing」の二つで、CLI が
// Info.plist の BGTaskSchedulerPermittedIdentifiers に書き、起動の途中ですべて登録する。OS が処理を始めたら "background" の "run" イベントを送り、アプリが
// complete を呼ぶまで待つ。画面のない起動では JS が動いていないので、すぐに終える。
import BackgroundTasks
import Foundation

final class BackgroundModule: NativeModule {
	let name = "background"
	private let lock = NSLock()
	private var running: [String: BGTask] = [:]
	private var last = 0

	func launch() {
		let ids = Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String] ?? []

		for id in ids {
			BGTaskScheduler.shared.register(forTaskWithIdentifier: id, using: nil) { [weak self] task in
				self?.run(task)
			}
		}
	}

	/// OS が始めた処理をアプリに知らせる。
	private func run(_ task: BGTask) {
		guard Bridge.listening else {
			task.setTaskCompleted(success: false)
			return
		}

		lock.lock()
		last += 1
		let run = String(last)
		running[run] = task
		lock.unlock()

		task.expirationHandler = { [weak self] in
			Bridge.emit("background", "expire", ["runId": run])
			self?.complete(run, success: false)
		}
		Bridge.emit("background", "run", [
			"runId": run, "kind": task is BGProcessingTask ? "processing" : "refresh",
		])
	}

	@discardableResult
	private func complete(_ run: String, success: Bool) -> Bool {
		lock.lock()
		let task = running.removeValue(forKey: run)
		lock.unlock()
		task?.setTaskCompleted(success: success)
		return task != nil
	}

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "schedule":
			schedule(args, reply)
		case "cancel":
			guard let id = identifier(args.string("kind")) else {
				return reply.fail(.invalid)
			}

			BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: id)
			reply.ok(nil)
		case "cancelAll":
			BGTaskScheduler.shared.cancelAllTaskRequests()
			reply.ok(nil)
		case "complete":
			reply.ok(complete(args.string("runId") ?? "", success: args.bool("success") != false))
		case "pending":
			BGTaskScheduler.shared.getPendingTaskRequests { requests in
				reply.ok(requests.map { ["kind": $0 is BGProcessingTaskRequest ? "processing" : "refresh", "earliest": millis($0.earliestBeginDate)] })
			}
		default:
			reply.fail(.invalid)
		}
	}

	/// 種類から識別子を作る。Info.plist に書かれていなければ nil。
	private func identifier(_ kind: String?) -> String? {
		guard let kind = kind, kind == "refresh" || kind == "processing", let bundle = Bundle.main.bundleIdentifier else {
			return nil
		}

		let id = bundle + "." + kind
		let permitted = Bundle.main.object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String] ?? []

		return permitted.contains(id) ? id : nil
	}

	/// 次の実行を予約する。実際に始める時刻は OS が決める。
	private func schedule(_ args: Args, _ reply: Reply) {
		guard let id = identifier(args.string("kind")) else {
			return reply.fail(.invalid)
		}

		let request: BGTaskRequest

		if args.string("kind") == "processing" {
			let processing = BGProcessingTaskRequest(identifier: id)

			processing.requiresNetworkConnectivity = args.bool("network") == true
			processing.requiresExternalPower = args.bool("power") == true
			request = processing
		} else {
			request = BGAppRefreshTaskRequest(identifier: id)
		}

		request.earliestBeginDate = args.date("earliest")

		do {
			try BGTaskScheduler.shared.submit(request)
			reply.ok(nil)
		} catch let error as BGTaskScheduler.Error {
			switch error.code {
			case .notPermitted:
				reply.fail(.denied)
			case .tooManyPendingTaskRequests:
				reply.fail(.busy)
			default:
				reply.fail(.unavailable)
			}
		} catch {
			reply.fail(.io)
		}
	}
}
