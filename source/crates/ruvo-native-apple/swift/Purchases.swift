// アプリ内課金 (StoreKit 2)。商品の取得、購入、権利の確認、復元、購読の管理画面。
//
// 確認できた取引だけを返す。内容を渡し終えたら、アプリが finish を呼んで取引を閉じる。
import StoreKit
import UIKit

private func kind(_ type: Product.ProductType) -> String {
	switch type {
	case .consumable:
		return "consumable"
	case .nonConsumable:
		return "nonConsumable"
	case .autoRenewable:
		return "autoRenewable"
	case .nonRenewable:
		return "nonRenewable"
	default:
		return "unknown"
	}
}

private func period(_ value: Product.SubscriptionPeriod) -> [String: Any] {
	let unit: String

	switch value.unit {
	case .day:
		unit = "day"
	case .week:
		unit = "week"
	case .month:
		unit = "month"
	case .year:
		unit = "year"
	@unknown default:
		unit = "unknown"
	}

	return ["unit": unit, "value": value.value]
}

private func describe(_ product: Product) -> [String: Any] {
	var result: [String: Any] = [
		"id": product.id,
		"type": kind(product.type),
		"displayName": product.displayName,
		"description": product.description,
		"displayPrice": product.displayPrice,
		"price": NSDecimalNumber(decimal: product.price).doubleValue,
		"currency": product.priceFormatStyle.currencyCode,
		"familyShareable": product.isFamilyShareable,
	]

	if let subscription = product.subscription {
		var info: [String: Any] = [
			"groupId": subscription.subscriptionGroupID,
			"period": period(subscription.subscriptionPeriod),
		]

		if let offer = subscription.introductoryOffer {
			info["introductoryOffer"] = [
				"displayPrice": offer.displayPrice,
				"period": period(offer.period),
				"periodCount": offer.periodCount,
			]
		}

		result["subscription"] = info
	}

	return result
}

private func describe(_ transaction: Transaction, _ jws: String) -> [String: Any] {
	return [
		"id": String(transaction.id),
		"originalId": String(transaction.originalID),
		"productId": transaction.productID,
		"purchaseDate": millis(transaction.purchaseDate),
		"expirationDate": millis(transaction.expirationDate),
		"revocationDate": millis(transaction.revocationDate),
		"quantity": transaction.purchasedQuantity,
		"ownership": transaction.ownershipType == .familyShared ? "familyShared" : "purchased",
		"upgraded": transaction.isUpgraded,
		"appAccountToken": transaction.appAccountToken?.uuidString ?? NSNull(),
		// 自分のサーバーで確かめるための、署名付きの取引。
		"jws": jws,
	]
}

final class PurchasesModule: NativeModule {
	let name = "purchases"
	private let lock = NSLock()
	/// 取得済みの商品と、まだ閉じていない取引。
	private var products: [String: Product] = [:]
	private var unfinished: [UInt64: Transaction] = [:]
	private var updates: Task<Void, Never>?
	private let events = HeldEvents("purchases")

	/// 起動直後から更新を受け取る。購入の途中で終わった取引や、ほかの端末の購入もここに届く。
	func launch() {
		updates = Task.detached { [weak self] in
			for await result in Transaction.updates {
				guard let self = self, let item = self.verified(result) else {
					continue
				}

				self.events.emit("transaction", key: item["id"] as? String ?? "", item)
			}
		}
	}

	/// 署名を確かめ、未完了の取引として覚える。確かめられない取引は返さない。
	private func verified(_ result: VerificationResult<Transaction>) -> [String: Any]? {
		guard case .verified(let transaction) = result else {
			return nil
		}

		lock.withLock {
			unfinished[transaction.id] = transaction
		}

		return describe(transaction, result.jwsRepresentation)
	}

	func call(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "products":
			load(args.strings("ids") ?? [], reply)
		case "purchase":
			purchase(args, reply)
		case "entitlements":
			entitlements(reply)
		case "listen":
			events.listen(args, reply)
		case "finish":
			finish(args, reply)
		case "restore":
			Task {
				do {
					try await AppStore.sync()
					self.entitlements(reply)
				} catch StoreKitError.userCancelled {
					reply.fail(.cancelled)
				} catch {
					reply.fail(.io)
				}
			}
		case "manageSubscriptions":
			Task { @MainActor in
				guard let scene = Bridge.scene() else {
					return reply.fail(.unavailable)
				}

				do {
					try await AppStore.showManageSubscriptions(in: scene)
					reply.ok(nil)
				} catch {
					reply.fail(.io)
				}
			}
		case "canMakePayments":
			reply.ok(AppStore.canMakePayments)
		default:
			reply.fail(.invalid)
		}
	}

	/// 商品の取得を待つ間と返事を送る間は、ほかの操作のためにロックを空けておく。
	private func load(_ ids: [String], _ reply: Reply) {
		guard !ids.isEmpty, ids.count <= 100 else {
			return reply.fail(.invalid)
		}

		Task {
			do {
				let found = try await Product.products(for: ids)

				self.lock.withLock {
					for product in found {
						self.products[product.id] = product
					}
				}

				reply.ok(found.map(describe))
			} catch {
				reply.fail(.io)
			}
		}
	}

	/// 購入画面を開く。保留 (保護者の承認など) は pending を返し、後で transaction のイベントが届く。
	private func purchase(_ args: Args, _ reply: Reply) {
		guard let id = args.string("id") else {
			return reply.fail(.invalid)
		}

		var options: Set<Product.PurchaseOption> = []

		if let quantity = args.int("quantity"), quantity > 1 {
			options.insert(.quantity(quantity))
		}

		if let token = args.string("appAccountToken").flatMap(UUID.init(uuidString:)) {
			options.insert(.appAccountToken(token))
		}

		Task { @MainActor in
			var product = self.cached(id)

			if product == nil {
				product = try? await Product.products(for: [id]).first
			}

			guard let product = product else {
				return reply.fail(.invalid)
			}

			do {
				let result: Product.PurchaseResult

				if #available(iOS 17.0, *), let scene = Bridge.scene() {
					result = try await product.purchase(confirmIn: scene, options: options)
				} else {
					result = try await product.purchase(options: options)
				}

				switch result {
				case .success(let verification):
					guard let item = self.verified(verification) else {
						return reply.fail(.corrupt)
					}

					reply.ok(["status": "purchased", "transaction": item])
				case .pending:
					reply.ok(["status": "pending"])
				case .userCancelled:
					reply.ok(["status": "cancelled"])
				@unknown default:
					reply.fail(.io)
				}
			} catch {
				reply.fail(.io)
			}
		}
	}

	/// 購入に使う商品を、取得済みの一覧から一つ取り出す。
	private func cached(_ id: String) -> Product? {
		lock.withLock {
			products[id]
		}
	}

	/// 今有効な権利 (買い切りと有効な購読) を返す。
	private func entitlements(_ reply: Reply) {
		Task {
			var items: [[String: Any]] = []

			for await result in Transaction.currentEntitlements {
				if case .verified(let transaction) = result {
					items.append(describe(transaction, result.jwsRepresentation))
				}
			}

			reply.ok(items)
		}
	}

	/// 内容を渡し終えた取引を閉じる。閉じない取引は、次の起動でも届き直す。
	private func finish(_ args: Args, _ reply: Reply) {
		guard let text = args.string("transactionId"), let id = UInt64(text) else {
			return reply.fail(.invalid)
		}

		let transaction = lock.withLock {
			unfinished.removeValue(forKey: id)
		}

		events.drop("transaction", key: String(id))

		Task {
			if let transaction = transaction {
				await transaction.finish()
				return reply.ok(true)
			}

			// 覚えていない取引は、未完了の一覧から探す。
			for await result in Transaction.unfinished {
				if case .verified(let found) = result, found.id == id {
					await found.finish()
					return reply.ok(true)
				}
			}

			reply.ok(false)
		}
	}
}
