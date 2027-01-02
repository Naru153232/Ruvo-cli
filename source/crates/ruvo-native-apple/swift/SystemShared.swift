// iOS と macOS で共通の端末情報、アプリの版、電力・温度、通信状態の取得。
import Foundation
import Network

extension SystemModule {
	/// UIKit と AppKit に触れる処理をメインスレッドに集める。
	func call(_ method: String, _ args: Args, _ reply: Reply) {
		DispatchQueue.main.async {
			self.run(method, args, reply)
		}
	}

	/// 共通の手続きを処理し、機能や失敗の理由が OS ごとに違うものは各実装に任せる。
	private func run(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "device":
			reply.ok(device())
		case "app":
			let info = Bundle.main.infoDictionary ?? [:]

			reply.ok([
				"identifier": Bundle.main.bundleIdentifier ?? "",
				"version": info["CFBundleShortVersionString"] as? String ?? "",
				"build": info["CFBundleVersion"] as? String ?? "",
			])
		case "power":
			reply.ok(power())
		case "watch":
			watch(args.string("topic") ?? "", reply)
		case "unwatch":
			unwatch(args.string("topic") ?? "")
			reply.ok(nil)
		case "connectivity":
			connectivity(reply)
		case "openURL":
			let text = args.string("url") ?? ""
			let scheme = URL(string: text)?.scheme?.lowercased() ?? ""
			let external = ["https", "http", "mailto", "tel", "sms", "facetime", "maps", "itms-apps"]

			// ほかのアプリを開く経路だけを許し、このアプリ内の経路は Router に任せる。
			guard external.contains(scheme) else {
				return reply.fail(.invalid)
			}

			open(text, reply)
		default:
			runPlatform(method, args, reply)
		}
	}

	/// 省電力モードと温度の状態を SDK の名前で返す。
	func power() -> [String: Any] {
		var low = false
		let thermal: String

		if #available(macOS 12.0, *) {
			low = ProcessInfo.processInfo.isLowPowerModeEnabled
		}

		switch ProcessInfo.processInfo.thermalState {
		case .nominal:
			thermal = "nominal"
		case .fair:
			thermal = "fair"
		case .serious:
			thermal = "serious"
		case .critical:
			thermal = "critical"
		@unknown default:
			thermal = "unknown"
		}

		return ["lowPowerMode": low, "thermalState": thermal]
	}

	/// 1 回の取得と変化の通知で同じ形式の通信状態を返す。
	private static func describe(_ path: NWPath) -> [String: Any] {
		let interfaces: [(NWInterface.InterfaceType, String)] = [
			(.wifi, "wifi"),
			(.cellular, "cellular"),
			(.wiredEthernet, "wired"),
		]
		var kinds: [String] = []

		for (type, name) in interfaces where path.usesInterfaceType(type) {
			kinds.append(name)
		}

		return [
			"connected": path.status == .satisfied,
			"expensive": path.isExpensive,
			"constrained": path.isConstrained,
			"interfaces": kinds,
		]
	}

	/// 開始前の currentPath は使わず、最初の通知で一度だけ返す。
	private func connectivity(_ reply: Reply) {
		guard reply.isPending else {
			return
		}

		let probe = NWPathMonitor()

		// 返事が保留中の間だけ監視を保持する。中止後の通知は捨てる。
		reply.onCancel = { probe.cancel() }
		probe.pathUpdateHandler = { [weak probe, weak reply] path in
			probe?.cancel()
			reply?.ok(Self.describe(path))
		}
		probe.start(queue: .main)
	}

	/// 開始・停止と同じキューで順に通知し、停止した監視からの遅い通知は捨てる。
	func watchConnectivity() {
		monitor?.cancel()
		let active = NWPathMonitor()

		monitor = active
		active.pathUpdateHandler = { [weak self, weak active] path in
			guard let active = active, self?.monitor === active else {
				return
			}
			Bridge.emit("system", "connectivity", Self.describe(path))
		}
		active.start(queue: .main)
	}
}
