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

	/// 今の通信状態を一度だけ調べる。
	private func connectivity(_ reply: Reply) {
		let probe = NWPathMonitor()

		probe.pathUpdateHandler = { path in
			probe.cancel()
			reply.ok(Self.describe(path))
		}
		probe.start(queue: DispatchQueue.global(qos: .utility))
	}

	/// 通信状態の変化を通知し始める。監視の停止は購読を管理する側が受け持つ。
	static func watchConnectivity() -> NWPathMonitor {
		let monitor = NWPathMonitor()

		monitor.pathUpdateHandler = { path in
			Bridge.emit("system", "connectivity", Self.describe(path))
		}
		monitor.start(queue: DispatchQueue.global(qos: .utility))
		return monitor
	}
}
