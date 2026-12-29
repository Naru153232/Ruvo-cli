// パッケージが、あれば使うつもりで読む部品の代わり。読んだ時点で失敗し、代わりの処理に進ませる。
"use strict";

throw Object.assign(new Error("This package loads an optional module that is not in the app"), {
	code: "MODULE_NOT_FOUND",
});
