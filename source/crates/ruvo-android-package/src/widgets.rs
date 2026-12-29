//! ウィジェット用のリソースとマニフェストの項目を作る。
//!
//! RemoteViews は、API 30 以前では大きさの指定を後から変えられない。親の並べる向き、伸ばし方、
//! 揃え方の組み合わせごとに、部品が1つだけの配置ファイルを用意し、実行時に名前で選ぶ。
//! 名前の付け方は widgets/WidgetViews.java と合わせる。

/// 置いたときの最初の大きさ。利用者は後から変えられる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetSize {
	/// 2 × 2 マス。
	Small,
	/// 4 × 2 マス。
	Medium,
	/// 4 × 4 マス。
	Large,
}

/// 設定ファイルに書かれたウィジェット1つ分。
#[derive(Debug, Clone, Copy)]
pub struct Widget<'a> {
	/// アプリが中身を送るときの名前。検査済みの英小文字、数字、ハイフン。
	pub name: &'a str,
	/// XML の属性に書けるように直した、利用者に見せる名前。
	pub label: &'a str,
	pub size: WidgetSize,
}

const NAMESPACE: &str = "xmlns:android=\"http://schemas.android.com/apk/res/android\"";

/// リソースと Java のクラスに使う名前。元の名前に `_` は使えないので、別の名前と重ならない。
/// 番号と違い、ほかのウィジェットを増減したり並べ替えたりしても変わらない。
pub(crate) fn symbol(name: &str) -> String {
	name.replace('-', "_")
}

impl WidgetSize {
	/// 横と縦のマスの数を返す。
	fn cells(self) -> (u32, u32) {
		match self {
			Self::Small => (2, 2),
			Self::Medium => (4, 2),
			Self::Large => (4, 4),
		}
	}
}

/// マスの数から、古い Android に渡す最小の長さ（dp）を求める。
fn cell_length(cells: u32) -> u32 {
	70 * cells - 30
}

/// `res/` に入れるファイルを、相対パスと中身の組で返す。ウィジェットがなければ空。
pub fn widget_resources(widgets: &[Widget]) -> Vec<(String, Vec<u8>)> {
	if widgets.is_empty() {
		return Vec::new();
	}

	let mut files = layouts();

	for widget in widgets {
		let (columns, rows) = widget.size.cells();
		let (width, height) = (cell_length(columns), cell_length(rows));
		let text = format!(
			"<appwidget-provider {NAMESPACE}\n\
			 \tandroid:minWidth=\"{width}dp\"\n\tandroid:minHeight=\"{height}dp\"\n\
			 \tandroid:targetCellWidth=\"{columns}\"\n\tandroid:targetCellHeight=\"{rows}\"\n\
			 \tandroid:resizeMode=\"horizontal|vertical\"\n\
			 \tandroid:initialLayout=\"@layout/ruvo_widget_root\"\n\
			 \tandroid:updatePeriodMillis=\"0\"\n\
			 \tandroid:widgetCategory=\"home_screen\" />\n"
		);

		files.push((
			format!("xml/ruvo_widget_{}.xml", symbol(widget.name)),
			text.into_bytes(),
		));
	}

	files
}

/// マニフェストの `application` の中に置く受け口を作る。
///
/// クラスは [`crate::AndroidSdk::compile_widgets`] が同じ名前で作る。
pub fn widget_receivers(widgets: &[Widget]) -> String {
	widgets
		.iter()
		.map(|Widget { name, label, .. }| {
			let class = crate::widget_classes::OUTER;
			let symbol = symbol(name);

			// true や数字だけの名前が別の型として読まれないよう、値に前置きを付ける。
			format!(
				"<receiver android:name=\"dev.ruvo.shell.{class}$W_{symbol}\"\n\
				 \t\t\tandroid:exported=\"false\"\n\t\t\tandroid:label=\"{label}\">\n\
				 \t\t\t<intent-filter>\n\
				 \t\t\t\t<action android:name=\"android.appwidget.action.APPWIDGET_UPDATE\" />\n\
				 \t\t\t</intent-filter>\n\
				 \t\t\t<meta-data android:name=\"android.appwidget.provider\"\n\
				 \t\t\t\tandroid:resource=\"@xml/ruvo_widget_{symbol}\" />\n\
				 \t\t\t<meta-data android:name=\"dev.ruvo.widget\" android:value=\"ruvo:{name}\" />\n\
				 \t\t</receiver>\n"
			)
		})
		.collect()
}

/// 部品が1つだけの配置ファイルをすべて作る。
fn layouts() -> Vec<(String, Vec<u8>)> {
	let mut files = Vec::new();
	let mut add = |name: String, tag: &str, attributes: &str| {
		let text = format!("<{tag} {NAMESPACE}\n\t{attributes} />\n");

		files.push((format!("layout/ruvo_widget_{name}.xml"), text.into_bytes()));
	};

	// ホーム画面がこの id を目印に角を丸める。clipToOutline を付けると対象から外れる。
	add(
		"root".into(),
		"LinearLayout",
		"android:id=\"@android:id/background\"\n\tandroid:orientation=\"vertical\"\n\
		 \tandroid:layout_width=\"match_parent\"\n\tandroid:layout_height=\"match_parent\"",
	);
	// 間隔は、余白だけを持つ空の部品で空ける。
	add(
		"gap".into(),
		"FrameLayout",
		"android:id=\"@android:id/content\"\n\
		 \tandroid:layout_width=\"wrap_content\"\n\tandroid:layout_height=\"wrap_content\"",
	);
	add(
		"spring".into(),
		"FrameLayout",
		"android:layout_width=\"0dp\"\n\tandroid:layout_height=\"0dp\"\n\
		 \tandroid:layout_weight=\"1\"",
	);

	for (kind, tag, base) in [
		(
			"row",
			"LinearLayout",
			"android:id=\"@android:id/content\"\n\tandroid:orientation=\"horizontal\"\n\
			 \tandroid:baselineAligned=\"false\"\n\tandroid:clipToOutline=\"true\"",
		),
		(
			"column",
			"LinearLayout",
			"android:id=\"@android:id/content\"\n\tandroid:orientation=\"vertical\"\n\
			 \tandroid:clipToOutline=\"true\"",
		),
		(
			"text",
			"TextView",
			"android:id=\"@android:id/content\"\n\tandroid:ellipsize=\"end\"\n\
			 \tandroid:includeFontPadding=\"false\"\n\tandroid:clipToOutline=\"true\"",
		),
	] {
		for parent in ["row", "column"] {
			for grow in [false, true] {
				for cross in ["start", "center", "end", "stretch"] {
					let stretch = if grow { "_grow" } else { "" };
					let position = placement(parent == "row", grow, cross);

					add(
						format!("{kind}_{parent}{stretch}_{cross}"),
						tag,
						&format!("{base}\n\t{position}"),
					);
				}
			}
		}
	}

	files
}

/// 親の中での大きさと位置を、配置ファイルの属性にする。
fn placement(row: bool, grow: bool, cross: &str) -> String {
	let main = if grow { "0dp" } else { "wrap_content" };
	let side = if cross == "stretch" {
		"match_parent"
	} else {
		"wrap_content"
	};
	let (width, height) = if row { (main, side) } else { (side, main) };
	let mut text =
		format!("android:layout_width=\"{width}\"\n\tandroid:layout_height=\"{height}\"");

	if grow {
		text.push_str("\n\tandroid:layout_weight=\"1\"");
	}

	let gravity = match (row, cross) {
		(_, "stretch") => return text,
		(true, "start") => "top",
		(true, "center") => "center_vertical",
		(true, _) => "bottom",
		(false, "start") => "start",
		(false, "center") => "center_horizontal",
		(false, _) => "end",
	};

	text.push_str(&format!("\n\tandroid:layout_gravity=\"{gravity}\""));
	text
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 8 個を超えても、すべてを名前で分けて登録する。
	#[test]
	fn registers_every_widget_by_name() {
		let names: Vec<_> = (0..40).map(|index| format!("week-{index}")).collect();
		let widgets: Vec<_> = names
			.iter()
			.map(|name| Widget {
				name,
				label: "今週",
				size: WidgetSize::Medium,
			})
			.collect();
		let receivers = widget_receivers(&widgets);
		let files = widget_resources(&widgets);

		assert_eq!(receivers.matches("<receiver ").count(), 40);

		for index in 0..40 {
			let symbol = format!("week_{index}");

			assert!(receivers.contains(&format!("dev.ruvo.shell.AppWidgets$W_{symbol}\"")));
			assert!(receivers.contains(&format!("@xml/ruvo_widget_{symbol}\"")));
			assert!(receivers.contains(&format!("\"ruvo:week-{index}\"")));
			assert!(
				files
					.iter()
					.any(|file| file.0 == format!("xml/ruvo_widget_{symbol}.xml"))
			);
		}
	}
}
