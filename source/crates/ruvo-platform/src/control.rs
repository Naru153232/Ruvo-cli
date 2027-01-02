//! スイッチや進行状況など、OS が用意する小さな操作部品。
//!
//! 値と色はアプリが決め、Engine は位置と一緒にホストへ渡す。ホストは OS の部品を描画面の上に
//! 置き、利用者の操作を [`ControlEvent`] で返す。部品を持たないホストでは Engine が描く。

use crate::Color;

/// 操作部品の種類。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ControlKind {
	Switch,
	Checkbox,
	Radio,
	Slider,
	Progress,
	Spinner,
	/// 横に並べた選択肢から1つを選ぶ。
	Segments,
	/// 減らすボタンと増やすボタン。
	Stepper,
	/// 何枚目のページかを示す点。
	Pages,
	/// 縦に回して1つを選ぶ。値は番号、`items` は候補。
	Wheel,
	/// 画面に埋め込む日付。文字の値は `YYYY-MM-DD`。
	Date,
	/// 画面に埋め込む時刻。文字の値は `HH:MM`。
	Time,
	/// 画面に埋め込む日付と時刻。文字の値は `YYYY-MM-DDTHH:MM`。
	DateTime,
	/// 日を何日でも選べる暦。文字の値は、日付をコンマで並べたもの。
	Days,
	/// 色を選ぶ。文字の値は `#rrggbbaa`。
	Color,
	/// 押すと候補のメニューを開く。値は番号、`items` は候補。
	Select,
	/// 量を示す計器。値は 0 から 1 の割合。
	Gauge,
	/// 円で示す進行状況。値は 0 から 1 の割合。
	Ring,
	/// OS のボタン。`items` の先頭が文字で、押すと `Change(1)`。
	/// `menu-…` の見せ方は `text` が長押しメニューと同じ JSON。開閉の通知も長押しと同じ。
	Button,
	/// 候補の付いた入力欄。文字の値と、`items` の候補。
	Combo,
	/// 検索欄。文字の値。
	Search,
	/// 星の評価。値は星の数、`items` の数が最大。
	Rating,
	/// 許可を尋ねずに貼り付けるボタン。押すと、クリップボードの文字を `Text` で返す。
	Paste,
	/// OS のシートで見せる面の印。`items` は止まる高さ (px)、`value` は最初の番号。
	Sheet,
}

impl ControlKind {
	/// すべての種類。
	pub const ALL: [Self; 24] = [
		Self::Switch,
		Self::Checkbox,
		Self::Radio,
		Self::Slider,
		Self::Progress,
		Self::Spinner,
		Self::Segments,
		Self::Stepper,
		Self::Pages,
		Self::Wheel,
		Self::Date,
		Self::Time,
		Self::DateTime,
		Self::Days,
		Self::Color,
		Self::Select,
		Self::Gauge,
		Self::Ring,
		Self::Button,
		Self::Combo,
		Self::Search,
		Self::Rating,
		Self::Paste,
		Self::Sheet,
	];

	/// SDK と共通の名前。
	pub fn name(self) -> &'static str {
		match self {
			Self::Switch => "switch",
			Self::Checkbox => "checkbox",
			Self::Radio => "radio",
			Self::Slider => "slider",
			Self::Progress => "progress",
			Self::Spinner => "spinner",
			Self::Segments => "segments",
			Self::Stepper => "stepper",
			Self::Pages => "pages",
			Self::Wheel => "wheel",
			Self::Date => "date",
			Self::Time => "time",
			Self::DateTime => "datetime",
			Self::Days => "days",
			Self::Color => "color",
			Self::Select => "select",
			Self::Gauge => "gauge",
			Self::Ring => "ring",
			Self::Button => "button",
			Self::Combo => "combo",
			Self::Search => "search",
			Self::Rating => "rating",
			Self::Paste => "paste",
			Self::Sheet => "sheet",
		}
	}

	/// 名前から種類を探す。
	pub fn parse(name: &str) -> Option<Self> {
		Self::ALL.into_iter().find(|kind| kind.name() == name)
	}
}

/// 操作部品の今の値と見た目。
#[derive(Clone, Debug, PartialEq)]
pub struct Control {
	pub kind: ControlKind,
	/// 見せ方の名前。空なら標準。`graphical`、`wheel`、`circular`、`prominent` など。
	pub variant: String,
	/// 入り切りは 0 か 1、スライダーと進行状況は 0 から 1 の割合、選択肢とページは番号。
	/// 終わりの分からない進行状況は None。
	pub value: Option<f32>,
	/// 日付、色、入力欄などの、文字で表す値。形は [`ControlKind`] に書く。
	pub text: String,
	/// 値がないときに見せる文字。
	pub placeholder: String,
	/// 日付と時刻の範囲。`text` と同じ形で、空なら限りなし。
	pub min: String,
	pub max: String,
	/// 時刻の分の刻み。
	pub step: u8,
	/// 選択肢の文字。ページでは、枚数だけ空の文字を並べる。
	pub items: Vec<String>,
	/// 増やすと減らすのうち、押せない側。
	pub at_min: bool,
	pub at_max: bool,
	pub disabled: bool,
	/// 0 から 1。操作できないときの薄さも含む。
	pub opacity: f32,
	/// 選んでいる部分の色。None なら OS の標準の色。
	pub tint: Option<Color>,
	/// 選んでいない部分の色。
	pub track: Option<Color>,
	/// つまみの色。
	pub thumb: Option<Color>,
}

impl Control {
	/// 値も色もない、標準の部品。
	pub fn new(kind: ControlKind) -> Self {
		Self {
			kind,
			variant: String::new(),
			value: None,
			text: String::new(),
			placeholder: String::new(),
			min: String::new(),
			max: String::new(),
			step: 1,
			items: Vec::new(),
			at_min: false,
			at_max: false,
			disabled: false,
			opacity: 1.0,
			tint: None,
			track: None,
			thumb: None,
		}
	}

	/// 入っているか。
	pub fn is_on(&self) -> bool {
		self.value.unwrap_or_default() >= 0.5
	}
}

/// ホストが持つ操作部品の、標準の大きさとできること。
#[derive(Clone, Debug, PartialEq)]
pub struct ControlSupport {
	pub kind: ControlKind,
	/// [`Control::variant`] と同じ名前。見せ方ごとに大きさが違うので、別の一件にする。
	pub variant: &'static str,
	/// 論理ピクセルの大きさ。0 の側は、アプリの指定に合わせて伸び縮みする。
	pub width: f32,
	pub height: f32,
	/// 変えられる色の名前 (`tint`、`track`、`thumb`) と、終わりの分からない進行状況を
	/// 見せられることを表す `indeterminate` のうちのいくつか。
	pub options: &'static [&'static str],
}

/// 利用者が操作部品を動かした。
#[derive(Clone, Debug, PartialEq)]
pub enum ControlEvent {
	/// スライダーを動かし始めた。
	Start,
	/// 値が変わった。意味は [`Control::value`] と同じ。増減のボタンは -1 か 1。
	Change(f32),
	/// 文字の値が変わった。意味は [`Control::text`] と同じ。
	///
	/// 入力欄では、日本語の変換中は送らない。変換中に届いた値で書き直さない。
	Text(String),
	/// スライダーから手を離したか、入力欄で決定のキーを押した。
	End,
}
