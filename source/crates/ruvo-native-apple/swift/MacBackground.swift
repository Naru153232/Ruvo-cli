// macOS のバックグラウンド処理 (NSBackgroundActivityScheduler)。
//
// iOS の Background.swift と同じ手続きとイベントを持つ。アプリが起動している間に、ほかの
// ウィンドウの後ろや最小化した状態でも、OS が選んだ時刻に始まる。予約はアプリの終了で消える。
import Foundation
import IOKit.ps
import Network

/// 一つの種類の予約。
private struct Job {
	let scheduler: NSBackgroundActivityScheduler
	let earliest: Date?
	let network: Bool
	let power: Bool
}

/// 始まって、complete を待っている処理。
private struct Run {
	let completion: NSBackgroundActivityScheduler.CompletionHandler
	let limit: DispatchWorkItem
}

final class BackgroundModule: NativeModule {
	let name = "background"
	private let lock = NSLock()
	private let monitor = NWPathMonitor()
	private var jobs: [String: Job] = [:]
	private var running: [String: Run] = [:]
	private var last = 0

	init() {
		monitor.start(queue: DispatchQueue(label: "dev.ruvo.background.network"))
	}

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		let kind = args.string("kind") ?? ""

		switch method {
		case "schedule":
			guard kind == "refresh" || kind == "processing" else {
				return reply.fail(.invalid)
			}

			schedule(
				kind, args.date("earliest"), after: args.date("earliest")?.timeIntervalSinceNow ?? 0,
				network: args.bool("network") == true, power: args.bool("power") == true
			)
			reply.ok(nil)
		case "cancel":
			guard kind == "refresh" || kind == "processing" else {
				return reply.fail(.invalid)
			}

			forget(kind)
			reply.ok(nil)
		case "cancelAll":
			forget("refresh")
			forget("processing")
			reply.ok(nil)
		case "complete":
			reply.ok(complete(args.string("runId") ?? ""))
		case "pending":
			lock.lock()
			let list = jobs.map { ["kind": $0.key, "earliest": millis($0.value.earliest)] as [String: Any] }
			lock.unlock()
			reply.ok(list)
		default:
			reply.fail(.unavailable)
		}
	}

	/// 予約を消し、まだ始まっていない処理を止める。
	private func forget(_ kind: String) {
		lock.lock()
		let job = jobs.removeValue(forKey: kind)
		lock.unlock()
		job?.scheduler.invalidate()
	}

	/// 同じ種類の予約を置き換える。
	private func schedule(
		_ kind: String, _ earliest: Date?, after delay: TimeInterval, network: Bool, power: Bool
	) {
		let identifier = (Bundle.main.bundleIdentifier ?? "dev.ruvo.app") + "." + kind
		let scheduler = NSBackgroundActivityScheduler(identifier: identifier)

		// 早まって始まらないように、許す幅の半分を先に足しておく。
		scheduler.interval = max(delay, 1) + 1
		scheduler.tolerance = 1
		scheduler.repeats = false
		scheduler.qualityOfService = kind == "refresh" ? .utility : .background
		forget(kind)
		lock.lock()
		jobs[kind] = Job(scheduler: scheduler, earliest: earliest, network: network, power: power)
		lock.unlock()
		scheduler.schedule { [weak self, weak scheduler] completion in
			guard let self = self, let scheduler = scheduler else {
				return completion(.finished)
			}

			self.begin(kind, scheduler, completion)
		}
	}

	/// 条件がそろっていれば始める。そろわなければ、1 分後以降に確かめ直す。
	private func begin(
		_ kind: String, _ scheduler: NSBackgroundActivityScheduler,
		_ completion: @escaping NSBackgroundActivityScheduler.CompletionHandler
	) {
		lock.lock()

		// 置き換えや取り消しの直前に始まったものは捨てる。
		guard let job = jobs[kind], job.scheduler === scheduler else {
			lock.unlock()
			return completion(.finished)
		}

		let ready = (!job.network || monitor.currentPath.status == .satisfied)
			&& (!job.power || Self.onPower()) && Bridge.listening

		if !ready {
			lock.unlock()
			schedule(kind, job.earliest, after: 60, network: job.network, power: job.power)
			return completion(.finished)
		}

		jobs[kind] = nil
		last += 1
		let id = String(last)
		let limit = DispatchWorkItem { [weak self] in
			if self?.complete(id) == true {
				Bridge.emit("background", "expire", ["runId": id])
			}
		}

		running[id] = Run(completion: completion, limit: limit)
		lock.unlock()
		// iOS と同じ目安で、終わりを知らせない処理を打ち切る。
		DispatchQueue.global().asyncAfter(deadline: .now() + (kind == "refresh" ? 30 : 600), execute: limit)
		Bridge.emit("background", "run", ["runId": id, "kind": kind])
	}

	/// OS に終わりを伝える。知らない番号なら false。
	private func complete(_ id: String) -> Bool {
		lock.lock()
		let run = running.removeValue(forKey: id)
		lock.unlock()
		run?.limit.cancel()
		run?.completion(.finished)
		return run != nil
	}

	/// 電源につながっているか。電池のない Mac は常につながっている。
	private static func onPower() -> Bool {
		guard let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
			let source = IOPSGetProvidingPowerSourceType(info)?.takeUnretainedValue()
		else {
			return true
		}

		return source as String == kIOPSACPowerValue
	}
}
