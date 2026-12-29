// 端末とアプリの状態: 電池、省電力、温度、画面の明るさ、通信状態、アイコンの切り替え、設定を開く。
// 変化の通知には、イヤホン、画面の撮影、音量、近接も含む。
import AVFoundation
import Network
import UIKit

final class SystemModule: NativeModule {
	let name = "system"
	private var observers: [String: [NSObjectProtocol]] = [:]
	private var monitor: NWPathMonitor?
	private var volume: NSKeyValueObservation?

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		// UIKit の値はメインスレッドで読む。
		DispatchQueue.main.async {
			self.run(method, args, reply)
		}
	}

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
		case "battery":
			UIDevice.current.isBatteryMonitoringEnabled = true
			reply.ok(battery())
		case "power":
			reply.ok(power())
		case "watch":
			watch(args.string("topic") ?? "", reply)
		case "unwatch":
			unwatch(args.string("topic") ?? "")
			reply.ok(nil)
		case "connectivity":
			connectivity(reply)
		case "brightness":
			reply.ok(Double(Bridge.scene()?.screen.brightness ?? UIScreen.main.brightness))
		case "setBrightness":
			guard let value = args.double("value") else {
				return reply.fail(.invalid)
			}

			(Bridge.scene()?.screen ?? UIScreen.main).brightness = CGFloat(min(max(value, 0), 1))
			reply.ok(nil)
		case "openSettings":
			open(UIApplication.openSettingsURLString, reply)
		case "openURL":
			let text = args.string("url") ?? ""
			let scheme = URL(string: text)?.scheme?.lowercased() ?? ""

			// ほかのアプリを開く経路だけを許し、このアプリ内の経路は Router に任せる。
			guard ["https", "http", "mailto", "tel", "sms", "facetime", "maps", "itms-apps"].contains(scheme) else {
				return reply.fail(.invalid)
			}

			open(text, reply)
		case "appIcon":
			reply.ok([
				"supported": UIApplication.shared.supportsAlternateIcons,
				"name": (UIApplication.shared.alternateIconName as Any?) ?? NSNull(),
			])
		case "setAppIcon":
			guard UIApplication.shared.supportsAlternateIcons else {
				return reply.fail(.unavailable)
			}

			UIApplication.shared.setAlternateIconName(args.string("name")) { error in
				if error == nil {
					reply.ok(nil)
				} else {
					reply.fail(.invalid)
				}
			}
		case "setIdleTimer":
			UIApplication.shared.isIdleTimerDisabled = args.bool("disabled") == true
			reply.ok(nil)
		default:
			reply.fail(.invalid)
		}
	}

	private func open(_ text: String, _ reply: Reply) {
		guard let url = URL(string: text) else {
			return reply.fail(.invalid)
		}

		UIApplication.shared.open(url, options: [:]) { opened in
			if opened {
				reply.ok(nil)
			} else {
				reply.fail(.unavailable)
			}
		}
	}

	private func device() -> [String: Any] {
		let current = UIDevice.current
		let idiom: String

		switch current.userInterfaceIdiom {
		case .phone:
			idiom = "phone"
		case .pad:
			idiom = "pad"
		case .mac:
			idiom = "mac"
		case .tv:
			idiom = "tv"
		case .carPlay:
			idiom = "carPlay"
		default:
			idiom = "unknown"
		}

		var machine = utsname()

		uname(&machine)
		let model = withUnsafeBytes(of: &machine.machine) { bytes in
			String(decoding: bytes.prefix { $0 != 0 }, as: UTF8.self)
		}

		return [
			"model": current.model,
			"modelIdentifier": model,
			"systemName": current.systemName,
			"systemVersion": current.systemVersion,
			"idiom": idiom,
			"locale": Locale.current.identifier,
			"languages": Locale.preferredLanguages,
			"timeZone": TimeZone.current.identifier,
			"isSimulator": ProcessInfo.processInfo.environment["SIMULATOR_DEVICE_NAME"] != nil,
		]
	}

	private func battery() -> [String: Any] {
		let current = UIDevice.current
		let state: String

		switch current.batteryState {
		case .unplugged:
			state = "unplugged"
		case .charging:
			state = "charging"
		case .full:
			state = "full"
		default:
			state = "unknown"
		}

		return ["level": current.batteryLevel < 0 ? NSNull() : Double(current.batteryLevel), "state": state]
	}

	private func power() -> [String: Any] {
		let thermal: String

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

		return ["lowPowerMode": ProcessInfo.processInfo.isLowPowerModeEnabled, "thermalState": thermal]
	}

	/// 変化をイベントで知らせ始める。topic は battery、power、connectivity。
	private func watch(_ topic: String, _ reply: Reply) {
		guard observers[topic] == nil else {
			return reply.ok(nil)
		}

		let center = NotificationCenter.default

		switch topic {
		case "battery":
			UIDevice.current.isBatteryMonitoringEnabled = true
			let send: (Notification) -> Void = { [weak self] _ in
				guard let self = self else {
					return
				}

				Bridge.emit("system", "battery", self.battery())
			}

			Bridge.emit("system", "battery", battery())
			observers[topic] = [
				center.addObserver(forName: UIDevice.batteryLevelDidChangeNotification, object: nil, queue: .main, using: send),
				center.addObserver(forName: UIDevice.batteryStateDidChangeNotification, object: nil, queue: .main, using: send),
			]
		case "power":
			let send: (Notification) -> Void = { [weak self] _ in
				guard let self = self else {
					return
				}

				Bridge.emit("system", "power", self.power())
			}

			Bridge.emit("system", "power", power())
			observers[topic] = [
				center.addObserver(forName: .NSProcessInfoPowerStateDidChange, object: nil, queue: .main, using: send),
				center.addObserver(forName: ProcessInfo.thermalStateDidChangeNotification, object: nil, queue: .main, using: send),
			]
		case "connectivity":
			let monitor = NWPathMonitor()

			monitor.pathUpdateHandler = { path in
				Bridge.emit("system", "connectivity", Self.describe(path))
			}
			monitor.start(queue: DispatchQueue.global(qos: .utility))
			self.monitor = monitor
			observers[topic] = []
		case "brightness":
			observe(topic, [UIScreen.brightnessDidChangeNotification]) {
				Double(Bridge.scene()?.screen.brightness ?? UIScreen.main.brightness)
			}
		case "headphones":
			observe(topic, [AVAudioSession.routeChangeNotification]) {
				["connected": Self.headphones()]
			}
		case "screenshot":
			// 出来事なので、始めた時点の値は送らない。
			observers[topic] = [
				center.addObserver(forName: UIApplication.userDidTakeScreenshotNotification, object: nil, queue: .main) { _ in
					Bridge.emit("system", "screenshot", nil)
				},
			]
		case "proximity":
			UIDevice.current.isProximityMonitoringEnabled = true
			observe(topic, [UIDevice.proximityStateDidChangeNotification]) {
				["near": UIDevice.current.proximityState]
			}
		case "volume":
			let session = AVAudioSession.sharedInstance()

			Self.activate(session)
			Bridge.emit("system", "volume", Double(session.outputVolume))
			volume = session.observe(\.outputVolume) { session, _ in
				Bridge.emit("system", "volume", Double(session.outputVolume))
			}
			observers[topic] = []
		default:
			return reply.fail(.invalid)
		}

		reply.ok(nil)
	}

	/// 今の値を送ってから、通知のたびに読み直して送る。
	private func observe(_ topic: String, _ names: [Notification.Name], _ current: @escaping () -> Any) {
		Bridge.emit("system", topic, current())
		observers[topic] = names.map { name in
			NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
				Bridge.emit("system", topic, current())
			}
		}
	}

	/// 音量の変化は、オーディオの設定が有効な間だけ届く。ほかのアプリの音を止めずに有効にする。
	private static func activate(_ session: AVAudioSession) {
		// 初めの種類 (soloAmbient) は、有効にするとほかのアプリの音を止める。
		if session.category == .soloAmbient {
			try? session.setCategory(.ambient, options: .mixWithOthers)
		}

		// アプリが再生用に決めた種類は変えない。ほかの音があれば、再生が始まって有効になるのを待つ。
		if session.category == .ambient || !session.isOtherAudioPlaying {
			try? session.setActive(true)
		}
	}

	private static func headphones() -> Bool {
		let kinds: [AVAudioSession.Port] = [.headphones, .bluetoothA2DP, .bluetoothHFP, .bluetoothLE]

		return AVAudioSession.sharedInstance().currentRoute.outputs.contains { kinds.contains($0.portType) }
	}

	private func unwatch(_ topic: String) {
		for observer in observers.removeValue(forKey: topic) ?? [] {
			NotificationCenter.default.removeObserver(observer)
		}

		if topic == "proximity" {
			UIDevice.current.isProximityMonitoringEnabled = false
		}

		if topic == "volume" {
			volume?.invalidate()
			volume = nil
		}

		if topic == "connectivity" {
			monitor?.cancel()
			monitor = nil
		}
	}

	private static func describe(_ path: NWPath) -> [String: Any] {
		var kinds: [String] = []

		for (type, name) in [(NWInterface.InterfaceType.wifi, "wifi"), (.cellular, "cellular"), (.wiredEthernet, "wired")] where path.usesInterfaceType(type) {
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
}
