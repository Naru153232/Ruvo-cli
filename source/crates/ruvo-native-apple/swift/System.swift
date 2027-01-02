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

	/// この OS に固有の操作と、未対応の手続きへの応答を処理する。
	func runPlatform(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "battery":
			UIDevice.current.isBatteryMonitoringEnabled = true
			reply.ok(battery())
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
		case "appIcon":
			reply.ok([
				"supported": !alternateIcons.isEmpty,
				"name": (UIApplication.shared.alternateIconName as Any?) ?? NSNull(),
			])
		case "setAppIcon":
			setAppIcon(args, reply)
		case "setIdleTimer":
			UIApplication.shared.isIdleTimerDisabled = args.bool("disabled") == true
			reply.ok(nil)
		default:
			reply.fail(.invalid)
		}
	}

	/// この端末用に同梱した別のアイコンを調べる。開発用アプリでは切り替えられない。
	private var alternateIcons: [String: Any] {
		guard UIApplication.shared.supportsAlternateIcons, let info = Bundle.main.infoDictionary else {
			return [:]
		}

		let pad = UIDevice.current.userInterfaceIdiom == .pad ? info["CFBundleIcons~ipad"] : nil
		let icons = (pad ?? info["CFBundleIcons"]) as? [String: Any]

		return icons?["CFBundleAlternateIcons"] as? [String: Any] ?? [:]
	}

	/// 登録名か明示的な null だけを受け付け、引数の誤りで既定のアイコンに戻さない。
	private func setAppIcon(_ args: Args, _ reply: Reply) {
		guard let value = (args.value as? [String: Any])?["name"], value is String || value is NSNull else {
			return reply.fail(.invalid)
		}

		let icons = alternateIcons
		let name = value as? String

		guard !icons.isEmpty else {
			return reply.fail(.unavailable)
		}

		if let name = name, icons[name] == nil {
			return reply.fail(.invalid)
		}

		UIApplication.shared.setAlternateIconName(name) { error in
			if error == nil {
				reply.ok(nil)
			} else {
				reply.fail(.invalid)
			}
		}
	}

	/// 検査した URL を OS に渡し、開けたかを返す。
	func open(_ text: String, _ reply: Reply) {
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

	/// 端末の機種、OS、言語と地域を返す。
	func device() -> [String: Any] {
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

	/// 電池の残量と充電状態を返す。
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

	/// 指定した状態の変化をイベントで知らせ始める。
	func watch(_ topic: String, _ reply: Reply) {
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
			monitor = Self.watchConnectivity()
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

	/// 現在の出力先にイヤホンやヘッドホンが含まれるか調べる。
	private static func headphones() -> Bool {
		let kinds: [AVAudioSession.Port] = [.headphones, .bluetoothA2DP, .bluetoothHFP, .bluetoothLE]

		return AVAudioSession.sharedInstance().currentRoute.outputs.contains { kinds.contains($0.portType) }
	}

	/// 指定した状態の通知を止め、監視に使った参照を手放す。
	func unwatch(_ topic: String) {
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
}
