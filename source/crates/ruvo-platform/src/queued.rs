//! ネイティブホストが Engine の処理中に預かる依頼。
//! 機能の選択は呼び出し元に従う。配布用ホストから開発用の型や処理を参照しない。

/// `Platform` の実装内で、描画、起床、文字入力、診断を受け取る。
///
/// 第 1 引数は `RefCell` で包んだ依頼の記録、第 2 引数は開発時だけ持つ接続のフィールド名。
/// OS への反映や送信は、記録の可変借用を終えてから行う。
#[macro_export]
macro_rules! impl_queued_requests {
	($requests:ident, $link:ident) => {
		/// 次の画面更新で描く。複数回の依頼を一つにまとめる。
		fn request_frame(&mut self) {
			self.$requests.borrow_mut().frame = true;
		}

		/// 取り消しの None も含めて、最後に頼まれた時刻を残す。
		fn wake_at(&mut self, time: Option<$crate::Time>) {
			self.$requests.borrow_mut().wake = Some(time);
		}

		/// 編集の終了と依頼がない状態を区別する。
		fn set_text_input(&mut self, input: Option<$crate::TextInput>) {
			self.$requests.borrow_mut().text_input = Some(input);
		}

		/// 開発用の診断を更新し、接続があればメッセージを送る。
		#[cfg(feature = "development")]
		fn send(&mut self, message: ::ruvo_protocol::EngineMessage) {
			message.update_diagnostic(&mut self.$requests.borrow_mut().update);
			if let Some(link) = &self.$link {
				link.send(&message);
			}
		}

		/// 同梱版では開発者向けの説明を出さない。
		#[cfg(not(feature = "development"))]
		fn send(&mut self, _: ::ruvo_protocol::EngineMessage) {}
	};
}

/// 標準エラー出力を使うホスト向けの `Platform::log`。接続中は CLI だけが表示する。
#[macro_export]
macro_rules! impl_stderr_log {
	($link:ident) => {
		/// 開発用の接続がないときだけ標準エラー出力に書く。
		fn log(&mut self, level: $crate::LogLevel, message: &str) {
			#[cfg(feature = "development")]
			if self.$link.as_ref().is_some_and(|link| link.is_connected()) {
				return;
			}

			eprintln!("[{}] {message}", level.name());
		}
	};
}
