// 連絡先の読み取り、追加、削除と、OS の選択画面。
import Contacts
import ContactsUI
import UIKit

/// 一覧で返す項目。写真は大きいので含めない。
private let contactKeys: [CNKeyDescriptor] = [
	CNContactGivenNameKey, CNContactFamilyNameKey, CNContactMiddleNameKey,
	CNContactOrganizationNameKey, CNContactJobTitleKey, CNContactPhoneNumbersKey,
	CNContactEmailAddressesKey, CNContactPostalAddressesKey, CNContactBirthdayKey,
	CNContactThumbnailImageDataKey,
].map { $0 as CNKeyDescriptor }

/// 一件を JSON にする。選択画面の結果は読めない項目を含みうるので、読める項目だけを入れる。
private func describe(_ contact: CNContact) -> [String: Any] {
	let has = { (key: String) in contact.isKeyAvailable(key) }
	var result: [String: Any] = ["id": contact.identifier]

	if has(CNContactGivenNameKey) {
		result["givenName"] = contact.givenName
	}

	if has(CNContactFamilyNameKey) {
		result["familyName"] = contact.familyName
	}

	if has(CNContactMiddleNameKey) {
		result["middleName"] = contact.middleName
	}

	if has(CNContactOrganizationNameKey) {
		result["organization"] = contact.organizationName
	}

	if has(CNContactJobTitleKey) {
		result["jobTitle"] = contact.jobTitle
	}

	if has(CNContactPhoneNumbersKey) {
		result["phones"] = contact.phoneNumbers.map { item -> [String: Any] in
			let label = item.label.map { CNLabeledValue<CNPhoneNumber>.localizedString(forLabel: $0) }

			return ["label": label ?? "", "value": item.value.stringValue]
		}
	}

	if has(CNContactEmailAddressesKey) {
		result["emails"] = contact.emailAddresses.map { item -> [String: Any] in
			let label = item.label.map { CNLabeledValue<NSString>.localizedString(forLabel: $0) }

			return ["label": label ?? "", "value": item.value as String]
		}
	}

	if has(CNContactPostalAddressesKey) {
		result["addresses"] = contact.postalAddresses.map { item -> [String: Any] in
			let address = item.value

			return [
				"street": address.street, "city": address.city, "state": address.state,
				"postalCode": address.postalCode, "country": address.country,
			]
		}
	}

	if has(CNContactBirthdayKey), let birthday = contact.birthday {
		result["birthday"] = birthdayFields(birthday)
	}

	if has(CNContactThumbnailImageDataKey), let thumbnail = contact.thumbnailImageData {
		result["thumbnail"] = thumbnail.base64EncodedString()
	}

	return result
}

/// SDK の誕生日では月と日は数値が必要で、年だけを省略できる。
private func birthdayFields(_ birthday: DateComponents) -> [String: Any]? {
	guard let month = birthday.month, let day = birthday.day,
		month != NSDateComponentUndefined, day != NSDateComponentUndefined
	else {
		return nil
	}

	let year = birthday.year ?? NSDateComponentUndefined
	let value: Any = year == NSDateComponentUndefined ? NSNull() : year

	return ["year": value, "month": month, "day": day]
}

/// 引数の値を連絡先に書き込む。指定のない項目は変えない。
private func fill(_ contact: CNMutableContact, _ args: Args) {
	if let value = args.string("givenName") {
		contact.givenName = value
	}

	if let value = args.string("familyName") {
		contact.familyName = value
	}

	if let value = args.string("organization") {
		contact.organizationName = value
	}

	if let value = args.string("jobTitle") {
		contact.jobTitle = value
	}

	if let phones = args.strings("phones") {
		contact.phoneNumbers = phones.map { CNLabeledValue(label: CNLabelPhoneNumberMobile, value: CNPhoneNumber(stringValue: $0)) }
	}

	if let emails = args.strings("emails") {
		contact.emailAddresses = emails.map { CNLabeledValue(label: CNLabelHome, value: $0 as NSString) }
	}
}

final class ContactsModule: NSObject, NativeModule, CNContactPickerDelegate {
	let name = "contacts"
	private let store = CNContactStore()
	/// 選択画面の返事。同時に一つだけ。
	private var picking: Reply?

	/// 連絡先を読み書きする手続きは、まだ尋ねていなければ先に許可を求める。
	func call(_ method: String, _ args: Args, _ reply: Reply) {
		let needsAccess = ["query", "get", "create", "update", "remove"].contains(method)

		guard needsAccess, CNContactStore.authorizationStatus(for: .contacts) == .notDetermined else {
			return perform(method, args, reply)
		}

		store.requestAccess(for: .contacts) { granted, _ in
			DispatchQueue.main.async {
				guard reply.isPending else {
					return
				}

				granted ? self.perform(method, args, reply) : reply.fail(.denied)
			}
		}
	}

	private func perform(_ method: String, _ args: Args, _ reply: Reply) {
		switch method {
		case "status":
			reply.ok(permission(CNContactStore.authorizationStatus(for: .contacts).rawValue))
		case "requestAccess":
			store.requestAccess(for: .contacts) { granted, _ in reply.ok(granted) }
		case "query":
			query(args, reply)
		case "get":
			get(args, reply)
		case "create":
			save(args, reply, existing: nil)
		case "update":
			save(args, reply, existing: args.string("id"))
		case "remove":
			remove(args, reply)
		case "pick":
			pick(reply)
		default:
			reply.fail(.invalid)
		}
	}

	/// 許可の有無を確かめる。限定された許可でも、許された範囲は読める。
	private var readable: Bool {
		let raw = CNContactStore.authorizationStatus(for: .contacts).rawValue

		return raw == 3 || raw == 4
	}

	/// 名前で探す。検索語がなければ先頭から limit 件。
	private func query(_ args: Args, _ reply: Reply) {
		guard readable else {
			return reply.fail(.denied)
		}

		let limit = min(max(args.int("limit") ?? 100, 1), 1000)
		let search = args.string("search")

		DispatchQueue.global(qos: .userInitiated).async {
			let request = CNContactFetchRequest(keysToFetch: contactKeys)
			var found: [[String: Any]] = []

			if let search = search, !search.isEmpty {
				request.predicate = CNContact.predicateForContacts(matchingName: search)
			}

			do {
				try self.store.enumerateContacts(with: request) { contact, stop in
					found.append(describe(contact))

					if found.count >= limit {
						stop.pointee = true
					}
				}
				reply.ok(found)
			} catch {
				reply.fail(.io)
			}
		}
	}

	private func get(_ args: Args, _ reply: Reply) {
		guard readable else {
			return reply.fail(.denied)
		}

		guard let id = args.string("id") else {
			return reply.fail(.invalid)
		}

		DispatchQueue.global(qos: .userInitiated).async {
			let contact = try? self.store.unifiedContact(withIdentifier: id, keysToFetch: contactKeys)

			reply.ok(contact.map(describe))
		}
	}

	/// 追加か更新を行い、識別子を返す。
	private func save(_ args: Args, _ reply: Reply, existing: String?) {
		guard CNContactStore.authorizationStatus(for: .contacts).rawValue == 3 else {
			return reply.fail(.denied)
		}

		DispatchQueue.global(qos: .userInitiated).async {
			let request = CNSaveRequest()
			let contact: CNMutableContact

			if let id = existing {
				guard let found = try? self.store.unifiedContact(withIdentifier: id, keysToFetch: contactKeys),
					let mutable = found.mutableCopy() as? CNMutableContact
				else {
					return reply.fail(.invalid)
				}

				contact = mutable
				fill(contact, args)
				request.update(contact)
			} else {
				contact = CNMutableContact()
				fill(contact, args)
				request.add(contact, toContainerWithIdentifier: nil)
			}

			do {
				try self.store.execute(request)
				reply.ok(["id": contact.identifier])
			} catch {
				reply.fail(.io)
			}
		}
	}

	private func remove(_ args: Args, _ reply: Reply) {
		guard CNContactStore.authorizationStatus(for: .contacts).rawValue == 3 else {
			return reply.fail(.denied)
		}

		guard let id = args.string("id") else {
			return reply.fail(.invalid)
		}

		DispatchQueue.global(qos: .userInitiated).async {
			guard let found = try? self.store.unifiedContact(withIdentifier: id, keysToFetch: [CNContactIdentifierKey as CNKeyDescriptor]),
				let contact = found.mutableCopy() as? CNMutableContact
			else {
				return reply.ok(false)
			}

			let request = CNSaveRequest()

			request.delete(contact)

			do {
				try self.store.execute(request)
				reply.ok(true)
			} catch {
				reply.fail(.io)
			}
		}
	}

	/// OS の選択画面を開く。この画面は連絡先の許可がなくても使える。
	private func pick(_ reply: Reply) {
		DispatchQueue.main.async { [self, reply] in
			guard reply.isPending else {
				return
			}

			guard self.picking == nil, let presenter = Bridge.presenter() else {
				return reply.fail(.busy)
			}

			let picker = CNContactPickerViewController()

			picker.delegate = self
			self.picking = reply
			reply.onCancel = { [weak self, weak picker, weak reply] in
				DispatchQueue.main.async {
					guard let reply = reply, self?.picking === reply else {
						return
					}

					picker?.delegate = nil
					picker?.dismiss(animated: true)
					self?.picking = nil
				}
			}
			presenter.present(picker, animated: true)
		}
	}

	func contactPicker(_ picker: CNContactPickerViewController, didSelect contact: CNContact) {
		picking?.ok(describe(contact))
		picking = nil
	}

	func contactPickerDidCancel(_ picker: CNContactPickerViewController) {
		picking?.fail(.cancelled)
		picking = nil
	}
}
