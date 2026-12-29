// アプリの C++ の関数と、Rust の受け口 (src/native.rs) をつなぐ C の関数。
//
// 関数は画面とは別の一つのスレッドで、届いた順に動かす。共有ライブラリは終了まで閉じないので、
// スレッドと待ち行列は解放しない。引数と戻り値は記録しない。
#include "ruvo.h"

#include <atomic>
#include <condition_variable>
#include <deque>
#include <functional>
#include <mutex>
#include <thread>

#if defined(_WIN32)
#define RUVO_API extern "C" __declspec(dllexport)
#else
#define RUVO_API extern "C" __attribute__((visibility("default")))
#endif

using ruvo::Json;
using ruvo::detail::Arguments;
using ruvo::detail::Unit;

using Done = void (*)(std::uint64_t id, int status, const char* data);
using Event = void (*)(const char* module, const char* name, const char* data);

/// src/native.rs の failure と合わせる、返事を作れなかった理由。
constexpr int UNAVAILABLE = 1;
constexpr int INVALID = 3;

/// 届いた順に一つずつ動かすスレッド。
class Worker {
public:
	Worker() {
		std::thread([this] { run(); }).detach();
	}

	void push(std::function<void()> work) {
		{
			std::lock_guard<std::mutex> guard(lock_);

			queue_.push_back(std::move(work));
		}

		ready_.notify_one();
	}

private:
	std::mutex lock_;
	std::condition_variable ready_;
	std::deque<std::function<void()>> queue_;

	void run() {
		while (true) {
			std::function<void()> work;

			{
				std::unique_lock<std::mutex> guard(lock_);

				ready_.wait(guard, [this] { return !queue_.empty(); });
				work = std::move(queue_.front());
				queue_.pop_front();
			}

			work();
		}
	}
};

static std::atomic<Event> listener{nullptr};

static const std::vector<Unit>& all_units() {
	static const std::vector<Unit>* units = new std::vector<Unit>(ruvo::detail::units());

	return *units;
}

static Worker& worker() {
	static Worker* shared = new Worker();

	return *shared;
}

/// 関数を呼び、戻り値か例外の説明を JSON にする。
static std::string call(Json (*function)(const Arguments&), const Json& args) {
	std::string reason;

	try {
		return Json::object({{"value", function(Arguments(args))}}).dump();
	} catch (const std::exception& failure) {
		reason = failure.what();
	} catch (...) {
		reason = "The C++ function failed";
	}

	return Json::object({{"error", reason}}).dump();
}

void ruvo::detail::send(const char* unit, const std::string& name, const Json& value) {
	if (unit == nullptr) {
		throw std::invalid_argument("Pass ruvo::emit the name of a file imported by TS");
	}

	const Event event = listener.load();

	if (event != nullptr) {
		event((std::string("app_") + unit).c_str(), name.c_str(), value.dump().c_str());
	}
}

/// 使える機能の名前を JSON の配列で返す。解放しない。
RUVO_API const char* ruvo_native_modules() {
	static const std::string* names = [] {
		Json list = Json::array();

		for (const auto& unit : all_units()) {
			list.push(unit.module);
		}

#if defined(_WIN32)
		for (const auto& view : ruvo::detail::views()) {
			list.push(view.first);
		}
#endif

		return new std::string(list.dump());
	}();

	return names->c_str();
}

/// 依頼を一つ始める。文字列は戻る前に複製し、結果は必ず別のスレッドから返す。
RUVO_API void ruvo_native_start(
	std::uint64_t id, const char* module, const char* method, const char* args, Done done
) {
	worker().push([id, done, module = std::string(module), method = std::string(method),
		args = std::string(args)] {
		for (const auto& unit : all_units()) {
			const auto found = unit.functions.find(method);

			if (unit.module != module || found == unit.functions.end()) {
				continue;
			}

			Json values;

			try {
				values = Json::parse(args);
			} catch (const std::exception&) {
				done(id, INVALID, nullptr);
				return;
			}

			done(id, 0, call(found->second, values).c_str());
			return;
		}

		done(id, UNAVAILABLE, nullptr);
	});
}

/// 続けて届く値の渡し先を決める。
RUVO_API void ruvo_native_listen(Event event) {
	listener.store(event);
}

#if defined(_WIN32)

#pragma comment(lib, "user32.lib")

using ruvo::detail::ViewOps;

/// 部品一つ。画面のスレッドだけで使う。
struct Shown {
	const ViewOps* ops;
	void* view;
	/// 見える範囲で切り抜く、部品の親のウィンドウ。
	HWND clip;
	/// 部品のウィンドウ。最初の値が届くまで null。
	HWND child;
	std::string data;
};

static const std::map<std::string, ViewOps>& all_views() {
	static const std::map<std::string, ViewOps>* views =
		new std::map<std::string, ViewOps>(ruvo::detail::views());

	return *views;
}

/// 子のコントロールの通知を、部品に渡す。
static LRESULT CALLBACK clip_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
	Shown* shown = reinterpret_cast<Shown*>(GetWindowLongPtrW(window, GWLP_USERDATA));
	const bool notice = message == WM_COMMAND || message == WM_NOTIFY || message == WM_HSCROLL
		|| message == WM_VSCROLL;

	if (shown != nullptr && shown->child != nullptr && notice) {
		try {
			shown->ops->message(shown->view, shown->child, message, wparam, lparam);
		} catch (...) {
			// 例外を Windows の呼び出し元に伝えない。
		}
	}

	return DefWindowProcW(window, message, wparam, lparam);
}

/// 切り抜き用のウィンドウの種類を一度だけ登録する。
static const wchar_t* clip_class() {
	static const wchar_t* name = [] {
		WNDCLASSW info{};

		info.lpfnWndProc = clip_proc;
		info.hInstance = GetModuleHandleW(nullptr);
		info.lpszClassName = L"RuvoNativeClip";
		RegisterClassW(&info);
		return L"RuvoNativeClip";
	}();

	return name;
}

/// `parent` の子に、部品の入る場所を作る。組み込んでいなければ null。
RUVO_API void* ruvo_view_create(const char* module, void* parent) {
	const auto found = all_views().find(module);

	if (found == all_views().end()) {
		return nullptr;
	}

	const HWND clip = CreateWindowExW(
		0, clip_class(), nullptr, WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS, 0, 0, 0, 0,
		static_cast<HWND>(parent), nullptr, GetModuleHandleW(nullptr), nullptr);

	if (clip == nullptr) {
		return nullptr;
	}

	Shown* shown = new Shown{&found->second, found->second.make(), clip, nullptr, {}};

	SetWindowLongPtrW(clip, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(shown));
	return shown;
}

/// `{"instance":番号,"props":{...}}` を部品に渡す。同じ値は渡し直さない。
RUVO_API void ruvo_view_update(void* handle, const char* data) {
	Shown* shown = static_cast<Shown*>(handle);

	if (shown->data == data) {
		return;
	}

	shown->data = data;

	try {
		const Json message = Json::parse(data);

		if (shown->child == nullptr) {
			const int instance = static_cast<int>(message["instance"].as_number());

			shown->child = shown->ops->create(shown->view, shown->clip, instance);
		}

		if (shown->child != nullptr) {
			shown->ops->update(shown->view, shown->child, message["props"]);
		}
	} catch (...) {
		// 型の合わない値は、前の表示のままにする。
	}
}

/// 切り抜きと部品の位置を、親のウィンドウの画素で決める。inner は切り抜きの左上が原点。
RUVO_API void ruvo_view_place(void* handle, const int* outer, const int* inner, int visible) {
	const Shown* shown = static_cast<Shown*>(handle);

	SetWindowPos(shown->clip, HWND_TOP, outer[0], outer[1], outer[2], outer[3],
		SWP_NOACTIVATE | (visible ? SWP_SHOWWINDOW : SWP_HIDEWINDOW));

	if (shown->child != nullptr) {
		SetWindowPos(shown->child, nullptr, inner[0], inner[1], inner[2], inner[3],
			SWP_NOZORDER | SWP_NOACTIVATE);
	}
}

RUVO_API void ruvo_view_release(void* handle) {
	Shown* shown = static_cast<Shown*>(handle);

	SetWindowLongPtrW(shown->clip, GWLP_USERDATA, 0);
	DestroyWindow(shown->clip);
	shown->ops->destroy(shown->view);
	delete shown;
}

#endif
