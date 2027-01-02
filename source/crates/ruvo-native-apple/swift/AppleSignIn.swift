// Apple でサインインのボタンと依頼。ruvo/apple-sign-in が使う。
//
// 結果の値は秘密なので、TS に渡すだけで、記録や保存はしない。
import AuthenticationServices
import UIKit

/// TS から届くボタンの値。
private struct SignInProps: Decodable, Equatable {
	let scopes: [String]
	let nonce: String?
	let type: String?
	let variant: String?
	let radius: Double?
	let disabled: Bool?
}

private struct SignInMessage: Decodable {
	let instance: Int
	let props: SignInProps
}

/// ない値を JSON の null にする。
private func orNull(_ value: Any?) -> Any {
	return value ?? NSNull()
}

/// 一回のサインイン。OS の画面が閉じるまで残る。
@MainActor private final class SignInRequest: NSObject, ASAuthorizationControllerDelegate,
	ASAuthorizationControllerPresentationContextProviding
{
	static var current: SignInRequest?

	private let finish: (Result<[String: Any], NativeError>) -> Void

	init(_ finish: @escaping (Result<[String: Any], NativeError>) -> Void) {
		self.finish = finish
		super.init()
	}

	static func start(
		_ scopes: [String], _ nonce: String?,
		_ finish: @escaping (Result<[String: Any], NativeError>) -> Void
	) {
		// 同時に開けるのは一つだけ。
		guard current == nil else {
			return finish(.failure(.busy))
		}

		guard Bridge.scene() != nil else {
			return finish(.failure(.unavailable))
		}

		let request = ASAuthorizationAppleIDProvider().createRequest()
		var wanted: [ASAuthorization.Scope] = []

		if scopes.contains("email") {
			wanted.append(.email)
		}

		if scopes.contains("fullName") {
			wanted.append(.fullName)
		}

		request.requestedScopes = wanted
		request.nonce = nonce

		let controller = ASAuthorizationController(authorizationRequests: [request])
		let item = SignInRequest(finish)

		current = item
		controller.delegate = item
		controller.presentationContextProvider = item
		controller.performRequests()
	}

	private func end(_ result: Result<[String: Any], NativeError>) {
		SignInRequest.current = nil
		finish(result)
	}

	func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
		let windows = Bridge.scene()?.windows ?? []

		return windows.first { $0.isKeyWindow } ?? windows.first ?? ASPresentationAnchor()
	}

	func authorizationController(
		controller: ASAuthorizationController,
		didCompleteWithAuthorization authorization: ASAuthorization
	) {
		guard let found = authorization.credential as? ASAuthorizationAppleIDCredential else {
			return end(.failure(.io))
		}

		let text = { (data: Data?) -> Any in
			orNull(data.flatMap { String(data: $0, encoding: .utf8) })
		}
		let given = found.fullName?.givenName
		let family = found.fullName?.familyName
		// 二回目からは、名前の項目がすべて空で届く。
		let name: Any = given == nil && family == nil
			? NSNull()
			: ["givenName": orNull(given), "familyName": orNull(family)] as [String: Any]

		end(.success([
			"user": found.user,
			"identityToken": text(found.identityToken),
			"authorizationCode": text(found.authorizationCode),
			"email": orNull(found.email),
			"fullName": name,
		]))
	}

	func authorizationController(
		controller: ASAuthorizationController, didCompleteWithError error: Error
	) {
		let isCancelled = (error as? ASAuthorizationError)?.code == .canceled

		end(.failure(isCancelled ? .cancelled : .io))
	}
}

/// 標準のボタンを枠いっぱいに置き、配色が変わったら作り直す入れ物。
private final class SignInButtonView: UIView {
	var props: SignInProps?
	var press: (@MainActor () -> Void)?
	private var button: ASAuthorizationAppleIDButton?

	/// 種類と見た目は後から変えられないので、ボタンごと作り直す。
	func rebuild() {
		guard let props = props else {
			return
		}

		let kind: ASAuthorizationAppleIDButton.ButtonType
		let style: ASAuthorizationAppleIDButton.Style

		switch props.type {
		case "continue": kind = .continue
		case "signUp": kind = .signUp
		default: kind = .signIn
		}

		switch props.variant {
		case "black": style = .black
		case "white": style = .white
		case "outline": style = .whiteOutline
		default: style = traitCollection.userInterfaceStyle == .dark ? .white : .black
		}

		let made = ASAuthorizationAppleIDButton(
			authorizationButtonType: kind, authorizationButtonStyle: style
		)

		if let radius = props.radius {
			made.cornerRadius = CGFloat(radius)
		}

		made.isEnabled = props.disabled != true
		made.frame = bounds
		made.autoresizingMask = [.flexibleWidth, .flexibleHeight]
		made.addTarget(self, action: #selector(pressed), for: .touchUpInside)
		button?.removeFromSuperview()
		addSubview(made)
		button = made
	}

	@objc private func pressed() {
		press?()
	}

	override func traitCollectionDidChange(_ previous: UITraitCollection?) {
		super.traitCollectionDidChange(previous)

		if traitCollection.userInterfaceStyle != previous?.userInterfaceStyle {
			rebuild()
		}
	}
}

/// ボタン一つと、結果を TS に知らせる受け口。
@MainActor final class RuvoAppleSignInBox: ViewBox {
	private var view: SignInButtonView?

	nonisolated init() {}

	func update(_ data: Data) -> AnyObject? {
		guard let message = try? JSONDecoder().decode(SignInMessage.self, from: data) else {
			return view
		}

		let shown = view ?? SignInButtonView(frame: .zero)
		let props = message.props
		let instance = message.instance

		view = shown
		shown.press = {
			SignInRequest.start(props.scopes, props.nonce) { result in
				switch result {
				case .success(let value):
					Bridge.emit("appleSignIn", "v\(instance)_signIn", value)
				case .failure(let error):
					Bridge.emit("appleSignIn", "v\(instance)_error", signInCode(error))
				}
			}
		}

		if shown.props != props {
			shown.props = props
			shown.rebuild()
		}

		return shown
	}
}

/// TS の DeviceError.code と同じ名前。
private func signInCode(_ error: NativeError) -> String {
	switch error {
	case .cancelled: return "cancelled"
	case .busy: return "busy"
	case .unavailable: return "unavailable"
	default: return "io"
	}
}

/// ボタンを使わない依頼と、前の利用者の状態の確認。
final class AppleSignInModule: NativeModule {
	let name = "appleSignIn"

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "signIn":
			MainActor.assumeIsolated {
				SignInRequest.start(args.strings("scopes") ?? [], args.string("nonce")) { result in
					switch result {
					case .success(let value): reply.ok(value)
					case .failure(let error): reply.fail(error)
					}
				}
			}
		case "state":
			guard let user = args.string("user"), !user.isEmpty else {
				return reply.fail(.invalid)
			}

			ASAuthorizationAppleIDProvider().getCredentialState(forUserID: user) { state, error in
				// 照会に失敗したときの状態は使わない。通信の失敗を資格の失効と区別する。
				guard error == nil else {
					return reply.fail(.io)
				}

				switch state {
				case .authorized: reply.ok("authorized")
				case .revoked: reply.ok("revoked")
				case .notFound: reply.ok("notFound")
				case .transferred: reply.ok("transferred")
				@unknown default: reply.fail(.io)
				}
			}
		default:
			reply.fail(.invalid)
		}
	}
}
