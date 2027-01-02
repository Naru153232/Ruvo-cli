// 写真ライブラリへの保存と、OS の写真選択画面。
//
// iOS は PHPickerViewController、macOS はファイルの選択画面で画像を選ぶ。
import Photos
import UniformTypeIdentifiers

#if os(iOS)
import PhotosUI
import UIKit
#else
import AppKit
import ImageIO
#endif

/// 一度に返す画像の合計の上限。結果は 4 MiB の JSON に収める。
private let photoBytes = 2_800_000

/// 選択順に処理する 1 枚分。残りの枠に収まると分かってから base64 に変える。
struct SelectedPhoto {
	let name: String
	let width: Int
	let height: Int
	let jpeg: Data
}

/// 1 枚ずつ読み、上限超過、変換失敗、中止のどれかが起きたら次の写真は開かない。
func sendPhotos<Source>(
	_ sources: [Source], to reply: Reply, load: (Source) async -> SelectedPhoto?
) async {
	var remaining = photoBytes * 4 / 3
	var photos: [[String: Any]] = []

	for source in sources {
		guard reply.isPending else {
			return
		}

		guard let photo = await load(source) else {
			return reply.fail(.corrupt)
		}

		guard reply.isPending else {
			return
		}

		// 端数を含む 3 バイトごとに 4 文字使う。上限を超える文字列は作らない。
		guard photo.jpeg.count <= remaining / 4 * 3 else {
			return reply.fail(.tooLarge)
		}

		let encoded = photo.jpeg.base64EncodedString()

		remaining -= encoded.utf8.count
		photos.append([
			"name": photo.name, "type": "image/jpeg",
			"originalWidth": photo.width, "originalHeight": photo.height,
			"data": encoded,
		])
	}

	reply.ok(photos)
}

#if os(iOS)
/// 画像を長辺 limit 以下に縮め、JPEG にする。
private func shrink(_ image: UIImage, limit: CGFloat, quality: CGFloat) -> Data? {
	let longest = max(image.size.width, image.size.height)

	guard longest.isFinite, image.size.width > 0, image.size.height > 0 else {
		return nil
	}

	let scale = longest > limit ? limit / longest : 1
	let size = CGSize(
		width: max((image.size.width * scale).rounded(), 1),
		height: max((image.size.height * scale).rounded(), 1)
	)
	let format = UIGraphicsImageRendererFormat.default()

	format.scale = 1
	let resized = UIGraphicsImageRenderer(size: size, format: format).image { _ in
		image.draw(in: CGRect(origin: .zero, size: size))
	}

	return resized.jpegData(compressionQuality: quality)
}
#else
/// 画像ファイルを読み、向きを直して長辺 limit 以下の JPEG にする。
private func convert(_ url: URL, limit: CGFloat, quality: CGFloat) -> SelectedPhoto? {
	guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
		let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
		let width = (properties[kCGImagePropertyPixelWidth] as? NSNumber)?.intValue,
		let height = (properties[kCGImagePropertyPixelHeight] as? NSNumber)?.intValue
	else {
		return nil
	}

	let thumbnail: [CFString: Any] = [
		kCGImageSourceCreateThumbnailFromImageAlways: true,
		kCGImageSourceCreateThumbnailWithTransform: true,
		kCGImageSourceThumbnailMaxPixelSize: Int(min(limit, CGFloat(max(width, height)))),
	]

	guard let image = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbnail as CFDictionary),
		let canvas = CGContext(
			data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0,
			space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
	else {
		return nil
	}

	let bounds = CGRect(x: 0, y: 0, width: image.width, height: image.height)

	// JPEG は透明を持てないので、白の上に重ねる。
	canvas.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 1))
	canvas.fill(bounds)
	canvas.draw(image, in: bounds)

	let data = NSMutableData()

	guard let opaque = canvas.makeImage(),
		let destination = CGImageDestinationCreateWithData(data, UTType.jpeg.identifier as CFString, 1, nil)
	else {
		return nil
	}

	CGImageDestinationAddImage(destination, opaque, [kCGImageDestinationLossyCompressionQuality: quality] as CFDictionary)

	guard CGImageDestinationFinalize(destination) else {
		return nil
	}

	// 向きが 5 から 8 の写真は、幅と高さが入れ替わる。
	let turned = ((properties[kCGImagePropertyOrientation] as? NSNumber)?.intValue ?? 1) >= 5

	return SelectedPhoto(
		name: url.deletingPathExtension().lastPathComponent,
		width: turned ? height : width,
		height: turned ? width : height,
		jpeg: data as Data
	)
}
#endif

/// 画像として読める中身か。
private func isImage(_ data: Data) -> Bool {
	#if os(iOS)
	return UIImage(data: data) != nil
	#else
	return NSImage(data: data) != nil
	#endif
}

/// 古い選択画面の完了や中止が次の依頼に届かないよう、画面と返事を対で管理する。
struct PhotoSelection {
	typealias Request = (reply: Reply, limit: CGFloat, quality: CGFloat)

	private weak var picker: AnyObject?
	private var request: Request?

	/// 選択中に別の依頼を始めない。
	var busy: Bool { request != nil }

	/// OS が所有する選択画面の寿命は延ばさない。
	mutating func begin(_ picker: AnyObject, _ request: Request) {
		self.picker = picker
		self.request = request
	}

	/// 呼び出し元のホストが破棄された場合など、依頼を指定して止める。
	mutating func cancel(_ reply: Reply) -> Bool {
		guard request?.reply === reply else {
			return false
		}

		self = Self()
		return true
	}

	/// 表示した選択画面自身からの結果だけを一度受け取る。
	mutating func finish(_ picker: AnyObject) -> Request? {
		guard self.picker === picker else {
			return nil
		}

		defer { self = Self() }
		return request
	}
}

final class PhotosModule: NSObject, NativeModule {
	let name = "photos"
	private var picking = PhotoSelection()

	/// 写真ライブラリの機能を開始する。
	func call(_ method: String, _ args: Args, _ reply: Reply) {
		let level: PHAccessLevel = args.string("access") == "addOnly" ? .addOnly : .readWrite

		switch method {
		case "status":
			reply.ok(permission(PHPhotoLibrary.authorizationStatus(for: level).rawValue))
		case "requestAccess":
			PHPhotoLibrary.requestAuthorization(for: level) { status in
				reply.ok(permission(status.rawValue))
			}
		case "save":
			save(args, reply)
		case "pick":
			pick(args, reply)
		default:
			reply.fail(.invalid)
		}
	}

	/// base64 の画像か動画を写真ライブラリに加える。追加だけの許可で足りる。
	private func save(_ args: Args, _ reply: Reply) {
		guard let encoded = args.string("data"), let data = Data(base64Encoded: encoded) else {
			return reply.fail(.invalid)
		}

		let video = args.string("kind") == "video"
		var file: URL?

		if video {
			let name = (args.string("extension") ?? "mp4").filter { $0.isLetter || $0.isNumber }
			let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + "." + name)

			guard (try? data.write(to: url)) != nil else {
				return reply.fail(.io)
			}

			file = url
		} else if !isImage(data) {
			return reply.fail(.invalid)
		}

		var created: String?

		PHPhotoLibrary.shared().performChanges({
			let request = PHAssetCreationRequest.forAsset()

			if let file = file {
				request.addResource(with: .video, fileURL: file, options: nil)
			} else {
				request.addResource(with: .photo, data: data, options: nil)
			}

			created = request.placeholderForCreatedAsset?.localIdentifier
		}) { success, _ in
			if let file = file {
				try? FileManager.default.removeItem(at: file)
			}

			if success {
				reply.ok(["id": created.map { $0 as Any } ?? NSNull()])
			} else {
				let status = PHPhotoLibrary.authorizationStatus(for: .addOnly)
				let denied = status == .denied || status == .restricted

				reply.fail(denied ? .denied : .io)
			}
		}
	}

	#if os(iOS)
	/// OS の選択画面を開く。この画面は写真の許可なしで使え、選んだものだけが渡る。
	private func pick(_ args: Args, _ reply: Reply) {
		let limit = CGFloat(min(max(args.double("maxDimension") ?? 2048, 64), 4096))
		let quality = CGFloat(min(max(args.double("quality") ?? 0.85, 0.1), 1))
		let count = min(max(args.int("limit") ?? 1, 0), 10)

		DispatchQueue.main.async { [self, reply] in
			guard reply.isPending else {
				return
			}

			guard !self.picking.busy, let presenter = Bridge.presenter() else {
				return reply.fail(.busy)
			}

			var configuration = PHPickerConfiguration()

			configuration.filter = .images
			configuration.selectionLimit = count
			let picker = PHPickerViewController(configuration: configuration)

			picker.delegate = self
			self.picking.begin(picker, (reply, limit, quality))
			reply.onCancel = { [weak self, weak picker, weak reply] in
				DispatchQueue.main.async {
					guard let reply = reply, self?.picking.cancel(reply) == true else {
						return
					}

					picker?.delegate = nil
					picker?.dismiss(animated: true)
				}
			}
			presenter.present(picker, animated: true)
		}
	}
	#else
	/// ファイルの選択画面を開く。写真ライブラリの許可は要らず、選んだものだけが渡る。
	private func pick(_ args: Args, _ reply: Reply) {
		let limit = CGFloat(min(max(args.double("maxDimension") ?? 2048, 64), 4096))
		let quality = CGFloat(min(max(args.double("quality") ?? 0.85, 0.1), 1))
		let count = min(max(args.int("limit") ?? 1, 0), 10)

		DispatchQueue.main.async { [self, reply] in
			guard reply.isPending else {
				return
			}

			guard !self.picking.busy else {
				return reply.fail(.busy)
			}

			let panel = NSOpenPanel()

			panel.allowedContentTypes = [.image]
			panel.allowsMultipleSelection = count != 1
			panel.canChooseDirectories = false
			self.picking.begin(panel, (reply, limit, quality))
			reply.onCancel = { [weak self, weak panel, weak reply] in
				DispatchQueue.main.async {
					guard let reply = reply, self?.picking.cancel(reply) == true else {
						return
					}

					panel?.cancel(nil)
				}
			}
			panel.begin { response in
				guard self.picking.finish(panel) != nil else {
					return
				}

				guard response == .OK else {
					return reply.fail(.cancelled)
				}

				let urls = count > 0 ? Array(panel.urls.prefix(count)) : panel.urls

				Task.detached(priority: .userInitiated) {
					await sendPhotos(urls, to: reply) { url in
						autoreleasepool {
							convert(url, limit: limit, quality: quality)
						}
					}
				}
			}
		}
	}
	#endif
}

#if os(iOS)
extension PhotosModule: PHPickerViewControllerDelegate {
	/// 元の画像を同時に複数開かず、受け取った順に縮小して返す。
	func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
		guard let (reply, limit, quality) = picking.finish(picker) else {
			return
		}

		picker.delegate = nil
		picker.dismiss(animated: true)

		if results.isEmpty {
			return reply.fail(.cancelled)
		}

		Task.detached(priority: .userInitiated) {
			await sendPhotos(results, to: reply) { result in
				let provider = result.itemProvider

				let selected: UIImage? = await withCheckedContinuation { continuation in
					provider.loadObject(ofClass: UIImage.self) { object, _ in
						continuation.resume(returning: object as? UIImage)
					}
				}

				return autoreleasepool {
					guard reply.isPending, let image = selected,
						let data = shrink(image, limit: limit, quality: quality)
					else {
						return nil
					}

					return SelectedPhoto(
						name: provider.suggestedName ?? "image",
						width: Int(image.size.width), height: Int(image.size.height),
						jpeg: data
					)
				}
			}
		}
	}
}
#endif
