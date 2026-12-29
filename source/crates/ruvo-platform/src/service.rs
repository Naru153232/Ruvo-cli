//! OS のサービスに渡し、後から結果を受け取る依頼。通信、機密情報、本人確認、共有とファイルの選択に使う。
//!
//! 送信する内容や秘密の値を含むため、どの型にも Debug を実装しない。

use crate::DeviceError;

/// 同時に待てる依頼の数。
pub const SERVICE_IN_FLIGHT: usize = 16;
/// 同時に開ける WebSocket の数。受信の待ちが依頼の枠を一つずつ使う。
pub const SOCKET_LIMIT: usize = 4;
/// 一件の文字列の上限。JSON にしても依頼の結果の上限に収まる。
pub const SOCKET_MESSAGE_BYTES: usize = 512 * 1024;
/// 通信の大きさの上限。本文は UTF-8 のバイト数で数える。
pub const HTTP_URL_BYTES: usize = 8 * 1024;
pub const HTTP_HEADER_BYTES: usize = 16 * 1024;
pub const HTTP_HEADERS: usize = 64;
pub const HTTP_REQUEST_BYTES: usize = 1024 * 1024;
pub const HTTP_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
/// `fetch` がバイト列のまま扱う本文の上限。送信と応答のどちらにも使う。
pub const HTTP_RAW_BYTES: usize = 8 * 1024 * 1024;
/// `Image` が取得する https の画像一件の上限。同梱する素材と同じ値。
pub const HTTP_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// 機密情報一件の上限。鍵やトークンを想定し、大きなデータの保存には使わない。
pub const SECRET_VALUE_BYTES: usize = 8 * 1024;
/// 本人確認の理由と、共有する題名、文字列、リンクの上限。
pub const REASON_BYTES: usize = 256;
pub const SHARE_TITLE_BYTES: usize = 256;
pub const SHARE_TEXT_BYTES: usize = 64 * 1024;
/// OS 固有の機能に渡す引数と、返す JSON の上限。
pub const NATIVE_ARGS_BYTES: usize = 64 * 1024;
/// 写真に保存する画像か動画、一件の上限。
pub const PHOTO_SAVE_BYTES: usize = 8 * 1024 * 1024;
pub const NATIVE_REPLY_BYTES: usize = 4 * 1024 * 1024;
/// 機能と手続きの名前の上限。
pub const NATIVE_NAME_BYTES: usize = 64;

/// 押下の中でだけ受け付ける、OS の画面を開く手続き。機能名と手続き名の組。
pub const NATIVE_PROMPTS: [(&str, &str); 8] = [
	("contacts", "pick"),
	("photos", "pick"),
	("purchases", "purchase"),
	("purchases", "restore"),
	("purchases", "manageSubscriptions"),
	("review", "request"),
	// ほかのアプリを開くので、Linking.openURL と同じ条件にする。
	("system", "openURL"),
	("appleSignIn", "signIn"),
];

/// ホストが結果を返せる種類。許可や端末の設定は操作時にも確かめる。
#[derive(Clone, Copy, Default)]
pub struct ServiceSupport {
	pub network: bool,
	pub secrets: bool,
	pub biometrics: bool,
	pub share: bool,
	/// 利用者が選ぶファイルの読み込みと書き出し。
	pub picker: bool,
	/// クリップボードの読み取りと画像の書き込み。
	pub clipboard: bool,
	/// [`ServiceRequest::Native`] で使える機能の名前。ホストに組み込んだものだけを並べる。
	pub native: &'static [&'static str],
	/// WebSocket の接続。
	pub websocket: bool,
}

/// OS 固有の機能への一回の呼び出し。引数と結果は JSON の文字列で受け渡す。
///
/// 機能ごとの型は SDK とホストの間で決め、Engine は名前と大きさだけを確かめる。
pub struct NativeCall {
	/// 機能の名前。例: "contacts"、"liveActivities"。
	pub module: String,
	/// 手続きの名前。例: "query"、"start"。
	pub method: String,
	/// JSON の値。引数がなければ "null"。
	pub args: String,
}

/// 選ぶ画面に出すファイルの種類。
#[derive(Clone, Copy)]
pub enum PickKind {
	Any,
	Image,
	Text,
}

/// 利用者が選んだ一件。場所は渡さず、表示名と内容だけを持つ。
pub struct PickedFile {
	pub name: String,
	pub data: Vec<u8>,
}

/// 認証情報を暗黙に付けず、転送もたどらない一回の通信。
pub struct HttpRequest {
	pub method: String,
	pub url: String,
	pub headers: Vec<(String, String)>,
	pub body: Option<Vec<u8>>,
	/// `fetch` の依頼。UTF-8 でない本文と転送の応答も、そのまま返す。転送はたどらない。
	pub raw: bool,
	/// `Image` のための取得。結果は [`ServiceReply::Image`] で返し、転送はたどる。
	/// https の依頼は、http の転送先へは進まない。
	pub binary: bool,
}

impl HttpRequest {
	/// 画像を一件取得する依頼。認証情報やヘッダーは付けない。
	pub fn image(url: String) -> Self {
		Self {
			method: "GET".to_owned(),
			url,
			headers: Vec::new(),
			body: None,
			raw: false,
			binary: true,
		}
	}

	/// 応答の本文として受け取る上限。ホストは、超えた分を読まずに打ち切る。
	pub fn response_limit(&self) -> usize {
		if self.binary {
			HTTP_IMAGE_BYTES
		} else if self.raw {
			HTTP_RAW_BYTES
		} else {
			HTTP_RESPONSE_BYTES
		}
	}
}

/// 上限まで読み終えた応答。ヘッダー名は小文字にする。
pub struct HttpResponse {
	pub status: u16,
	pub headers: Vec<(String, String)>,
	pub body: Vec<u8>,
}

/// OS の鍵の保管場所に対する操作。
pub enum SecretOp {
	Get(String),
	Set(String, String),
	Remove(String),
}

/// OS の共有画面に渡す内容。空の項目は使わない。
pub struct ShareContent {
	pub title: String,
	pub text: String,
	pub url: String,
}

/// ホストが受け付ける依頼。渡す前に Engine が [`Self::validate`] で検査する。
pub enum ServiceRequest {
	Http(HttpRequest),
	Secret(SecretOp),
	/// 理由を表示して、生体認証で本人かを確かめる。
	Authenticate(String),
	Share(ShareContent),
	/// 利用者にファイルを一件選んでもらう。
	PickFile(PickKind),
	/// 利用者が選ぶ場所に、表示名の候補を付けて書き出す。
	ExportFile {
		name: String,
		data: Vec<u8>,
	},
	/// クリップボードの文字列を読む。
	ReadClipboardText,
	/// クリップボードの画像を PNG で読む。
	ReadClipboardImage,
	/// PNG の画像をクリップボードに書く。
	WriteClipboardImage(Vec<u8>),
	/// OS 固有の機能を呼ぶ。
	Native(NativeCall),
	Socket(SocketOp),
}

/// WebSocket への操作。番号はアプリが付け、ホストは画面の作り直しをまたいで区別する。
pub enum SocketOp {
	/// `wss://` か `ws://` の接続を始める。開いたことは受信で知らせる。
	Open { socket: u32, url: String },
	/// 文字列を一件送る。
	Send { socket: u32, data: String },
	/// 次の出来事を一件待つ。結果は [`ServiceReply::Json`]。
	Receive { socket: u32 },
	/// 閉じる。閉じたことも受信で知らせる。
	Close { socket: u32, code: u16 },
}

/// 依頼に対応する結果。値のない成功は Done。
pub enum ServiceReply {
	Http(HttpResponse),
	/// 読み取った値。未登録のキーは None。
	Secret(Option<String>),
	/// 選ばれたファイル。
	File(PickedFile),
	/// クリップボードの文字列。なければ None。
	ClipboardText(Option<String>),
	/// クリップボードの PNG 画像。なければ None。
	ClipboardImage(Option<Vec<u8>>),
	/// OS 固有の機能が返した JSON の値。
	Json(String),
	/// [`HttpRequest::binary`] の依頼で取得した中身。
	Image(Vec<u8>),
	Done,
}

impl HttpRequest {
	/// https の宛先だけを許す。
	pub fn valid_url(url: &str) -> bool {
		url.strip_prefix("https://").is_some_and(Self::valid_place)
	}

	/// https と http の宛先を許す。http を使えるかは、アプリの設定を持つ Engine が決める。
	pub fn valid_address(url: &str) -> bool {
		Self::valid_url(url) || url.strip_prefix("http://").is_some_and(Self::valid_place)
	}

	/// 形式の後ろを調べる。利用者情報、断片、エスケープしていない文字は受け付けない。
	fn valid_place(rest: &str) -> bool {
		let end = rest.find(['/', '?']).unwrap_or(rest.len());
		let (authority, path) = rest.split_at(end);

		!authority.is_empty()
			&& authority
				.bytes()
				.all(|b| b.is_ascii_alphanumeric() || b"-.:[]".contains(&b))
			&& path
				.bytes()
				.all(|b| b.is_ascii_graphic() && !b"#\\".contains(&b))
	}

	/// 接続の管理に使う名前と、ブラウザが設定を認めない名前を除く。
	fn valid_header(name: &str, value: &str) -> bool {
		const RESERVED: [&str; 20] = [
			"accept-charset",
			"accept-encoding",
			"connection",
			"content-length",
			"cookie",
			"cookie2",
			"date",
			"dnt",
			"expect",
			"host",
			"keep-alive",
			"origin",
			"permissions-policy",
			"referer",
			"set-cookie",
			"te",
			"trailer",
			"transfer-encoding",
			"upgrade",
			"via",
		];
		!name.is_empty()
			&& name.bytes().all(|b| {
				b.is_ascii_lowercase() || b.is_ascii_digit() || b"!#$%&'*+-.^_`|~".contains(&b)
			})
			&& !RESERVED.contains(&name)
			&& !["access-control-", "proxy-", "sec-"]
				.iter()
				.any(|prefix| name.starts_with(prefix))
			&& value.trim() == value
			&& value
				.bytes()
				.all(|b| b == b'\t' || (b' '..=b'~').contains(&b))
	}

	/// 行の区切りの混入や、同じヘッダーの重複を OS に渡す前に拒否する。
	fn validate(&self) -> Result<(), DeviceError> {
		let size: usize = self.headers.iter().map(|(k, v)| k.len() + v.len()).sum();
		let limit = if self.raw {
			HTTP_RAW_BYTES
		} else {
			HTTP_REQUEST_BYTES
		};

		if self.url.len() > HTTP_URL_BYTES
			|| self.headers.len() > HTTP_HEADERS
			|| size > HTTP_HEADER_BYTES
			|| self.body.as_ref().is_some_and(|b| b.len() > limit)
		{
			return Err(DeviceError::TooLarge);
		}

		let bodiless = matches!(self.method.as_str(), "GET" | "HEAD");

		let known = matches!(
			self.method.as_str(),
			"GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE"
		) || (self.raw && self.method == "OPTIONS");

		if !known || (bodiless && self.body.is_some()) || !Self::valid_address(&self.url) {
			return Err(DeviceError::Invalid);
		}

		for (index, (name, value)) in self.headers.iter().enumerate() {
			let repeated = self.headers[..index].iter().any(|(other, _)| other == name);

			if repeated || !Self::valid_header(name, value) {
				return Err(DeviceError::Invalid);
			}
		}

		Ok(())
	}
}

impl ServiceRequest {
	/// 暗号化しない `http://` か `ws://` の宛先を使うか。
	pub fn is_plain(&self) -> bool {
		match self {
			Self::Http(request) => request.url.starts_with("http://"),
			Self::Socket(SocketOp::Open { url, .. }) => url.starts_with("ws://"),
			_ => false,
		}
	}
}

impl SocketOp {
	/// 宛先と大きさを確かめる。平文の `ws://` を使えるかは Engine が決める。
	pub fn validate(&self) -> Result<(), DeviceError> {
		match self {
			Self::Open { url, .. } => {
				if url.len() > HTTP_URL_BYTES {
					return Err(DeviceError::TooLarge);
				}

				let valid = url
					.strip_prefix("wss://")
					.or_else(|| url.strip_prefix("ws://"))
					.is_some_and(HttpRequest::valid_place);

				valid.then_some(()).ok_or(DeviceError::Invalid)
			}
			Self::Send { data, .. } if data.len() > SOCKET_MESSAGE_BYTES => {
				Err(DeviceError::TooLarge)
			}
			Self::Close { code, .. } if *code != 1000 && !(3000..=4999).contains(code) => {
				Err(DeviceError::Invalid)
			}
			Self::Send { .. } | Self::Receive { .. } | Self::Close { .. } => Ok(()),
		}
	}
}

impl ServiceReply {
	/// 画像の取得の結果を、状態の番号と大きさを確かめて作る。
	pub fn image(status: u16, data: Vec<u8>) -> Result<Self, DeviceError> {
		if !(200..=299).contains(&status) {
			return Err(DeviceError::Io);
		}

		if data.len() > HTTP_IMAGE_BYTES {
			return Err(DeviceError::TooLarge);
		}

		Ok(Self::Image(data))
	}
}

impl HttpResponse {
	/// ホストの値を検査し、画面側で使わない cookie を取り除く。
	///
	/// 転送の応答と本文の文字は、依頼の種類を知る Engine が確かめる。
	pub fn new(
		status: u16,
		headers: impl IntoIterator<Item = (String, String)>,
		body: Vec<u8>,
	) -> Result<Self, DeviceError> {
		if !(200..=599).contains(&status) {
			return Err(DeviceError::Io);
		}

		if body.len() > HTTP_RAW_BYTES {
			return Err(DeviceError::TooLarge);
		}

		let mut kept: Vec<(String, String)> = Vec::new();
		let mut size = 0;

		for (name, value) in headers {
			let name = name.to_ascii_lowercase();

			if matches!(name.as_str(), "set-cookie" | "set-cookie2") {
				continue;
			}

			size += name.len() + value.len();

			if size > HTTP_HEADER_BYTES * 4 {
				return Err(DeviceError::TooLarge);
			}

			match kept.iter_mut().find(|(other, _)| *other == name) {
				Some((_, current)) => {
					current.push_str(", ");
					current.push_str(&value);
				}
				None => kept.push((name, value)),
			}
		}

		Ok(Self {
			status,
			headers: kept,
			body,
		})
	}

	/// `ruvo/network` に返す本文。転送の応答、大きすぎる本文と UTF-8 でない本文は失敗とする。
	pub fn into_text(self) -> Result<String, DeviceError> {
		// 転送は認証用のヘッダーを別の宛先に渡しうるため、たどらずに失敗とする。
		if matches!(self.status, 301 | 302 | 303 | 307 | 308) {
			return Err(DeviceError::Io);
		}

		if self.body.len() > HTTP_RESPONSE_BYTES {
			return Err(DeviceError::TooLarge);
		}

		let mut body = String::from_utf8(self.body).map_err(|_| DeviceError::Corrupt)?;

		if body.starts_with('\u{feff}') {
			body.replace_range(..'\u{feff}'.len_utf8(), "");
		}

		Ok(body)
	}
}

impl SecretOp {
	/// 設定と同じ名前の規則に、秘密用の小さな上限を重ねる。
	fn validate(&self) -> Result<(), DeviceError> {
		let (key, value) = match self {
			Self::Get(key) | Self::Remove(key) => (key, ""),
			Self::Set(key, value) => (key, value.as_str()),
		};

		crate::StorageOp::validate_pair(key, value)?;

		if value.len() > SECRET_VALUE_BYTES {
			return Err(DeviceError::TooLarge);
		}

		Ok(())
	}
}

impl ShareContent {
	/// 文字列かリンクのどちらかを必須とし、アプリ内の経路やファイルは渡さない。
	fn validate(&self) -> Result<(), DeviceError> {
		if self.title.len() > SHARE_TITLE_BYTES
			|| self.text.len() > SHARE_TEXT_BYTES
			|| self.url.len() > HTTP_URL_BYTES
		{
			return Err(DeviceError::TooLarge);
		}

		let (address, _) = self.url.split_once('#').unwrap_or((self.url.as_str(), ""));

		if (self.text.is_empty() && self.url.is_empty())
			|| self.title.chars().any(char::is_control)
			|| self.text.contains('\0')
			|| (!self.url.is_empty()
				&& (!HttpRequest::valid_url(address)
					|| !self.url.bytes().all(|b| b.is_ascii_graphic())))
		{
			return Err(DeviceError::Invalid);
		}

		Ok(())
	}
}

impl NativeCall {
	/// 名前は英数字で始まる短い識別子に限る。引数は JSON として読めるものだけを渡す。
	fn validate(&self) -> Result<(), DeviceError> {
		if self.args.len() > Self::args_limit(&self.module, &self.method) {
			return Err(DeviceError::TooLarge);
		}

		let name = |text: &str| {
			!text.is_empty()
				&& text.len() <= NATIVE_NAME_BYTES
				&& text.bytes().next().is_some_and(|b| b.is_ascii_alphabetic())
				&& text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
		};

		if !name(&self.module) || !name(&self.method) || self.args.contains('\0') {
			return Err(DeviceError::Invalid);
		}

		Ok(())
	}

	/// 引数の上限。ファイルの中身を base64 で渡す手続きだけは大きくする。
	pub fn args_limit(module: &str, method: &str) -> usize {
		match (module, method) {
			// 残りの 1 KiB は、種類や名前の分。
			("photos", "save") | ("pdf", "store") | ("quickLook", "open") => {
				PHOTO_SAVE_BYTES.div_ceil(3) * 4 + 1024
			}
			_ => NATIVE_ARGS_BYTES,
		}
	}

	/// OS の画面を開くため、押下を必要とする手続きか。
	pub fn is_prompt(&self) -> bool {
		NATIVE_PROMPTS
			.iter()
			.any(|(module, method)| *module == self.module && *method == self.method)
	}
}

impl ServiceRequest {
	/// SDK を経由しない依頼も含めて、OS に渡す前に大きさと形式を確かめる。
	pub fn validate(&self) -> Result<(), DeviceError> {
		match self {
			Self::Http(request) => request.validate(),
			Self::Secret(op) => op.validate(),
			Self::Authenticate(reason) if reason.len() > REASON_BYTES => Err(DeviceError::TooLarge),
			Self::Authenticate(reason) => {
				if reason.trim().is_empty() || reason.chars().any(char::is_control) {
					return Err(DeviceError::Invalid);
				}

				Ok(())
			}
			Self::Share(content) => content.validate(),
			Self::Native(call) => call.validate(),
			Self::Socket(op) => op.validate(),
			Self::PickFile(_) | Self::ReadClipboardText | Self::ReadClipboardImage => Ok(()),
			Self::WriteClipboardImage(data) => {
				if data.len() > crate::FILE_BYTES {
					return Err(DeviceError::TooLarge);
				}

				if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
					return Err(DeviceError::Invalid);
				}

				Ok(())
			}
			Self::ExportFile { name, data } => {
				crate::FileOp::validate_text(name, "")?;

				if data.len() > crate::FILE_BYTES {
					return Err(DeviceError::TooLarge);
				}

				Ok(())
			}
		}
	}

	/// 画面を開くため、押下を必要とし、同時に一件だけ受け付ける依頼か。
	pub fn is_prompt(&self) -> bool {
		if let Self::Native(call) = self {
			return call.is_prompt();
		}

		matches!(
			self,
			Self::Authenticate(_)
				| Self::Share(_)
				| Self::PickFile(_)
				| Self::ExportFile { .. }
				| Self::ReadClipboardText
				| Self::ReadClipboardImage
				| Self::WriteClipboardImage(_)
		)
	}
}

impl ServiceSupport {
	/// 依頼の種類にホストが対応しているかを返す。
	pub fn accepts(self, request: &ServiceRequest) -> bool {
		match request {
			ServiceRequest::Http(_) => self.network,
			ServiceRequest::Secret(_) => self.secrets,
			ServiceRequest::Authenticate(_) => self.biometrics,
			ServiceRequest::Share(_) => self.share,
			ServiceRequest::PickFile(_) | ServiceRequest::ExportFile { .. } => self.picker,
			ServiceRequest::ReadClipboardText
			| ServiceRequest::ReadClipboardImage
			| ServiceRequest::WriteClipboardImage(_) => self.clipboard,
			ServiceRequest::Native(call) => self.native.contains(&call.module.as_str()),
			ServiceRequest::Socket(_) => self.websocket,
		}
	}
}
