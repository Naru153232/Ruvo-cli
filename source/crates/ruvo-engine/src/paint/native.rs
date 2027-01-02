//! 動画とネイティブの部品を重ねる表示に変換し、必要な絵柄を用意する。

use ruvo_platform::{Color, NodeId, Rect, Scene, Size};

use super::{Painter, content_rect};
use crate::tree::Node;

impl Painter<'_> {
	/// 動画の要素の中身の枠に、OS の再生の表示を重ねる。開いていない動画なら何もしない。
	pub(super) fn video(&mut self, id: NodeId, node: &Node, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};
		let media = element
			.props
			.get("player")
			.and_then(serde_json::Value::as_u64);
		let Some(media) = media.filter(|media| *media > 0) else {
			return;
		};
		let content = ruvo_platform::OverlayContent::Video {
			media,
			fit: ruvo_platform::VideoFit::parse(element.text("fit")),
			controls: element
				.props
				.get("controls")
				.and_then(serde_json::Value::as_bool)
				== Some(true),
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);

		self.overlays
			.add(id, content, content_rect(node, rect), screen);
	}

	/// ネイティブの部品の中身の枠に、OS の表示を重ねる。
	pub(super) fn native_view(&mut self, id: NodeId, node: &Node, rect: Rect) {
		let Some(element) = node.element() else {
			return;
		};
		let (Some(module), Some(data)) = (element.text("view"), element.text("data")) else {
			return;
		};
		let icons = if element.uses_icon_slots() {
			node.children
				.iter()
				.map(|id| self.icon_scene(*id))
				.collect()
		} else {
			Vec::new()
		};
		let content = ruvo_platform::OverlayContent::Native {
			module: module.to_owned(),
			icons,
			// 絵柄は OS が描くので、タブの選択色などの CSS の文字の色を知らせる。
			data: if module == "symbol" {
				with_color(data, node.style.text.visible_color())
			} else {
				data.to_owned()
			},
		};
		let screen = Rect::new(0.0, 0.0, self.viewport.width, self.viewport.height);

		self.overlays
			.add(id, content, content_rect(node, rect), screen);
	}

	/// 要素の中で最初に見つかる画像か `svg` を、左上を原点にした別の画面として描く。
	///
	/// OS の部品に渡す絵柄は、画面に出さない (`visibility: hidden`) ので、ここで描く。
	fn icon_scene(&mut self, id: NodeId) -> Option<Scene> {
		let tree = self.tree;
		let node = tree.nodes.get(&id)?;

		if !matches!(node.tag(), "image" | "svg") {
			return node
				.children
				.iter()
				.find_map(|child| self.icon_scene(*child));
		}

		let size = Size {
			width: node.layout.rect.width,
			height: node.layout.rect.height,
		};
		let held = std::mem::take(&mut self.commands);

		self.image(
			node,
			&node.style,
			Rect::new(0.0, 0.0, size.width, size.height),
		);

		let commands = std::mem::replace(&mut self.commands, held);

		(!commands.is_empty()).then(|| Scene {
			size,
			scale: self.viewport.scale,
			background: Color::TRANSPARENT,
			commands,
		})
	}
}

/// 部品の値の `props` に、`inherited` として色を `#rrggbb` で足す。読めない値はそのまま返す。
fn with_color(data: &str, color: Color) -> String {
	let Ok(mut value) = serde_json::from_str::<serde_json::Value>(data) else {
		return data.to_owned();
	};
	let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0).round() as u8;

	if let Some(props) = value
		.get_mut("props")
		.and_then(serde_json::Value::as_object_mut)
	{
		let hex = format!(
			"#{:02x}{:02x}{:02x}",
			byte(color.r),
			byte(color.g),
			byte(color.b)
		);

		props.insert("inherited".to_owned(), hex.into());
	}

	value.to_string()
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 絵柄の値に CSS の色が入り、ほかの値は残る。
	#[test]
	fn symbol_receives_the_text_color() {
		let color = Color {
			r: 0.0,
			g: 122.0 / 255.0,
			b: 1.0,
			a: 1.0,
		};
		let data = with_color(r#"{"instance":1,"props":{"name":"house"}}"#, color);
		let value: serde_json::Value = serde_json::from_str(&data).unwrap();

		assert_eq!(value["props"]["inherited"], "#007aff");
		assert_eq!(value["props"]["name"], "house");
		assert_eq!(value["instance"], 1);
	}
}
