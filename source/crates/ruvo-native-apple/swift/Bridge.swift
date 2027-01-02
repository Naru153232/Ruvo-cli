// Ruvo の OS 固有の機能と、Rust の受け口 (src/bridge.rs) をつなぐ。
//
// Rust はメインスレッドから呼ぶ。各機能は結果を任意のスレッドで Reply に渡してよい。
// 引数や結果の中身はログに出さない。
import Foundation

#if canImport(UIKit)
import UIKit
#endif

public typealias DoneFunction = @convention(c) (UInt64, Int32, UnsafePointer<CChar>?) -> Void
public typealias EventFunction = @convention(c) (
	UnsafePointer<CChar>?, UnsafePointer<CChar>?, UnsafePointer<CChar>?
) -> Void

/// SDK の DeviceError.code に対応する失敗。番号は src/bridge.rs の error と合わせる。
enum NativeError: Int32, Error {
	case unavailable = 1
	case denied = 2
	case invalid = 3
	case tooLarge = 4
	case timeout = 5
	case busy = 6
	case cancelled = 7
	case io = 8
	case exists = 9
	case corrupt = 10
}

/// TS から呼べる機能一つ。name は src/lib.rs の MODULES と合わせる。
protocol NativeModule: AnyObject {
	var name: String { get }
	/// 手続きを一つ実行し、必ず一度だけ reply に結果を渡す。
	func call(_ method: String, _ args: Args, _ reply: Reply)
	/// 起動の途中で一度だけ呼ばれる。
	func launch()
}

extension NativeModule {
	func launch() {}
}

/// JSON から読んだ引数。型の合わない値は nil として扱う。
struct Args {
	let value: Any?

	subscript(_ key: String) -> Any? {
		let found = (value as? [String: Any])?[key]

		return found is NSNull ? nil : found
	}

	func string(_ key: String) -> String? {
		return self[key] as? String
	}

	func double(_ key: String) -> Double? {
		return (self[key] as? NSNumber)?.doubleValue
	}

	func int(_ key: String) -> Int? {
		return (self[key] as? NSNumber)?.intValue
	}

	func bool(_ key: String) -> Bool? {
		guard let number = self[key] as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() else {
			return nil
		}

		return number.boolValue
	}

	/// 1970 年からのミリ秒を日時にする。
	func date(_ key: String) -> Date? {
		return double(key).map { Date(timeIntervalSince1970: $0 / 1000) }
	}

	func strings(_ key: String) -> [String]? {
		return self[key] as? [String]
	}

	func object(_ key: String) -> Args {
		return Args(value: self[key] as? [String: Any])
	}
}

/// 日時を JS の Date に渡せるミリ秒にする。
func millis(_ date: Date?) -> Any {
	guard let date = date else {
		return NSNull()
	}

	return (date.timeIntervalSince1970 * 1000).rounded()
}

/// 端末トークンを 16 進の文字列にする。
func hexToken(_ data: Data) -> String {
	return data.map { String(format: "%02x", $0) }.joined()
}

/// 許可の状態を、各フレームワークで共通の番号から名前にする。
func permission(_ raw: Int, fourth: String = "limited") -> String {
	switch raw {
	case 0:
		return "notDetermined"
	case 1:
		return "restricted"
	case 2:
		return "denied"
	case 3:
		return "authorized"
	default:
		return fourth
	}
}

/// 一つの依頼への返事。二度目以降と、取り消し後の返事は捨てる。
final class Reply {
	let id: UInt64
	private let done: DoneFunction
	private let lock = NSLock()
	private var finished = false
	/// 取り消されたときに OS の処理を止める手続き。
	var onCancel: (() -> Void)?

	init(id: UInt64, done: @escaping DoneFunction) {
		self.id = id
		self.done = done
	}

	/// まだ返事をしても取り消されてもいない。
	var isPending: Bool {
		lock.lock()
		defer { lock.unlock() }

		return !finished
	}

	/// 返事を一度だけ許す。
	private func claim() -> Bool {
		lock.lock()
		defer { lock.unlock() }

		if finished {
			return false
		}

		finished = true
		return true
	}

	/// JSON にできる値で完了する。nil は null。
	func ok(_ value: Any?) {
		guard claim() else {
			return
		}

		Bridge.forget(id)
		let wrapped: Any = value ?? NSNull()

		guard JSONSerialization.isValidJSONObject([wrapped]),
			let data = try? JSONSerialization.data(withJSONObject: wrapped, options: [.fragmentsAllowed]),
			let text = String(data: data, encoding: .utf8)
		else {
			done(id, NativeError.corrupt.rawValue, nil)
			return
		}

		text.withCString { done(id, 0, $0) }
	}

	/// 変換を済ませた JSON で完了する。
	func ok(text: String) {
		guard claim() else {
			return
		}

		Bridge.forget(id)
		text.withCString { done(id, 0, $0) }
	}

	/// 固定の種類だけで失敗する。OS のエラー文は渡さない。
	func fail(_ error: NativeError) {
		guard claim() else {
			return
		}

		Bridge.forget(id)
		done(id, error.rawValue, nil)
	}

	/// OS の例外を種類に変える。
	func fail(_ error: Error) {
		fail((error as? NativeError) ?? .io)
	}

	/// 取り消された。返事は Rust 側で捨てるので、ここでは処理を止めるだけ。
	func cancel() {
		guard claim() else {
			return
		}

		let stop = onCancel
		onCancel = nil
		stop?()
	}
}

/// 機能の一覧と、続けて届く値の送り先。
enum Bridge {
	private static let lock = NSLock()
	private static var replies: [UInt64: Reply] = [:]
	private static var event: EventFunction?
	/// 組み込んだ機能。CLI が作る Registry.swift の ruvoModules() から作る。
	static let modules: [String: NativeModule] = {
		var table: [String: NativeModule] = [:]

		for module in ruvoModules() {
			table[module.name] = module
		}

		return table
	}()
	/// APNs の端末トークンを待つ手続き。push の機能が設定する。
	static var pushToken: ((Data?) -> Void)?

	/// 値を受け取る画面があるか。ないときは、続けて届く値を捨てる。
	static var listening: Bool {
		lock.lock()
		defer { lock.unlock() }

		return event != nil
	}

	static func listen(_ function: @escaping EventFunction) {
		lock.lock()
		event = function
		lock.unlock()
	}

	static func remember(_ reply: Reply) {
		lock.lock()
		replies[reply.id] = reply
		lock.unlock()
	}

	static func forget(_ id: UInt64) {
		lock.lock()
		replies[id] = nil
		lock.unlock()
	}

	static func cancel(_ id: UInt64) {
		lock.lock()
		let reply = replies.removeValue(forKey: id)
		lock.unlock()
		reply?.cancel()
	}

	/// 続けて届く値を送る。任意のスレッドから呼んでよい。
	static func emit(_ module: String, _ name: String, _ data: Any?) {
		lock.lock()
		let function = event
		lock.unlock()
		let wrapped: Any = data ?? NSNull()

		guard let function = function,
			JSONSerialization.isValidJSONObject([wrapped]),
			let bytes = try? JSONSerialization.data(withJSONObject: wrapped, options: [.fragmentsAllowed]),
			let text = String(data: bytes, encoding: .utf8)
		else {
			return
		}

		module.withCString { module in
			name.withCString { name in
				text.withCString { text in
					function(module, name, text)
				}
			}
		}
	}

	#if canImport(UIKit)
	/// 前面にある画面。メインスレッドで呼ぶ。
	static func scene() -> UIWindowScene? {
		let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }

		return scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
	}

	/// 画面を重ねて出せる、一番上の表示。メインスレッドで呼ぶ。
	static func presenter() -> UIViewController? {
		let window = scene()?.windows.first { $0.isKeyWindow } ?? scene()?.windows.first
		var top = window?.rootViewController

		while let next = top?.presentedViewController {
			top = next
		}

		return top
	}
	#endif
}

/// TS が受け取り口を登録するまで値を持っておく、続けて届く値の送り口。
///
/// 起動直後の値は、画面と TS ができる前に届く。TS は登録の後に `listen` を呼び、open につながる。
final class HeldEvents {
	private let module: String
	private let lock = NSLock()
	/// 登録が済んだ値の名前。
	private var opened = Set<String>()
	/// 届いた順の値。
	private var held: [(name: String, key: String, data: Any)] = []

	init(_ module: String) {
		self.module = module
	}

	/// 値を送るか、登録されるまで持っておく。同じ key の値は、最後のものだけを残す。
	func emit(_ name: String, key: String, _ data: Any) {
		lock.lock()
		defer { lock.unlock() }

		if opened.contains(name) {
			Bridge.emit(module, name, data)
			return
		}

		held.removeAll { $0.name == name && $0.key == key }
		held.append((name, key, data))
	}

	/// 登録が済んだ。持っていた値を順に送り、以後はすぐに送る。
	func open(_ name: String) {
		lock.lock()
		defer { lock.unlock() }

		opened.insert(name)

		for item in held where item.name == name {
			Bridge.emit(module, name, item.data)
		}

		held.removeAll { $0.name == name }
	}

	/// 済んだ値を、登録の後に送らないようにする。
	func drop(_ name: String, key: String) {
		lock.lock()
		held.removeAll { $0.name == name && $0.key == key }
		lock.unlock()
	}

	/// TS の `listen` の依頼に答える。
	func listen(_ args: Args, _ reply: Reply) {
		guard let name = args.string("name") else {
			return reply.fail(.invalid)
		}

		open(name)
		reply.ok(nil)
	}
}

/// 画面に重ねる部品一つ。CLI が作る Registry.swift の ruvoViews() が作る。
protocol ViewBox: AnyObject {
	/// 届いた JSON を部品に渡し、表示するビューを返す。
	@MainActor func update(_ data: Data) -> AnyObject?

	/// 一時的な非表示ではなく、Rust が部品を破棄するときに後始末する。
	@MainActor func dispose()
}

extension ViewBox {
	/// 親の管理する資源がない部品は、所有している参照の解放だけでよい。
	@MainActor func dispose() {}
}

/// 部品を作る。Rust はメインスレッドから呼ぶ。返した値は ruvo_view_release で解放する。
@_cdecl("ruvo_view_create")
public func ruvoViewCreate(_ module: UnsafePointer<CChar>) -> UnsafeMutableRawPointer? {
	guard let make = ruvoViews()[String(cString: module)] else {
		return nil
	}

	return Unmanaged.passRetained(make() as AnyObject).toOpaque()
}

/// 値を渡して表示を返す。表示は部品が持つので、呼び出し側は保持するか親に加える。
@_cdecl("ruvo_view_update")
public func ruvoViewUpdate(
	_ box: UnsafeMutableRawPointer, _ data: UnsafePointer<CChar>
) -> UnsafeMutableRawPointer? {
	let text = Data(String(cString: data).utf8)

	guard let found = Unmanaged<AnyObject>.fromOpaque(box).takeUnretainedValue() as? ViewBox,
		let view = MainActor.assumeIsolated({ found.update(text) })
	else {
		return nil
	}

	return Unmanaged.passUnretained(view).toOpaque()
}

/// 作成したメインスレッドで親から外し、作成時に保持した参照を一度だけ解放する。
@_cdecl("ruvo_view_release")
public func ruvoViewRelease(_ box: UnsafeMutableRawPointer) {
	MainActor.assumeIsolated {
		let object = Unmanaged<AnyObject>.fromOpaque(box).takeRetainedValue()

		(object as? ViewBox)?.dispose()
	}
}

/// 組み込んだ機能の名前を JSON の配列で返す。解放しない。
@_cdecl("ruvo_native_modules")
public func ruvoNativeModules() -> UnsafePointer<CChar> {
	return namesText
}

private let namesText: UnsafePointer<CChar> = {
	// 画面の部品も、使える機能として知らせる。同じ名前で手続きと部品の両方を持つものもある。
	let names = Set(Bridge.modules.keys).union(ruvoViews().keys).sorted()
	let data = (try? JSONSerialization.data(withJSONObject: names)) ?? Data("[]".utf8)
	let text = String(data: data, encoding: .utf8) ?? "[]"

	return UnsafePointer(strdup(text)!)
}()

/// 依頼を一つ始める。文字列は戻る前に複製する。
@_cdecl("ruvo_native_start")
public func ruvoNativeStart(
	_ id: UInt64,
	_ module: UnsafePointer<CChar>,
	_ method: UnsafePointer<CChar>,
	_ args: UnsafePointer<CChar>,
	_ done: DoneFunction
) {
	let reply = Reply(id: id, done: done)
	let method = String(cString: method)
	let source = Data(String(cString: args).utf8)

	guard let target = Bridge.modules[String(cString: module)] else {
		reply.fail(.unavailable)
		return
	}

	guard let value = try? JSONSerialization.jsonObject(with: source, options: [.fragmentsAllowed]) else {
		reply.fail(.invalid)
		return
	}

	Bridge.remember(reply)
	target.call(method, Args(value: value), reply)
}

@_cdecl("ruvo_native_cancel")
public func ruvoNativeCancel(_ id: UInt64) {
	Bridge.cancel(id)
}

@_cdecl("ruvo_native_listen")
public func ruvoNativeListen(_ function: EventFunction) {
	Bridge.listen(function)
}

/// 起動の途中で、各機能の登録を行う。
@_cdecl("ruvo_native_launch")
public func ruvoNativeLaunch() {
	for module in Bridge.modules.values {
		module.launch()
	}
}

/// アプリの代理が受け取った端末トークンを渡す。failed が 0 以外なら失敗。
@_cdecl("ruvo_native_push_token")
public func ruvoNativePushToken(_ bytes: UnsafePointer<UInt8>?, _ length: Int, _ failed: Int32) {
	let token = failed == 0 && bytes != nil ? Data(bytes: bytes!, count: length) : nil

	Bridge.pushToken?(token)
}
