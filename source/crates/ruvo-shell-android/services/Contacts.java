/** 端末の連絡先の読み取り、追加、更新、削除と、OS の選択画面 (ruvo/contacts)。結果の形は iOS と同じ。 */
package dev.ruvo.shell;

import android.Manifest;
import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.ContentProviderOperation;
import android.content.ContentProviderResult;
import android.content.ContentResolver;
import android.content.ContentUris;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Handler;
import android.provider.ContactsContract;
import android.provider.ContactsContract.CommonDataKinds.Email;
import android.provider.ContactsContract.CommonDataKinds.Event;
import android.provider.ContactsContract.CommonDataKinds.Organization;
import android.provider.ContactsContract.CommonDataKinds.Phone;
import android.provider.ContactsContract.CommonDataKinds.Photo;
import android.provider.ContactsContract.CommonDataKinds.StructuredName;
import android.provider.ContactsContract.CommonDataKinds.StructuredPostal;
import android.provider.ContactsContract.Data;
import android.provider.ContactsContract.RawContacts;
import android.util.Base64;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.Map;

/** 連絡先を使うアプリだけがコンパイルする。 */
final class Contacts extends PermissionService {
	private static final String[] ACCESS = {
		Manifest.permission.READ_CONTACTS, Manifest.permission.WRITE_CONTACTS,
	};
	private static final int PICK = 0x6100;

	/** 選択画面を開いている依頼。0 はなし。 */
	private long picking;

	Contacts(RuvoView view, Activity activity, Handler handler) {
		super(view, activity, handler, 0x6101);
	}

	@Override
	String module() {
		return "contacts";
	}

	@Override
	String[] permissions(String method, JSONObject args) {
		return "status".equals(method) || "pick".equals(method) ? new String[0] : ACCESS;
	}

	/** 選択画面は押下に続けて UI スレッドで開き、ほかは土台に任せる。 */
	@Override
	public boolean start(long token, JSONObject request) {
		if (!"pick".equals(request.optString("method"))) {
			return super.start(token, request);
		}

		if (picking != 0) {
			return false;
		}

		picking = token;
		expect(token);
		handler.post(() -> openPicker(token));
		return true;
	}

	@Override
	Object perform(String method, JSONObject args) throws Exception {
		switch (method) {
			case "status":
				return granted(ACCESS) ? "authorized" : asked(ACCESS) ? "denied" : "notDetermined";
			case "requestAccess":
				return true;
			case "query":
				return query(args);
			case "get":
				return get(args.getString("id"));
			case "create":
				return create(args);
			case "update":
				return update(args);
			case "remove":
				return remove(args.getString("id"));
			default:
				throw new Failure(INVALID);
		}
	}

	private ContentResolver resolver() {
		return activity.getContentResolver();
	}

	/** 名前で探す。検索語がなければ先頭から limit 件。 */
	private JSONArray query(JSONObject args) throws JSONException {
		int limit = Math.min(Math.max(args.optInt("limit", 100), 1), 1000);
		String search = args.optString("search");
		Uri uri = search.isEmpty() ? ContactsContract.Contacts.CONTENT_URI
				: Uri.withAppendedPath(ContactsContract.Contacts.CONTENT_FILTER_URI, Uri.encode(search));
		ArrayList<String> ids = new ArrayList<>();

		try (Cursor cursor = resolver().query(uri, new String[] {ContactsContract.Contacts._ID},
				null, null, ContactsContract.Contacts.SORT_KEY_PRIMARY)) {
			while (cursor != null && ids.size() < limit && cursor.moveToNext()) {
				ids.add(Long.toString(cursor.getLong(0)));
			}
		}

		JSONArray result = new JSONArray();

		for (JSONObject contact : describe(ids).values()) {
			result.put(contact);
		}

		return result;
	}

	private Object get(String id) throws JSONException {
		ArrayList<String> ids = new ArrayList<>();

		ids.add(Long.toString(Long.parseLong(id)));

		return describe(ids).get(ids.get(0));
	}

	/** 番号の並びの順に、項目の行をまとめて一件ずつの JSON にする。番号は数字だけを渡す。 */
	private Map<String, JSONObject> describe(ArrayList<String> ids) throws JSONException {
		Map<String, JSONObject> found = new LinkedHashMap<>();

		for (String id : ids) {
			found.put(id, null);
		}

		if (ids.isEmpty()) {
			return found;
		}

		try (Cursor cursor = resolver().query(Data.CONTENT_URI, null,
				Data.CONTACT_ID + " IN (" + String.join(",", ids) + ")", null, Data.CONTACT_ID)) {
			while (cursor != null && cursor.moveToNext()) {
				String id = Long.toString(cursor.getLong(cursor.getColumnIndexOrThrow(Data.CONTACT_ID)));
				JSONObject contact = found.get(id);

				if (contact == null) {
					contact = new JSONObject().put("id", id)
							.put("givenName", "").put("familyName", "").put("middleName", "")
							.put("organization", "").put("jobTitle", "")
							.put("phones", new JSONArray()).put("emails", new JSONArray())
							.put("addresses", new JSONArray());
					found.put(id, contact);
				}

				add(contact, cursor);
			}
		}

		found.values().removeIf(contact -> contact == null);

		return found;
	}

	/** 項目の一行を、種類に合わせて書き足す。 */
	private void add(JSONObject contact, Cursor cursor) throws JSONException {
		String type = text(cursor, Data.MIMETYPE);

		if (StructuredName.CONTENT_ITEM_TYPE.equals(type)) {
			contact.put("givenName", text(cursor, StructuredName.GIVEN_NAME))
					.put("familyName", text(cursor, StructuredName.FAMILY_NAME))
					.put("middleName", text(cursor, StructuredName.MIDDLE_NAME));
		} else if (Organization.CONTENT_ITEM_TYPE.equals(type)) {
			contact.put("organization", text(cursor, Organization.COMPANY))
					.put("jobTitle", text(cursor, Organization.TITLE));
		} else if (Phone.CONTENT_ITEM_TYPE.equals(type)) {
			contact.getJSONArray("phones").put(new JSONObject()
					.put("label", Phone.getTypeLabel(activity.getResources(), number(cursor, Phone.TYPE),
							text(cursor, Phone.LABEL)).toString())
					.put("value", text(cursor, Phone.NUMBER)));
		} else if (Email.CONTENT_ITEM_TYPE.equals(type)) {
			contact.getJSONArray("emails").put(new JSONObject()
					.put("label", Email.getTypeLabel(activity.getResources(), number(cursor, Email.TYPE),
							text(cursor, Email.LABEL)).toString())
					.put("value", text(cursor, Email.ADDRESS)));
		} else if (StructuredPostal.CONTENT_ITEM_TYPE.equals(type)) {
			contact.getJSONArray("addresses").put(new JSONObject()
					.put("street", text(cursor, StructuredPostal.STREET))
					.put("city", text(cursor, StructuredPostal.CITY))
					.put("state", text(cursor, StructuredPostal.REGION))
					.put("postalCode", text(cursor, StructuredPostal.POSTCODE))
					.put("country", text(cursor, StructuredPostal.COUNTRY)));
		} else if (Event.CONTENT_ITEM_TYPE.equals(type) && number(cursor, Event.TYPE) == Event.TYPE_BIRTHDAY) {
			birthday(contact, text(cursor, Event.START_DATE));
		} else if (Photo.CONTENT_ITEM_TYPE.equals(type)) {
			byte[] photo = cursor.getBlob(cursor.getColumnIndexOrThrow(Photo.PHOTO));

			if (photo != null) {
				contact.put("thumbnail", Base64.encodeToString(photo, Base64.NO_WRAP));
			}
		}
	}

	/** 誕生日は "1990-04-01" か、年のない "--04-01"。ほかの書き方は入れない。 */
	private static void birthday(JSONObject contact, String value) throws JSONException {
		java.util.regex.Matcher parts = java.util.regex.Pattern
				.compile("^(\\d{4}|-)-(\\d{2})-(\\d{2})").matcher(value);

		if (parts.find()) {
			contact.put("birthday", new JSONObject()
					.put("year", "-".equals(parts.group(1)) ? JSONObject.NULL : Integer.parseInt(parts.group(1)))
					.put("month", Integer.parseInt(parts.group(2)))
					.put("day", Integer.parseInt(parts.group(3))));
		}
	}

	private static String text(Cursor cursor, String column) {
		String value = cursor.getString(cursor.getColumnIndexOrThrow(column));

		return value == null ? "" : value;
	}

	private static int number(Cursor cursor, String column) {
		return cursor.getInt(cursor.getColumnIndexOrThrow(column));
	}

	/** 端末の中だけの連絡先として追加し、まとめられた連絡先の番号を返す。 */
	private JSONObject create(JSONObject args) throws Exception {
		ArrayList<ContentProviderOperation> operations = new ArrayList<>();

		operations.add(ContentProviderOperation.newInsert(RawContacts.CONTENT_URI)
				.withValue(RawContacts.ACCOUNT_TYPE, null)
				.withValue(RawContacts.ACCOUNT_NAME, null)
				.build());
		fill(operations, -1, args);

		ContentProviderResult[] results = resolver().applyBatch(ContactsContract.AUTHORITY, operations);
		long raw = ContentUris.parseId(results[0].uri);

		try (Cursor cursor = resolver().query(ContentUris.withAppendedId(RawContacts.CONTENT_URI, raw),
				new String[] {RawContacts.CONTACT_ID}, null, null, null)) {
			if (cursor == null || !cursor.moveToFirst()) {
				throw new Failure(RuvoView.Service.IO);
			}

			return new JSONObject().put("id", Long.toString(cursor.getLong(0)));
		}
	}

	/** 指定した項目だけを、最初の元データに書き込む。電話とメールは全部を置き換える。 */
	private JSONObject update(JSONObject args) throws Exception {
		long id = Long.parseLong(args.getString("id"));
		ArrayList<Long> raws = new ArrayList<>();

		try (Cursor cursor = resolver().query(RawContacts.CONTENT_URI, new String[] {RawContacts._ID},
				RawContacts.CONTACT_ID + "=" + id + " AND " + RawContacts.DELETED + "=0", null,
				RawContacts._ID)) {
			while (cursor != null && cursor.moveToNext()) {
				raws.add(cursor.getLong(0));
			}
		}

		if (raws.isEmpty()) {
			throw new Failure(INVALID);
		}

		ArrayList<ContentProviderOperation> operations = new ArrayList<>();

		// まとめられた別の元データに残る古い番号やアドレスも消す。
		for (long raw : raws) {
			if (args.has("phones")) {
				delete(operations, raw, Phone.CONTENT_ITEM_TYPE);
			}

			if (args.has("emails")) {
				delete(operations, raw, Email.CONTENT_ITEM_TYPE);
			}
		}

		fill(operations, raws.get(0), args);

		if (!operations.isEmpty()) {
			resolver().applyBatch(ContactsContract.AUTHORITY, operations);
		}

		return new JSONObject().put("id", Long.toString(id));
	}

	private static void delete(ArrayList<ContentProviderOperation> operations, long raw, String type) {
		operations.add(ContentProviderOperation.newDelete(Data.CONTENT_URI)
				.withSelection(Data.RAW_CONTACT_ID + "=" + raw + " AND " + Data.MIMETYPE + "=?",
						new String[] {type})
				.build());
	}

	/** 引数の項目を書く操作を足す。raw が -1 なら、まとめの最初で作る元データに付ける。 */
	private void fill(ArrayList<ContentProviderOperation> operations, long raw, JSONObject args)
			throws JSONException {
		single(operations, raw, StructuredName.CONTENT_ITEM_TYPE, args,
				new String[] {"givenName", "familyName"},
				new String[] {StructuredName.GIVEN_NAME, StructuredName.FAMILY_NAME});
		single(operations, raw, Organization.CONTENT_ITEM_TYPE, args,
				new String[] {"organization", "jobTitle"},
				new String[] {Organization.COMPANY, Organization.TITLE});
		list(operations, raw, args.optJSONArray("phones"), Phone.CONTENT_ITEM_TYPE,
				Phone.NUMBER, Phone.TYPE, Phone.TYPE_MOBILE);
		list(operations, raw, args.optJSONArray("emails"), Email.CONTENT_ITEM_TYPE,
				Email.ADDRESS, Email.TYPE, Email.TYPE_HOME);
	}

	/** 一件に一行だけの項目。行があれば指定の列だけを変え、なければ作る。 */
	private void single(ArrayList<ContentProviderOperation> operations, long raw, String type,
			JSONObject args, String[] names, String[] columns) throws JSONException {
		android.content.ContentValues values = new android.content.ContentValues();

		for (int index = 0; index < names.length; index++) {
			if (args.has(names[index]) && !args.isNull(names[index])) {
				values.put(columns[index], args.getString(names[index]));
			}
		}

		if (values.size() == 0) {
			return;
		}

		long existing = -1;

		if (raw >= 0) {
			try (Cursor cursor = resolver().query(Data.CONTENT_URI, new String[] {Data._ID},
					Data.RAW_CONTACT_ID + "=" + raw + " AND " + Data.MIMETYPE + "=?",
					new String[] {type}, null)) {
				if (cursor != null && cursor.moveToFirst()) {
					existing = cursor.getLong(0);
				}
			}
		}

		if (existing >= 0) {
			operations.add(ContentProviderOperation
					.newUpdate(ContentUris.withAppendedId(Data.CONTENT_URI, existing))
					.withValues(values).build());
		} else {
			operations.add(insert(raw, type).withValues(values).build());
		}
	}

	private static void list(ArrayList<ContentProviderOperation> operations, long raw, JSONArray items,
			String type, String column, String typeColumn, int label) throws JSONException {
		for (int index = 0; items != null && index < items.length(); index++) {
			operations.add(insert(raw, type)
					.withValue(column, items.getString(index))
					.withValue(typeColumn, label)
					.build());
		}
	}

	private static ContentProviderOperation.Builder insert(long raw, String type) {
		ContentProviderOperation.Builder builder = ContentProviderOperation
				.newInsert(Data.CONTENT_URI)
				.withValue(Data.MIMETYPE, type);

		return raw < 0 ? builder.withValueBackReference(Data.RAW_CONTACT_ID, 0)
				: builder.withValue(Data.RAW_CONTACT_ID, raw);
	}

	private boolean remove(String id) {
		Uri uri = ContentUris.withAppendedId(ContactsContract.Contacts.CONTENT_URI, Long.parseLong(id));

		return resolver().delete(uri, null, null) > 0;
	}

	/** OS の選択画面を開く。許可は要らないが、許可がなければ名前だけを返す。 */
	void openPicker(long token) {
		if (!waiting(token)) {
			picking = 0;
			return;
		}

		try {
			activity.startActivityForResult(
					new Intent(Intent.ACTION_PICK, ContactsContract.Contacts.CONTENT_URI), PICK);
		} catch (ActivityNotFoundException missing) {
			picking = 0;
			reply(token, RuvoView.Service.UNAVAILABLE, null);
		}
	}

	/** 選ばれた一件を読む。 */
	@Override
	public boolean receive(int request, int result, Intent data) {
		if (request != PICK || picking == 0) {
			return false;
		}

		long token = picking;
		Uri uri = data == null ? null : data.getData();

		picking = 0;

		if (result != Activity.RESULT_OK || uri == null) {
			reply(token, RuvoView.Service.CANCELLED, null);
			return true;
		}

		try (Cursor cursor = resolver().query(uri, new String[] {
				ContactsContract.Contacts._ID, ContactsContract.Contacts.DISPLAY_NAME_PRIMARY,
		}, null, null, null)) {
			if (cursor == null || !cursor.moveToFirst()) {
				reply(token, RuvoView.Service.IO, null);
				return true;
			}

			String id = Long.toString(cursor.getLong(0));
			Object contact = granted(Manifest.permission.READ_CONTACTS) ? get(id) : null;

			if (contact == null) {
				String name = cursor.getString(1);

				contact = new JSONObject().put("id", id).put("givenName", name == null ? "" : name);
			}

			reply(token, RuvoView.Service.OK, contact);
		} catch (JSONException | RuntimeException failure) {
			reply(token, RuvoView.Service.IO, null);
		}

		return true;
	}

	@Override
	public void cancel(long token) {
		if (picking == token) {
			activity.finishActivity(PICK);
			picking = 0;
		}

		super.cancel(token);
	}
}
