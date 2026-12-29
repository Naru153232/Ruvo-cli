//! 支援技術に見せる要素の型。意味は WAI-ARIA の同じ名前の役割と属性に合わせる。

use crate::{NodeId, Rect};

/// 支援技術に見せる要素。ホストが一覧をOSの形式に直す。
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticsNode {
	pub id: NodeId,
	pub role: Role,
	pub label: String,
	/// 入力欄の文字、または `aria-valuetext`。パスワードの欄では常に `None`。
	pub value: Option<String>,
	pub bounds: Rect,
	pub focused: bool,
	pub disabled: bool,
	/// 押すとクリックになるか。無効な要素でも変わらない。
	pub pressable: bool,
	pub state: SemanticsState,
}

/// 要素の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
	Button,
	TextInput,
	Text,
	Image,
	Link,
	Heading,
	Checkbox,
	Radio,
	Switch,
	Tab,
	Slider,
	ProgressBar,
	/// 重ねて表示する画面。名前があるときだけ伝え、中の要素はそのまま読む。
	Dialog,
	/// タブの並び。名前があるときだけ伝え、中のタブはそのまま読む。
	TabList,
	/// ラジオボタンのまとまり。以下 [`Role::Search`] までは、[`Role::TabList`] と同じ入れ物。
	RadioGroup,
	List,
	ListItem,
	Menu,
	ToolBar,
	/// 検索の欄とボタンのまとまり。
	Search,
	MenuItem,
	/// 押すと候補を開く部品。
	ComboBox,
	/// 増減できる数の部品。
	SpinButton,
	/// 階層を開閉できる一覧。[`Role::TabList`] と同じ入れ物。
	Tree,
	/// 階層のある一覧の1行。深さは [`SemanticsState::level`] で伝える。
	TreeItem,
	/// 役割はないが、中の文字をまとめて一つとして読む要素。
	Group,
}

/// 役割に加えて伝える状態。`None` は、その状態を持たない要素を表す。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SemanticsState {
	/// チェック、スイッチ、切り替えボタンのオンとオフ。
	pub checked: Option<Checked>,
	pub selected: Option<bool>,
	pub expanded: Option<bool>,
	/// 見出しと、階層のある一覧の行の深さ。1から始まる。
	pub level: Option<u8>,
	/// スライダーと進み具合の値。
	pub range: Option<ValueRange>,
	/// 名前の後に読み上げる補足。
	pub description: Option<String>,
	pub live: Live,
	/// 改行を入れられる入力欄か。
	pub multiline: bool,
	/// 内容を更新している途中か。
	pub busy: bool,
	/// 値を1段階ずつ増減できるか。
	pub adjustable: bool,
	/// 自動テストが要素を探すときの名前。
	pub identifier: Option<String>,
	/// 読み上げる言語のタグ (BCP 47)。端末の言語と同じなら `None`。
	pub language: Option<String>,
	/// 押す、増減する以外にアプリが用意した操作。
	pub actions: Vec<SemanticsAction>,
}

/// 支援技術のメニューから選べる操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticsAction {
	/// アプリに渡す名前。
	pub name: String,
	/// 利用者に見せる名前。
	pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Checked {
	False,
	True,
	/// 一部だけが選ばれている。
	Mixed,
}

/// 値の範囲。`min <= now <= max` を満たす。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
	pub min: f32,
	pub max: f32,
	/// 進み具合が分からない間は `None`。
	pub now: Option<f32>,
}

/// 内容が変わったときに、フォーカスを移さずに読み上げるか。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Live {
	#[default]
	Off,
	/// いまの読み上げが終わってから伝える。
	Polite,
	/// いまの読み上げを止めて伝える。
	Assertive,
}
