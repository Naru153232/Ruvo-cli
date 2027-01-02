//! JSX の集計と同じ走査で、移行や代替表示の確認が必要な SDK の部品だけを記録する。

use oxc::ast::ast::{
	IdentifierReference, JSXAttributeItem, JSXAttributeName, JSXElementName, JSXMemberExpression,
	JSXMemberExpressionObject, JSXOpeningElement,
};
use oxc::span::GetSpan;
use serde::{Deserialize, Serialize};

use super::Elements;
use crate::keys::Marked;

/// 診断文や対象 OS は保存せず、設定だけの変更でも CLI で再判定する。
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Component {
	NativeBottomTabs,
	NativeBottomTab,
	Tabs,
	GlassPanel,
	SymbolView,
	AppleSignInButton,
	WebView,
	PdfView,
	/// ルートの公開名にない部品。実際の型エラーがあったときだけ候補を案内する。
	Missing(String),
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ComponentUse {
	pub component: Component,
	pub line: u32,
	pub column: u32,
}

pub(super) enum Binding {
	Host,
	Named(Component),
	Namespace(String),
}

/// 同名でも別のライブラリから来た部品には適用しない。
pub(super) fn component(module: &str, name: &str) -> Option<Component> {
	Some(match (module, name) {
		("ruvo/native-tabs", "NativeBottomTabs") => Component::NativeBottomTabs,
		("ruvo/native-tabs", "NativeBottomTab") => Component::NativeBottomTab,
		("ruvo" | "ruvo/picker", "Tabs") => Component::Tabs,
		("ruvo" | "ruvo/glass-panel", "GlassPanel") => Component::GlassPanel,
		("ruvo" | "ruvo/symbol-view", "SymbolView") => Component::SymbolView,
		("ruvo/apple-sign-in", "AppleSignInButton") => Component::AppleSignInButton,
		("ruvo/web-view", "WebView") => Component::WebView,
		("ruvo/pdf-view", "PdfView") => Component::PdfView,
		("ruvo", name)
			if name.starts_with(|c: char| c.is_ascii_uppercase())
				&& name.len() <= 128
				&& name.bytes().all(|b| b.is_ascii_alphanumeric())
				&& crate::sdk::missing_export(name) =>
		{
			Component::Missing(name.to_owned())
		}
		_ => return None,
	})
}

/// 展開した属性に代替の表示があるかは実行まで分からない。
fn has_fallback(opening: &JSXOpeningElement<'_>) -> bool {
	opening.attributes.iter().any(|item| match item {
		JSXAttributeItem::SpreadAttribute(_) => true,
		JSXAttributeItem::Attribute(attr) => {
			matches!(&attr.name, JSXAttributeName::Identifier(name) if name.name == "fallback")
		}
	})
}

impl Elements<'_> {
	/// 参照から import の束縛を引く。同じ名前のローカル変数や引数は対象外。
	fn binding(&self, tag: &IdentifierReference<'_>) -> Option<&Binding> {
		let id = self
			.scoping
			.get_reference(tag.reference_id.get()?)
			.symbol_id()?;

		self.bindings.get(&id)
	}

	/// 名前空間の import と NativeBottomTab.View にも対応する。各 Item では重複させない。
	fn member(&self, member: &JSXMemberExpression<'_>) -> Option<Component> {
		match &member.object {
			JSXMemberExpressionObject::IdentifierReference(tag) => match self.binding(tag)? {
				Binding::Namespace(module) => component(module, member.property.name.as_str()),
				Binding::Named(component)
					if member.property.name == "View"
						&& (component == &Component::NativeBottomTab
							|| matches!(component, Component::Missing(name) if name == "NativeBottomTab")) =>
				{
					Some(component.clone())
				}
				_ => None,
			},
			JSXMemberExpressionObject::MemberExpression(inner)
				if member.property.name == "View"
					&& inner.property.name == "NativeBottomTab"
					&& let JSXMemberExpressionObject::IdentifierReference(tag) = &inner.object
					&& let Some(Binding::Namespace(module)) = self.binding(tag) =>
			{
				component(module, "NativeBottomTab")
			}
			_ => None,
		}
	}

	/// 開始タグの束縛を一度だけ調べ、固定扱いできる組み込み要素かを返す。
	pub(super) fn inspect(&mut self, opening: &JSXOpeningElement<'_>) -> bool {
		let component = match &opening.name {
			JSXElementName::Identifier(tag) => {
				return matches!(tag.name.as_str(), "view" | "text" | "button" | "image");
			}
			JSXElementName::IdentifierReference(tag) => match self.binding(tag) {
				Some(Binding::Host) => return true,
				Some(Binding::Named(component)) => Some(component.clone()),
				_ => None,
			},
			JSXElementName::MemberExpression(member) => self.member(member),
			_ => None,
		};

		if let Some(component) = component {
			let needs_fallback = matches!(
				component,
				Component::SymbolView
					| Component::AppleSignInButton
					| Component::WebView
					| Component::PdfView
			);

			if !needs_fallback || (!self.conditional && !has_fallback(opening)) {
				self.uses
					.push((opening.name.span().start as usize, component));
			}
		}

		false
	}
}

/// 印を付ける前の位置に戻す。部品ごとにソースの先頭から読み直さない。
pub(super) fn locate(
	mut uses: Vec<(usize, Component)>,
	marked: &Marked,
	source: &str,
) -> Vec<ComponentUse> {
	let (mut previous, mut line, mut column) = (0, 1, 1);

	uses.sort_unstable_by_key(|(start, _)| *start);

	uses.into_iter()
		.map(|(offset, component)| {
			let offset = marked.original(offset);

			for c in source[previous..offset].chars() {
				if c == '\n' {
					line += 1;
					column = 1;
				} else {
					column += 1;
				}
			}

			previous = offset;
			ComponentUse {
				component,
				line,
				column,
			}
		})
		.collect()
}
