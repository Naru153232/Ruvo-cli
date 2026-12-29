/**
 * アプリの Java と Kotlin の関数を、TS からの依頼に合わせて呼ぶ。
 *
 * 主な機能
 * - 引数の JSON を、関数が受け取る型に変える
 * - 画面とは別の一つのスレッドで、届いた順に実行する
 * - 戻り値と例外の説明を JSON にして返す
 *
 * ホストの services/AppNative.java がクラスを名前で探して呼ぶので、公開している名前と引数を
 * 合わせる。関数の一覧の NativeTable は CLI が作る。引数と戻り値は記録しない。
 */
package dev.ruvo;

import android.app.Activity;
import android.content.Context;
import android.util.Base64;
import android.util.Log;
import android.view.View;
import android.view.ViewGroup;
import android.widget.FrameLayout;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.lang.ref.WeakReference;
import java.lang.reflect.Array;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.GenericArrayType;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Proxy;
import java.lang.reflect.Method;
import java.lang.reflect.Modifier;
import java.lang.reflect.Parameter;
import java.lang.reflect.ParameterizedType;
import java.lang.reflect.Type;
import java.lang.reflect.WildcardType;
import java.util.ArrayList;
import java.util.Collection;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.function.BiConsumer;
import java.util.function.Consumer;

/** 公開しているのは、ホストが名前で呼ぶためのもの。アプリは Ruvo を使う。 */
public final class RuvoBridge {
	/** 端末の言語に合わせる。日本語以外では英語にする。 */
	private static String text(String japanese, String english) {
		return java.util.Locale.getDefault().getLanguage().equals("ja") ? japanese : english;
	}

	/** 順番を保つため、一つのスレッドだけで動かす。 */
	private static final ExecutorService WORKER = Executors.newSingleThreadExecutor(work -> {
		Thread thread = new Thread(work, "ruvo-native");

		thread.setDaemon(true);
		return thread;
	});
	/** クラスごとに一つだけ作るインスタンス。WORKER だけが触る。 */
	private static final Map<Class<?>, Object> INSTANCES = new HashMap<>();
	private static volatile WeakReference<Activity> activity = new WeakReference<>(null);
	private static volatile Consumer<String[]> listener;

	private RuvoBridge() {}

	/** 使える機能の名前を JSON の配列で返す。 */
	public static String modules() {
		JSONArray names = new JSONArray();

		for (String[] row : NativeTable.MODULES) {
			names.put(row[0]);
		}

		for (String[] row : NativeTable.VIEWS) {
			names.put(row[0]);
		}

		return names.toString();
	}

	/** 画面と、続けて届く値の渡し先を決める。 */
	public static void attach(Activity current, Consumer<String[]> sink) {
		activity = new WeakReference<>(current);
		listener = sink;
	}

	/** 閉じた画面を手放す。先に次の画面が始まっていれば何もしない。 */
	public static void detach(Activity closed) {
		if (activity() != closed) {
			return;
		}

		activity = new WeakReference<>(null);
		listener = null;
		SHOWN.clear();
		FAILED.clear();
		// 画面を持つインスタンスを残さず、次の画面で作り直す。
		WORKER.execute(INSTANCES::clear);
	}

	/** 関数を一つ予約する。done には番号と返事の JSON を、WORKER のスレッドで渡す。 */
	public static void start(long token, String module, String method, String args,
			BiConsumer<Long, String> done) {
		WORKER.execute(() -> done.accept(token, run(module, method, args)));
	}

	/** 画面に置いた部品。UI スレッドだけで使う。 */
	private static final Map<Long, Shown> SHOWN = new HashMap<>();
	/** 作れなかった部品と、そのときの値。UI スレッドだけで使う。 */
	private static final Map<Long, String> FAILED = new HashMap<>();

	private static final class Shown {
		final FrameLayout clip;
		final NativeView<Object> component;
		final View view;
		final String module;
		String data = "";

		Shown(FrameLayout clip, NativeView<Object> component, View view, String module) {
			this.clip = clip;
			this.component = component;
			this.view = view;
			this.module = module;
		}
	}

	/** 一覧に合わせて部品を作り、動かし、外す。`anchor` は描画面で、同じ親に重ねる。 */
	public static void views(View anchor, String json) {
		ViewGroup parent = (ViewGroup) anchor.getParent();
		float density = anchor.getResources().getDisplayMetrics().density;
		Set<Long> seen = new HashSet<>();

		if (parent == null) {
			return;
		}

		JSONArray items;

		try {
			items = new JSONArray(json);
		} catch (JSONException broken) {
			report(broken);
			return;
		}

		for (int index = 0; index < items.length(); index++) {
			JSONObject item = items.optJSONObject(index);

			// アプリの部品の失敗で、ホストと後の部品を止めない。
			try {
				show(parent, anchor, item, density, seen);
			} catch (JSONException | ReflectiveOperationException | RuntimeException
					| LinkageError failure) {
				report(failure);
			}
		}

		FAILED.keySet().retainAll(seen);

		Iterator<Map.Entry<Long, Shown>> entries = SHOWN.entrySet().iterator();

		while (entries.hasNext()) {
			Map.Entry<Long, Shown> entry = entries.next();

			if (!seen.contains(entry.getKey())) {
				parent.removeView(entry.getValue().clip);
				entries.remove();
			}
		}
	}

	/** 部品一つを作るか、値と位置を変える。一覧にあった番号を seen に加える。 */
	private static void show(ViewGroup parent, View anchor, JSONObject item, float density,
			Set<Long> seen) throws JSONException, ReflectiveOperationException {
		if (item == null) {
			throw new JSONException("item");
		}

		long node = item.getLong("node");
		String data = item.getString("data");
		Shown shown = SHOWN.get(node);

		seen.add(node);

		if (shown == null) {
			// 作れなかった部品は、値が変わるまで作り直さない。
			if (data.equals(FAILED.get(node))) {
				return;
			}

			FAILED.put(node, data);
			shown = create(anchor.getContext(), item);

			if (shown == null) {
				return;
			}

			FAILED.remove(node);
			parent.addView(shown.clip);
			SHOWN.put(node, shown);
		}

		// 値を渡せなくても、前の表示のまま位置を合わせる。
		place(shown, anchor, item, density);
		update(shown, data);
	}

	/** 部品の失敗を、内容を除いて記録する。 */
	private static void report(Throwable failure) {
		Log.e("ruvo", text("UI 部品を表示できません: ", "Cannot show the UI component: ") + failure.getClass().getSimpleName());
	}

	@SuppressWarnings("unchecked")
	private static Shown create(Context context, JSONObject item)
			throws JSONException, ReflectiveOperationException {
		String module = item.getString("module");

		for (String[] row : NativeTable.VIEWS) {
			if (!row[0].equals(module)) {
				continue;
			}

			NativeView<Object> component = (NativeView<Object>) create(Class.forName(row[1]));
			int instance = new JSONObject(item.getString("data")).getInt("instance");
			View view = component.create(context, new NativeView.Events(row[1], instance));
			FrameLayout clip = new FrameLayout(context);

			clip.setClipChildren(true);
			clip.addView(view);
			return new Shown(clip, component, view, module);
		}

		return null;
	}

	private static void update(Shown shown, String data)
			throws JSONException, ReflectiveOperationException {
		if (shown.data.equals(data)) {
			return;
		}

		shown.data = data;

		Type type = ((ParameterizedType) shown.component.getClass().getGenericSuperclass())
				.getActualTypeArguments()[0];

		shown.component.update(shown.view, read(new JSONObject(data).getJSONObject("props"), type));
	}

	private static void place(Shown shown, View anchor, JSONObject item, float density)
			throws JSONException {
		int[] frame = pixels(item.getJSONArray("frame"), density);
		int[] clip = pixels(item.getJSONArray("clip"), density);
		FrameLayout.LayoutParams outer = new FrameLayout.LayoutParams(clip[2], clip[3]);
		FrameLayout.LayoutParams inner = new FrameLayout.LayoutParams(frame[2], frame[3]);

		outer.leftMargin = anchor.getLeft() + clip[0];
		outer.topMargin = anchor.getTop() + clip[1];
		inner.leftMargin = frame[0] - clip[0];
		inner.topMargin = frame[1] - clip[1];
		shown.clip.setLayoutParams(outer);
		shown.view.setLayoutParams(inner);
		shown.clip.setVisibility(item.getBoolean("visible") ? View.VISIBLE : View.INVISIBLE);
	}

	/** x、y、幅、高さを画素にする。 */
	private static int[] pixels(JSONArray values, float density) throws JSONException {
		int[] result = new int[4];

		for (int index = 0; index < result.length; index++) {
			result[index] = Math.round((float) values.getDouble(index) * density);
		}

		return result;
	}

	static Activity activity() {
		return activity.get();
	}

	/** 受け取る画面がなければ捨てる。 */
	static void emit(String module, String name, Object value) {
		Consumer<String[]> sink = listener;

		if (sink == null) {
			return;
		}

		try {
			sink.accept(new String[] {module, name, text(json(value))});
		} catch (JSONException failure) {
			throw new IllegalArgumentException(text("TS に渡せない値です: ", "The value cannot be passed to TS: ") + failure.getMessage());
		}
	}

	/** 例外はすべて返事にする。アプリは終了させない。 */
	private static String run(String module, String method, String args) {
		try {
			Object result = call(module, method, new JSONArray(args));

			return "{\"value\":" + text(json(result)) + "}";
		} catch (InvocationTargetException failure) {
			return error(failure.getCause() == null ? failure : failure.getCause());
		} catch (Exception | LinkageError failure) {
			return error(failure);
		}
	}

	/** 説明のない例外では、種類の名前を返す。 */
	private static String error(Throwable failure) {
		String message = failure.getMessage();
		String reason = message == null || message.isEmpty()
				? failure.getClass().getSimpleName() : message;

		return "{\"error\":" + JSONObject.quote(reason) + "}";
	}

	/** 一覧にある関数だけを探して呼ぶ。 */
	private static Object call(String module, String name, JSONArray args)
			throws ReflectiveOperationException, JSONException {
		for (String[] row : NativeTable.MODULES) {
			if (!row[0].equals(module)) {
				continue;
			}

			for (int index = 1; index + 2 < row.length; index += 3) {
				if (row[index].equals(name)) {
					return invoke(module, row[index + 1], name, Integer.parseInt(row[index + 2]), args);
				}
			}
		}

		throw new NoSuchMethodException(name + text(" は Android の実装にありません", " is not in the Android implementation"));
	}

	private static Object invoke(String module, String type, String name, int count, JSONArray args)
			throws ReflectiveOperationException, JSONException {
		Class<?> owner = Class.forName(type);
		Method method;
		boolean suspends = false;

		try {
			method = find(owner, name, count);
		} catch (NoSuchMethodException missing) {
			// Kotlin の suspend は、最後に続きを受け取る引数が増える。
			method = find(owner, name, count + 1);
			suspends = method.getParameterTypes()[count].getName()
					.equals("kotlin.coroutines.Continuation");

			if (!suspends) {
				throw missing;
			}
		}

		Type[] types = method.getGenericParameterTypes();
		Object[] values = new Object[method.getParameterTypes().length];

		for (int index = 0; index < count; index++) {
			Object value = index < args.length() ? args.get(index) : JSONObject.NULL;

			Class<?> raw = method.getParameterTypes()[index];

			if (value instanceof JSONObject && ((JSONObject) value).has("ruvoCallback")
					&& isCallback(raw)) {
				values[index] = callback(module, raw, ((JSONObject) value).getLong("ruvoCallback"));
				continue;
			}

			try {
				values[index] = read(value, types[index]);
			} catch (ClassCastException | NumberFormatException failure) {
				throw new IllegalArgumentException(
						(index + 1) + text(" 番目の引数を ", ": cannot read the argument as ") + label(types[index]) + text(" として読めません", ""));
			}
		}

		method.setAccessible(true);
		boolean shared = Modifier.isStatic(method.getModifiers());

		Object target = shared ? null : instance(owner);

		if (suspends) {
			return await(method, target, values);
		}

		return method.invoke(target, values);
	}

	/** TS の関数を受け取れる型か。 */
	private static boolean isCallback(Class<?> type) {
		return type == Runnable.class || type == java.util.function.Consumer.class
				|| type.getName().startsWith("kotlin.jvm.functions.Function");
	}

	/** 呼ばれるたびに、値をイベントで TS に送る。 */
	private static Object callback(String module, Class<?> type, long id) {
		return Proxy.newProxyInstance(type.getClassLoader(), new Class<?>[] {type},
				(proxy, method, args) -> {
					if (method.getDeclaringClass() == Object.class) {
						return identity(proxy, method, args);
					}

					emit(module, "cb" + id, args == null ? null : args[0]);
					return null;
				});
	}

	/** 代理の equals、hashCode、toString。 */
	private static Object identity(Object proxy, Method method, Object[] args) {
		if (method.getName().equals("equals")) {
			return proxy == args[0];
		}

		return method.getName().equals("hashCode")
				? System.identityHashCode(proxy) : "RuvoProxy";
	}

	/**
	 * suspend の関数を呼び、終わるまでこのスレッドで待つ。kotlin の型は、実行時に名前で読む。
	 */
	private static Object await(Method method, Object target, Object[] values)
			throws ReflectiveOperationException {
		Class<?> type = method.getParameterTypes()[values.length - 1];
		Object context = Class.forName("kotlin.coroutines.EmptyCoroutineContext")
				.getField("INSTANCE").get(null);
		CountDownLatch done = new CountDownLatch(1);
		Object[] resumed = new Object[1];

		values[values.length - 1] = Proxy.newProxyInstance(
				type.getClassLoader(), new Class<?>[] {type}, (proxy, called, args) -> {
					if (called.getDeclaringClass() == Object.class) {
						return identity(proxy, called, args);
					}

					if (called.getName().equals("getContext")) {
						return context;
					}

					resumed[0] = args[0];
					done.countDown();
					return null;
				});

		Object result = method.invoke(target, values);
		boolean suspended = result instanceof Enum<?>
				&& ((Enum<?>) result).name().equals("COROUTINE_SUSPENDED");

		if (!suspended) {
			return result;
		}

		try {
			done.await();
		} catch (InterruptedException stopped) {
			Thread.currentThread().interrupt();
			throw new IllegalStateException(text("中断されました", "Interrupted"));
		}

		if (resumed[0] != null && resumed[0].getClass().getName().equals("kotlin.Result$Failure")) {
			Field failure = resumed[0].getClass().getDeclaredField("exception");

			failure.setAccessible(true);
			throw new InvocationTargetException((Throwable) failure.get(resumed[0]));
		}

		return resumed[0];
	}

	/** Type.getTypeName は Android 9 以降にしかない。 */
	private static String label(Type type) {
		return type instanceof Class ? ((Class<?>) type).getSimpleName() : type.toString();
	}

	private static Method find(Class<?> owner, String name, int count) throws NoSuchMethodException {
		for (Method method : owner.getDeclaredMethods()) {
			boolean same = method.getName().equals(name) && method.getParameterTypes().length == count;

			if (same && !method.isSynthetic()) {
				return method;
			}
		}

		throw new NoSuchMethodException(owner.getName() + text(" に ", " has no member ") + name + text(" がありません", ""));
	}

	/** Kotlin の object、引数のないコンストラクター、Context か Activity を取るものの順に使う。 */
	private static Object instance(Class<?> owner) throws ReflectiveOperationException {
		Object known = INSTANCES.get(owner);

		if (known != null) {
			return known;
		}

		Object made = create(owner);

		INSTANCES.put(owner, made);
		return made;
	}

	private static Object create(Class<?> owner) throws ReflectiveOperationException {
		for (Field field : owner.getDeclaredFields()) {
			boolean single = field.getName().equals("INSTANCE") && field.getType() == owner;

			if (single && Modifier.isStatic(field.getModifiers())) {
				field.setAccessible(true);
				return field.get(null);
			}
		}

		Activity current = activity();

		for (Constructor<?> constructor : owner.getDeclaredConstructors()) {
			Class<?>[] types = constructor.getParameterTypes();

			constructor.setAccessible(true);

			if (types.length == 0) {
				return constructor.newInstance();
			}

			if (types.length != 1 || current == null) {
				continue;
			}

			if (types[0] == Context.class) {
				// 画面より長く生きるので、アプリ全体の Context を渡す。
				return constructor.newInstance(current.getApplicationContext());
			}

			if (types[0] == Activity.class) {
				return constructor.newInstance(current);
			}
		}

		throw new InstantiationException(owner.getSimpleName()
				+ text(" のコンストラクターは、引数なしか、Context または Activity を一つにしてください", " must have a constructor with no parameters, or a single Context or Activity"));
	}

	/** JSON の値を、関数が受け取る型に変える。 */
	private static Object read(Object value, Type type) throws JSONException {
		if (type instanceof WildcardType) {
			return read(value, ((WildcardType) type).getUpperBounds()[0]);
		}

		if (type instanceof GenericArrayType) {
			return array(value, ((GenericArrayType) type).getGenericComponentType());
		}

		Type[] inner = type instanceof ParameterizedType
				? ((ParameterizedType) type).getActualTypeArguments() : new Type[0];
		Class<?> raw = (Class<?>) (type instanceof ParameterizedType
				? ((ParameterizedType) type).getRawType() : type);

		if (value == JSONObject.NULL) {
			if (raw.isPrimitive()) {
				throw new ClassCastException("null");
			}

			return null;
		}

		if (raw == String.class || raw == CharSequence.class) {
			return (String) value;
		}

		if (raw == char.class || raw == Character.class) {
			String text = (String) value;

			if (text.length() != 1) {
				throw new ClassCastException("char");
			}

			return text.charAt(0);
		}

		if (raw == boolean.class || raw == Boolean.class) {
			return (Boolean) value;
		}

		if (raw.isPrimitive() || Number.class.isAssignableFrom(raw)) {
			return number((Number) value, raw);
		}

		if (raw == byte[].class) {
			try {
				return Base64.decode((String) value, Base64.DEFAULT);
			} catch (IllegalArgumentException broken) {
				throw new ClassCastException("base64");
			}
		}

		if (raw.isArray()) {
			return array(value, raw.getComponentType());
		}

		if (raw == JSONObject.class || raw == JSONArray.class) {
			return raw.cast(value);
		}

		Type item = inner.length == 0 ? Object.class : inner[inner.length - 1];

		if (Map.class.isAssignableFrom(raw)) {
			return map((JSONObject) value, item);
		}

		if (Set.class.isAssignableFrom(raw)) {
			return new LinkedHashSet<>(list((JSONArray) value, item));
		}

		if (Iterable.class.isAssignableFrom(raw)) {
			return list((JSONArray) value, item);
		}

		if (raw.isEnum()) {
			return choice(raw, (String) value);
		}

		if (value instanceof JSONObject && isOwn(raw)) {
			return object((JSONObject) value, raw);
		}

		// Object と Any。
		if (value instanceof JSONObject) {
			return map((JSONObject) value, Object.class);
		}

		return value instanceof JSONArray ? list((JSONArray) value, Object.class) : value;
	}

	/** OS と言語の型ではなく、アプリが宣言した型か。 */
	private static boolean isOwn(Class<?> type) {
		String name = type.getName();

		return !type.isPrimitive() && !name.startsWith("java.") && !name.startsWith("android.")
				&& !name.startsWith("kotlin.") && !name.startsWith("org.json.");
	}

	/** 列挙型は、名前の文字列で受け渡す。 */
	private static Object choice(Class<?> type, String name) {
		for (Object item : type.getEnumConstants()) {
			if (((Enum<?>) item).name().equals(name)) {
				return item;
			}
		}

		throw new ClassCastException("enum");
	}

	/**
	 * record と data class は、引数の名前が項目の名前と同じコンストラクターで作る。
	 * 名前は、CLI がコンパイルするときに残す。
	 */
	private static Object object(JSONObject values, Class<?> type) throws JSONException {
		Constructor<?> constructor = primary(type);

		if (constructor == null) {
			throw new ClassCastException(type.getSimpleName());
		}

		Parameter[] parameters = constructor.getParameters();
		Type[] types = constructor.getGenericParameterTypes();
		Object[] arguments = new Object[parameters.length];

		for (int index = 0; index < parameters.length; index++) {
			Object value = values.opt(parameters[index].getName());

			arguments[index] = read(value == null ? JSONObject.NULL : value, types[index]);
		}

		try {
			constructor.setAccessible(true);
			return constructor.newInstance(arguments);
		} catch (ReflectiveOperationException failure) {
			throw new ClassCastException(type.getSimpleName());
		}
	}

	/**
	 * 引数の名前と型がすべて項目と同じコンストラクターのうち、引数の一番多いもの。
	 * なければ、使える最初のもの。
	 */
	private static Constructor<?> primary(Class<?> type) {
		Map<String, Class<?>> fields = new HashMap<>();
		Constructor<?> first = null;
		Constructor<?> best = null;

		for (Field field : type.getDeclaredFields()) {
			if (!Modifier.isStatic(field.getModifiers())) {
				fields.put(field.getName(), field.getType());
			}
		}

		for (Constructor<?> constructor : type.getDeclaredConstructors()) {
			Parameter[] parameters = constructor.getParameters();

			if (constructor.isSynthetic() || parameters.length == 0
					|| constructor.getGenericParameterTypes().length != parameters.length) {
				continue;
			}

			boolean same = true;

			for (Parameter parameter : parameters) {
				same &= parameter.getType() == fields.get(parameter.getName());
			}

			if (first == null) {
				first = constructor;
			}

			if (same && (best == null || parameters.length > best.getParameterCount())) {
				best = constructor;
			}
		}

		return best == null ? first : best;
	}

	/** アプリの型の戻り値は、インスタンスの項目をオブジェクトにする。 */
	private static JSONObject fields(Object value) throws JSONException {
		JSONObject result = new JSONObject();

		for (Field field : value.getClass().getDeclaredFields()) {
			if (Modifier.isStatic(field.getModifiers()) || field.isSynthetic()
					|| Modifier.isTransient(field.getModifiers())) {
				continue;
			}

			try {
				field.setAccessible(true);
				result.put(field.getName(), json(field.get(value)));
			} catch (IllegalAccessException failure) {
				throw new JSONException(field.getName() + text(" を読めません", " cannot be read"));
			}
		}

		return result;
	}

	/** 数を、受け取る側の大きさに変える。整数の型では、端数と範囲の外を拒む。 */
	private static Object number(Number value, Class<?> type) {
		if (type == int.class || type == Integer.class) {
			return (int) whole(value, Integer.MIN_VALUE, Integer.MAX_VALUE);
		}

		if (type == long.class || type == Long.class) {
			return whole(value, Long.MIN_VALUE, Long.MAX_VALUE);
		}

		if (type == short.class || type == Short.class) {
			return (short) whole(value, Short.MIN_VALUE, Short.MAX_VALUE);
		}

		if (type == byte.class || type == Byte.class) {
			return (byte) whole(value, Byte.MIN_VALUE, Byte.MAX_VALUE);
		}

		if (type == float.class || type == Float.class) {
			return value.floatValue();
		}

		return type == Number.class ? value : (Object) value.doubleValue();
	}

	/** 範囲内の整数だけを返す。ほかは、読めない引数として知らせる。 */
	private static long whole(Number value, long lowest, long highest) {
		// org.json は、long に入る整数を Integer か Long で渡す。
		boolean exact = value instanceof Integer || value instanceof Long;
		double number = value.doubleValue();
		// 2 の 63 乗は double で正確に表せる。上限は含まない。
		boolean fits = number >= -0x1p63 && number < 0x1p63 && number == Math.rint(number);
		long result = value.longValue();

		if (!(exact || fits) || result < lowest || result > highest) {
			throw new ClassCastException("integer");
		}

		return result;
	}

	private static Object array(Object value, Type item) throws JSONException {
		List<Object> items = list((JSONArray) value, item);
		Type raw = item instanceof ParameterizedType ? ((ParameterizedType) item).getRawType() : item;
		Object result = Array.newInstance(raw instanceof Class ? (Class<?>) raw : Object.class,
				items.size());

		for (int index = 0; index < items.size(); index++) {
			Array.set(result, index, items.get(index));
		}

		return result;
	}

	private static List<Object> list(JSONArray values, Type item) throws JSONException {
		List<Object> result = new ArrayList<>();

		for (int index = 0; index < values.length(); index++) {
			result.add(read(values.get(index), item));
		}

		return result;
	}

	private static Map<String, Object> map(JSONObject values, Type item) throws JSONException {
		Map<String, Object> result = new LinkedHashMap<>();
		Iterator<String> names = values.keys();

		while (names.hasNext()) {
			String name = names.next();

			result.put(name, read(values.get(name), item));
		}

		return result;
	}

	/** 戻り値を、org.json が書ける値に変える。 */
	private static Object json(Object value) throws JSONException {
		if (value == null || value == JSONObject.NULL) {
			return JSONObject.NULL;
		}

		if (value instanceof byte[]) {
			return Base64.encodeToString((byte[]) value, Base64.NO_WRAP);
		}

		if (value instanceof Map) {
			JSONObject result = new JSONObject();

			for (Map.Entry<?, ?> entry : ((Map<?, ?>) value).entrySet()) {
				result.put(String.valueOf(entry.getKey()), json(entry.getValue()));
			}

			return result;
		}

		if (value instanceof Collection) {
			JSONArray result = new JSONArray();

			for (Object item : (Collection<?>) value) {
				result.put(json(item));
			}

			return result;
		}

		if (value.getClass().isArray()) {
			JSONArray result = new JSONArray();

			for (int index = 0; index < Array.getLength(value); index++) {
				result.put(json(Array.get(value, index)));
			}

			return result;
		}

		if (value instanceof Number || value instanceof Boolean || value instanceof JSONObject
				|| value instanceof JSONArray) {
			return value;
		}

		if (value instanceof CharSequence || value instanceof Character) {
			return value.toString();
		}

		if (value instanceof Enum) {
			return ((Enum<?>) value).name();
		}

		// Kotlin の Unit も、値がないものとして扱う。
		if (value.getClass().getName().equals("kotlin.Unit")) {
			return JSONObject.NULL;
		}

		if (isOwn(value.getClass())) {
			return fields(value);
		}

		throw new JSONException(value.getClass().getSimpleName() + text(" は TS に渡せません", " cannot be passed to TS"));
	}

	/** 配列に入れて書くことで、単独の値も JSON にする。NaN と無限大は例外になる。 */
	private static String text(Object value) throws JSONException {
		String wrapped = new JSONArray().put(value).toString();

		// 書けない値を含む JSONArray の toString は null を返す。
		if (wrapped == null) {
			throw new JSONException(text("NaN と無限大は TS に渡せません", "NaN and infinity cannot be passed to TS"));
		}

		return wrapped.substring(1, wrapped.length() - 1);
	}
}
