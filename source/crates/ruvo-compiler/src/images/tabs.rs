//! SDK のタブに渡すアイコンのうち、静的な画像 URL を判定する。

use oxc::ast::ast::Expression;

use super::{Images, Property};

impl<'a> Images<'a> {
	/// タブ部品の import 元をたどる。同じ名前のアプリ側の部品は除く。
	pub(super) fn tab_icons(
		&self,
		tag: &Expression<'a>,
		props: &Expression<'a>,
		depth: usize,
	) -> bool {
		if depth == 0 {
			return false;
		}

		let tag = tag.get_inner_expression();

		if let Some(init) = self.initializer(tag) {
			return self.tab_icons(init, props, depth - 1);
		}

		let Expression::StaticMemberExpression(member) = tag else {
			return false;
		};

		match member.property.name.as_str() {
			"Item" if self.tab_group(&member.object, depth) => {
				self.icon(props)
					|| matches!(
						self.property(props, "options", &mut 64),
						Property::Value(options) if self.icon(options)
					)
			}
			"BottomTabs" | "NativeBottomTabs"
				if self
					.imported(&member.object)
					.is_some_and(crate::resolve::is_sdk) =>
			{
				matches!(
					self.property(props, "items", &mut 64),
					Property::Value(items) if self.items(items, depth)
				)
			}
			_ => false,
		}
	}

	/// BottomTab.Item などの Item を持つ SDK の部品か。
	fn tab_group(&self, expr: &Expression<'a>, depth: usize) -> bool {
		if depth == 0 {
			return false;
		}

		let expr = expr.get_inner_expression();

		match expr {
			Expression::StaticMemberExpression(member) => {
				matches!(
					member.property.name.as_str(),
					"Tab" | "BottomTab" | "NativeBottomTab"
				) && self
					.imported(&member.object)
					.is_some_and(crate::resolve::is_sdk)
			}
			_ => self
				.initializer(expr)
				.is_some_and(|init| self.tab_group(init, depth - 1)),
		}
	}

	/// BottomTabs の items に直接指定した配列と、その定数の別名を調べる。
	fn items(&self, expr: &Expression<'a>, depth: usize) -> bool {
		if depth == 0 {
			return false;
		}

		let expr = expr.get_inner_expression();

		match expr {
			Expression::ArrayExpression(array) => array
				.elements
				.iter()
				.any(|item| item.as_expression().is_some_and(|value| self.icon(value))),
			_ => self
				.initializer(expr)
				.is_some_and(|init| self.items(init, depth - 1)),
		}
	}

	/// 同梱素材、部品や関数の指定からは、外部 URL を推測しない。
	fn icon(&self, item: &Expression<'a>) -> bool {
		let keys = ["icon", "selectedIcon", "activeIcon"];

		keys.into_iter().any(|key| {
			let Property::Value(value) = self.property(item, key, &mut 64) else {
				return false;
			};

			matches!(value.get_inner_expression(),
				Expression::StringLiteral(value) if value.value.as_str().is_some_and(|text| self.url(text))
			)
		})
	}
}
