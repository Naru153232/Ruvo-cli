//! 端末の CPU の種類と、Rust、NDK での名前の対応を担当する。

/// 対応する CPU の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Abi {
	/// 実機と、Apple Silicon の Mac で動くエミュレーター。
	Arm64,
	/// Intel の CPU で動くエミュレーター。
	X86_64,
}

impl Abi {
	/// 端末の `ro.product.cpu.abi` の値から選ぶ。対応しないものは `None`。
	pub fn from_device(name: &str) -> Option<Self> {
		match name.trim() {
			"arm64-v8a" => Some(Self::Arm64),
			"x86_64" => Some(Self::X86_64),
			_ => None,
		}
	}

	/// Android での名前を返す。APK の `lib/` の下のフォルダー名にもなる。
	pub fn android_name(self) -> &'static str {
		match self {
			Self::Arm64 => "arm64-v8a",
			Self::X86_64 => "x86_64",
		}
	}

	/// `cargo build --target` に渡す名前を返す。
	pub fn rust_target(self) -> &'static str {
		match self {
			Self::Arm64 => "aarch64-linux-android",
			Self::X86_64 => "x86_64-linux-android",
		}
	}

	/// ELF ヘッダーの `e_machine` の値を返す。
	pub(crate) fn elf_machine(self) -> u16 {
		match self {
			Self::Arm64 => 183,
			Self::X86_64 => 62,
		}
	}
}
