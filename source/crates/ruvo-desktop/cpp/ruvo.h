// アプリの C++ のコードから使う Ruvo の窓口。`#include <ruvo.h>` で読み込む。
//
// 主な機能
// - TS から呼べる関数の印 RUVO_EXPORT
// - どんな JSON も持てる値 ruvo::Json
// - TS の onEvent に値を送る ruvo::emit
//
// 引数と戻り値には bool、数、std::string (UTF-8)、std::vector、std::optional、
// std::map<std::string, T>、ruvo::Json を使える。例外の what() は TS のエラーの説明になる。
#pragma once

#if defined(_WIN32)
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

#include <cctype>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <functional>
#include <initializer_list>
#include <limits>
#include <locale>
#include <map>
#include <optional>
#include <sstream>
#include <stdexcept>
#include <string>
#include <type_traits>
#include <unordered_map>
#include <utility>
#include <vector>

/// クラスと名前空間の外の関数に付けると、TS から呼べる。名前はファイルの中だけで有効になる。
#define RUVO_EXPORT static

/// import されたファイルでは、CLI がファイル名を入れる。
#ifndef RUVO_UNIT
#define RUVO_UNIT nullptr
#endif

namespace ruvo {

/// JSON の値。
class Json {
public:
	using Array = std::vector<Json>;
	/// `object` に書く項目。
	using Fields = std::initializer_list<std::pair<std::string, Json>>;
	enum class Kind { Null, Bool, Number, String, Array, Object };

	Json() = default;
	Json(std::nullptr_t) {}
	Json(const char* text) : kind_(Kind::String), text_(text) {}
	Json(std::string text) : kind_(Kind::String), text_(std::move(text)) {}
	Json(Array items) : kind_(Kind::Array), items_(std::move(items)) {}

	/// 真偽値と数。
	template <class T, std::enable_if_t<std::is_arithmetic_v<T>, int> = 0>
	Json(T value) {
		if constexpr (std::is_same_v<T, bool>) {
			kind_ = Kind::Bool;
			number_ = value ? 1 : 0;
		} else {
			kind_ = Kind::Number;
			number_ = static_cast<double>(value);
		}
	}

	/// `Json::object({{"name", "x"}, {"size", 3}})`
	static Json object(Fields fields = {}) {
		Json result;

		result.kind_ = Kind::Object;

		for (const auto& field : fields) {
			result.set(field.first, field.second);
		}

		return result;
	}

	/// `Json::array({1, "x", nullptr})`
	static Json array(Array items = {}) {
		return Json(std::move(items));
	}

	Kind kind() const { return kind_; }
	bool is_null() const { return kind_ == Kind::Null; }

	bool as_bool() const {
		expect(Kind::Bool, "真偽値");
		return number_ != 0;
	}

	double as_number() const {
		expect(Kind::Number, "数");
		return number_;
	}

	const std::string& as_string() const {
		expect(Kind::String, "文字列");
		return text_;
	}

	const Array& as_array() const {
		expect(Kind::Array, "配列");
		return items_;
	}

	/// オブジェクトの項目の名前を、書いた順に返す。
	const std::vector<std::string>& keys() const {
		expect(Kind::Object, "オブジェクト");
		return keys_;
	}

	/// オブジェクトの項目を読む。なければ null。
	const Json& operator[](const std::string& name) const {
		static const Json missing;

		expect(Kind::Object, "オブジェクト");

		const std::size_t index = place(name);

		return index < items_.size() ? items_[index] : missing;
	}

	/// オブジェクトの項目を書く。null の値はオブジェクトになる。
	Json& set(const std::string& name, Json value) {
		if (is_null()) {
			kind_ = Kind::Object;
		}

		expect(Kind::Object, "オブジェクト");

		const std::size_t index = place(name);

		if (index < items_.size()) {
			items_[index] = std::move(value);
			return *this;
		}

		keys_.push_back(name);
		items_.push_back(std::move(value));
		remember(name);
		return *this;
	}

	/// 配列に加える。null の値は配列になる。
	Json& push(Json value) {
		if (is_null()) {
			kind_ = Kind::Array;
		}

		expect(Kind::Array, "配列");
		items_.push_back(std::move(value));
		return *this;
	}

	/// JSON の文字列にする。NaN と無限大は例外になる。
	std::string dump() const {
		std::string output;

		write(output);
		return output;
	}

	/// JSON の文字列を読む。
	static Json parse(const std::string& text);

private:
	Kind kind_ = Kind::Null;
	/// 真偽値も 0 と 1 で持つ。
	double number_ = 0;
	std::string text_;
	/// 配列の中身か、オブジェクトの値。
	Array items_;
	/// オブジェクトの項目の名前。items_ と同じ順に並ぶ。
	std::vector<std::string> keys_;
	/// 項目がこの数を超えたら、名前から位置を引く表を作る。
	static constexpr std::size_t SMALL = 16;
	/// 名前から位置を引く表。項目の多いオブジェクトだけが一つ持ち、ほかの値を大きくしない。
	std::vector<std::unordered_map<std::string, std::size_t>> places_;

	/// 項目の位置。なければ項目の数。
	std::size_t place(const std::string& name) const {
		if (!places_.empty()) {
			const auto found = places_[0].find(name);

			return found == places_[0].end() ? keys_.size() : found->second;
		}

		std::size_t index = 0;

		while (index < keys_.size() && keys_[index] != name) {
			index++;
		}

		return index;
	}

	/// 最後に加えた項目を、表に加える。
	void remember(const std::string& name) {
		if (!places_.empty()) {
			places_[0].emplace(name, keys_.size() - 1);
		} else if (keys_.size() > SMALL) {
			places_.emplace_back();

			for (std::size_t index = 0; index < keys_.size(); index++) {
				places_[0].emplace(keys_[index], index);
			}
		}
	}

	void expect(Kind kind, const char* name) const {
		if (kind_ != kind) {
			throw std::invalid_argument(std::string(name) + "ではありません");
		}
	}

	static void write_text(const std::string& text, std::string& output) {
		output += '"';

		for (const char letter : text) {
			const auto code = static_cast<unsigned char>(letter);

			if (letter == '"' || letter == '\\') {
				output += '\\';
				output += letter;
			} else if (code < 0x20) {
				char escaped[8];

				std::snprintf(escaped, sizeof(escaped), "\\u%04x", static_cast<unsigned>(code));
				output += escaped;
			} else {
				output += letter;
			}
		}

		output += '"';
	}

	static void write_number(double value, std::string& output) {
		if (!std::isfinite(value)) {
			throw std::invalid_argument("NaN と無限大は TS に渡せません");
		}

		std::ostringstream stream;

		// アプリが設定した地域の小数点に影響されないようにする。
		stream.imbue(std::locale::classic());
		stream.precision(std::numeric_limits<double>::max_digits10);
		stream << value;
		output += stream.str();
	}

	void write(std::string& output) const {
		bool first = true;

		switch (kind_) {
		case Kind::Null:
			output += "null";
			break;
		case Kind::Bool:
			output += number_ != 0 ? "true" : "false";
			break;
		case Kind::Number:
			write_number(number_, output);
			break;
		case Kind::String:
			write_text(text_, output);
			break;
		case Kind::Array:
			output += '[';

			for (const auto& item : items_) {
				if (!first) {
					output += ',';
				}

				first = false;
				item.write(output);
			}

			output += ']';
			break;
		case Kind::Object:
			output += '{';

			for (std::size_t index = 0; index < keys_.size(); index++) {
				if (!first) {
					output += ',';
				}

				first = false;
				write_text(keys_[index], output);
				output += ':';
				items_[index].write(output);
			}

			output += '}';
			break;
		}
	}
};

namespace detail {

/// JSON の文字列を先頭から読む。
class Parser {
public:
	explicit Parser(const std::string& text) : text_(text) {}

	Json document() {
		Json result = value(0);

		skip();

		if (place_ != text_.size()) {
			fail();
		}

		return result;
	}

private:
	/// 入れ子の深さの上限。壊れた値でスタックを使い切らないようにする。
	static constexpr int LIMIT = 256;
	const std::string& text_;
	std::size_t place_ = 0;

	[[noreturn]] static void fail() {
		throw std::invalid_argument("JSON を読めません");
	}

	void skip() {
		while (place_ < text_.size() && std::string(" \t\r\n").find(text_[place_]) != std::string::npos) {
			place_++;
		}
	}

	char peek() const {
		return place_ < text_.size() ? text_[place_] : '\0';
	}

	/// 続きが letter なら読み進める。
	bool take(char letter) {
		skip();

		if (peek() != letter) {
			return false;
		}

		place_++;
		return true;
	}

	bool word(const char* expected) {
		const std::string name(expected);

		if (text_.compare(place_, name.size(), name) != 0) {
			return false;
		}

		place_ += name.size();
		return true;
	}

	Json value(int depth) {
		if (depth > LIMIT) {
			fail();
		}

		skip();

		if (peek() == '"') {
			return Json(string());
		}

		if (take('[')) {
			return array(depth);
		}

		if (take('{')) {
			return object(depth);
		}

		if (word("true")) {
			return Json(true);
		}

		if (word("false")) {
			return Json(false);
		}

		if (word("null")) {
			return Json();
		}

		return number();
	}

	Json array(int depth) {
		Json::Array items;

		if (!take(']')) {
			do {
				items.push_back(value(depth + 1));
			} while (take(','));

			if (!take(']')) {
				fail();
			}
		}

		return Json(std::move(items));
	}

	Json object(int depth) {
		Json result = Json::object();

		if (!take('}')) {
			do {
				skip();

				if (peek() != '"') {
					fail();
				}

				std::string name = string();

				if (!take(':')) {
					fail();
				}

				result.set(name, value(depth + 1));
			} while (take(','));

			if (!take('}')) {
				fail();
			}
		}

		return result;
	}

	Json number() {
		const std::size_t start = place_;

		while (std::isdigit(static_cast<unsigned char>(peek())) || peek() == '-' || peek() == '+'
			|| peek() == '.' || peek() == 'e' || peek() == 'E') {
			place_++;
		}

		std::istringstream stream(text_.substr(start, place_ - start));
		double result = 0;

		stream.imbue(std::locale::classic());

		if (!(stream >> result) || stream.peek() != std::istringstream::traits_type::eof()) {
			fail();
		}

		return Json(result);
	}

	unsigned hex() {
		unsigned result = 0;

		for (int index = 0; index < 4; index++) {
			const char letter = peek();

			place_++;
			result *= 16;

			if (letter >= '0' && letter <= '9') {
				result += static_cast<unsigned>(letter - '0');
			} else if (letter >= 'a' && letter <= 'f') {
				result += static_cast<unsigned>(letter - 'a' + 10);
			} else if (letter >= 'A' && letter <= 'F') {
				result += static_cast<unsigned>(letter - 'A' + 10);
			} else {
				fail();
			}
		}

		return result;
	}

	/// \u の値を UTF-8 で加える。二つに分かれた値はつなぐ。
	void unicode(std::string& output) {
		unsigned code = hex();

		if (code >= 0xd800 && code < 0xdc00 && word("\\u")) {
			const unsigned low = hex();

			code = low >= 0xdc00 && low < 0xe000
				? 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00) : 0xfffd;
		}

		// 片方だけの値は UTF-8 にできない。
		if (code >= 0xd800 && code < 0xe000) {
			code = 0xfffd;
		}

		if (code < 0x80) {
			output += static_cast<char>(code);
		} else if (code < 0x800) {
			output += static_cast<char>(0xc0 | (code >> 6));
			output += static_cast<char>(0x80 | (code & 0x3f));
		} else if (code < 0x10000) {
			output += static_cast<char>(0xe0 | (code >> 12));
			output += static_cast<char>(0x80 | ((code >> 6) & 0x3f));
			output += static_cast<char>(0x80 | (code & 0x3f));
		} else {
			output += static_cast<char>(0xf0 | (code >> 18));
			output += static_cast<char>(0x80 | ((code >> 12) & 0x3f));
			output += static_cast<char>(0x80 | ((code >> 6) & 0x3f));
			output += static_cast<char>(0x80 | (code & 0x3f));
		}
	}

	std::string string() {
		std::string output;

		place_++;

		while (true) {
			if (place_ >= text_.size()) {
				fail();
			}

			const char letter = text_[place_++];

			if (letter == '"') {
				return output;
			}

			if (letter != '\\') {
				output += letter;
				continue;
			}

			const char escaped = peek();

			place_++;

			switch (escaped) {
			case 'b':
				output += '\b';
				break;
			case 'f':
				output += '\f';
				break;
			case 'n':
				output += '\n';
				break;
			case 'r':
				output += '\r';
				break;
			case 't':
				output += '\t';
				break;
			case 'u':
				unicode(output);
				break;
			case '"':
			case '\\':
			case '/':
				output += escaped;
				break;
			default:
				fail();
			}
		}
	}
};

/// 受け渡しできる型ごとの変換。対応しない型はコンパイルエラーになる。
template <class T, class = void>
struct Convert;

template <>
struct Convert<Json> {
	static Json from(const Json& value) { return value; }
	static Json to(const Json& value) { return value; }
};

template <>
struct Convert<std::string> {
	static std::string from(const Json& value) { return value.as_string(); }
	static Json to(const std::string& value) { return Json(value); }
};

template <>
struct Convert<bool> {
	static bool from(const Json& value) { return value.as_bool(); }
	static Json to(bool value) { return Json(value); }
};

template <class T>
struct Convert<T, std::enable_if_t<std::is_arithmetic_v<T> && !std::is_same_v<T, bool>>> {
	static T from(const Json& value) {
		const double number = value.as_number();

		if constexpr (std::is_integral_v<T>) {
			// 2 のべき乗は double で正確に表せる。上限は含まない。
			const double limit = std::ldexp(1.0, std::numeric_limits<T>::digits);
			const double lowest = std::is_signed_v<T> ? -limit : 0;

			if (std::trunc(number) != number || number < lowest || number >= limit) {
				throw std::invalid_argument("範囲内の整数ではありません");
			}
		}

		return static_cast<T>(number);
	}
	static Json to(T value) { return Json(value); }
};

template <class T>
struct Convert<std::optional<T>> {
	static std::optional<T> from(const Json& value) {
		if (value.is_null()) {
			return std::nullopt;
		}

		return Convert<T>::from(value);
	}
	static Json to(const std::optional<T>& value) {
		return value ? Convert<T>::to(*value) : Json();
	}
};

template <class T>
struct Convert<std::vector<T>> {
	static std::vector<T> from(const Json& value) {
		std::vector<T> result;

		for (const auto& item : value.as_array()) {
			result.push_back(Convert<T>::from(item));
		}

		return result;
	}
	static Json to(const std::vector<T>& value) {
		Json::Array result;

		for (const auto& item : value) {
			result.push_back(Convert<T>::to(item));
		}

		return Json(std::move(result));
	}
};

/// 文字列を鍵にする二つの辞書で共通の変換。
template <class Map>
struct ConvertMap {
	using Value = typename Map::mapped_type;

	static Map from(const Json& value) {
		Map result;

		for (const auto& name : value.keys()) {
			result[name] = Convert<Value>::from(value[name]);
		}

		return result;
	}
	static Json to(const Map& value) {
		Json result = Json::object();

		for (const auto& field : value) {
			result.set(field.first, Convert<Value>::to(field.second));
		}

		return result;
	}
};

template <class T>
struct Convert<std::map<std::string, T>> : ConvertMap<std::map<std::string, T>> {};

template <class T>
struct Convert<std::unordered_map<std::string, T>> : ConvertMap<std::unordered_map<std::string, T>> {};

/// ホストに値を送る。bridge.cpp にある。
void send(const char* unit, const std::string& name, const Json& value);

/// TS のコールバックを、値をイベントで送る std::function にする。
template <class Function>
struct Callback;

template <>
struct Callback<std::function<void()>> {
	static std::function<void()> make(std::string name, const char* unit) {
		return [name, unit]() { send(unit, name, Json()); };
	}
};

template <class T>
struct Callback<std::function<void(T)>> {
	static std::function<void(T)> make(std::string name, const char* unit) {
		return [name, unit](T value) {
			send(unit, name, Convert<std::decay_t<T>>::to(value));
		};
	}
};

/// 並びで届いた引数。
class Arguments {
public:
	explicit Arguments(const Json& value) : items_(value.as_array()) {}

	/// 省かれた引数は null として読む。
	template <class T>
	std::decay_t<T> read(std::size_t index) const {
		try {
			return Convert<std::decay_t<T>>::from(index < items_.size() ? items_[index] : Json());
		} catch (const std::exception& failure) {
			throw std::invalid_argument(std::to_string(index + 1) + " 番目の引数は" + failure.what());
		}
	}

	/// TS のコールバックの番号を読んで、呼べる形にする。
	template <class Function>
	Function callback(std::size_t index, const char* unit) const {
		const Json value = index < items_.size() ? items_[index] : Json();
		const long long id = static_cast<long long>(value["ruvoCallback"].as_number());

		return Callback<Function>::make("cb" + std::to_string(id), unit);
	}

private:
	Json::Array items_;
};

template <class T>
Json to_json(const T& value) {
	if constexpr (std::is_null_pointer_v<T>) {
		return Json();
	} else if constexpr (std::is_convertible_v<const T&, std::string>) {
		return Json(std::string(value));
	} else {
		return Convert<T>::to(value);
	}
}

/// 一つのファイルの、TS から呼べる関数。
struct Unit {
	std::string module;
	std::map<std::string, Json (*)(const Arguments&)> functions;
};

/// CLI が作る、すべてのファイルの一覧。
std::vector<Unit> units();

} // namespace detail

inline Json Json::parse(const std::string& text) {
	return detail::Parser(text).document();
}

/// TS の `onEvent(名前, ...)` に値を送る。どのスレッドから呼んでもよい。
///
/// 名前は英数字と _ にする。TS から import されていない補助のファイルでは、送り元にする
/// ファイルの名前を unit に渡す。
template <class T>
static void emit(const std::string& name, const T& value, const char* unit = RUVO_UNIT) {
	detail::send(unit, name, detail::to_json(value));
}

} // namespace ruvo

#if defined(_WIN32)

/// TSX の部品にするクラスを、このマクロで知らせる。クラス名はファイル名と同じにする。
///
/// クラスには、次を書く。`Props` は TSX の属性、`Events` は `on...` で受け取る値の型である。
/// - `struct Props { ... };` と `struct Events { ... };`
/// - `HWND create(HWND parent, ruvo::Events events);` 表示を一度だけ作る
/// - `void update(HWND view, const Props& props);` 属性が届くたびに呼ぶ
/// - `void message(HWND view, UINT message, WPARAM wparam, LPARAM lparam);` 子のコントロールの通知
#define RUVO_VIEW(Name) static_assert(sizeof(Name) > 0, "部品のクラスがありません");

namespace ruvo {

/// 部品から TS の `on...` に値を送る窓口。
class Events {
public:
	Events(const char* unit, int instance) : unit_(unit), instance_(instance) {}

	/// `send("change", value)` は、TS の `onChange` に届く。
	template <class T>
	void send(const std::string& name, const T& value) const {
		detail::send(unit_, "v" + std::to_string(instance_) + "_" + name, detail::to_json(value));
	}

private:
	const char* unit_;
	int instance_;
};

namespace detail {

/// 型を消した部品の操作。CLI が作る。
struct ViewOps {
	void* (*make)();
	void (*destroy)(void* view);
	HWND (*create)(void* view, HWND parent, int instance);
	void (*update)(void* view, HWND window, const Json& props);
	void (*message)(void* view, HWND window, UINT message, WPARAM wparam, LPARAM lparam);
};

/// CLI が作る、すべての部品の一覧。
std::map<std::string, ViewOps> views();

} // namespace detail
} // namespace ruvo

#endif
