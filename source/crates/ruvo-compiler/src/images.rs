//! 配布する JSX 呼び出しから、ホストで取得する画像だけを選ぶ。

use oxc::ast::AstKind;
use oxc::ast::ast::{CallExpression, Expression, ObjectProperty, ObjectPropertyKind, Program};
use oxc::ast_visit::{Visit, walk};
use oxc::semantic::{Semantic, SemanticBuilder};

/// SDK 自身が持つ汎用の image 実装は呼び出し元で除く。定数の別名は束縛をたどる。
pub(crate) fn remote(program: &Program<'_>, allow_http: bool) -> bool {
	let semantic = SemanticBuilder::new()
		.with_build_nodes(true)
		.build(program)
		.semantic;
	let mut images = Images {
		semantic,
		allow_http,
		found: false,
	};

	images.visit_program(program);
	images.found
}

struct Images<'a> {
	semantic: Semantic<'a>,
	allow_http: bool,
	found: bool,
}

/// 展開や計算したキーで上書きされる場合は、実行時まで値が分からない。
enum Property<'b, 'a> {
	Absent,
	Unknown,
	Value(&'b Expression<'a>),
}

impl<'a> Images<'a> {
	/// 再代入できる値と、同名の引数や分割代入の値は推測しない。
	fn initializer(&self, expr: &Expression<'a>) -> Option<&'a Expression<'a>> {
		let Expression::Identifier(name) = expr else {
			return None;
		};
		let scope = self.semantic.scoping();
		let symbol = scope.get_reference(name.reference_id.get()?).symbol_id()?;
		let AstKind::VariableDeclarator(declaration) =
			self.semantic.symbol_declaration(symbol).kind()
		else {
			return None;
		};

		if !scope.symbol_flags(symbol).is_const_variable()
			|| declaration.id.get_binding_identifier().is_none()
		{
			return None;
		}

		declaration.init.as_ref()
	}

	/// 変換済みの `__m0.default` や `__m0.Image` の読み込み元を調べる。
	fn imported(&self, object: &Expression<'a>) -> Option<&'a str> {
		let Expression::CallExpression(call) = self.initializer(object)? else {
			return None;
		};

		if !matches!(&call.callee, Expression::Identifier(name) if name.name == "__import") {
			return None;
		}

		match call.arguments.first()?.as_expression()? {
			Expression::StringLiteral(id) => id.value.as_str(),
			_ => None,
		}
	}

	/// 実行時に決まる値は外部画像も想定する。循環定義や同じ定数を何度も参照する式でも打ち切る。
	fn address(&self, expr: &Expression<'a>, budget: &mut usize, fallback: bool) -> bool {
		if *budget == 0 {
			return true;
		}

		*budget -= 1;

		match expr.get_inner_expression() {
			Expression::StringLiteral(value) => {
				value.value.as_str().is_some_and(|text| self.url(text))
			}
			Expression::TemplateLiteral(value) => value
				.single_quasi()
				.is_none_or(|text| text.as_str().is_some_and(|text| self.url(text))),
			Expression::NullLiteral(_) => fallback,
			Expression::Identifier(name) if name.name == "undefined" => fallback,
			Expression::Identifier(_) => self
				.initializer(expr.get_inner_expression())
				.is_none_or(|init| self.address(init, budget, fallback)),
			Expression::StaticMemberExpression(member) => {
				member.property.name != "default"
					|| !self
						.imported(&member.object)
						.is_some_and(crate::assets::is_asset)
			}
			Expression::ConditionalExpression(choice) => {
				self.address(&choice.consequent, budget, fallback)
					|| self.address(&choice.alternate, budget, fallback)
			}
			Expression::ObjectExpression(_) => match self.property(expr, "uri", budget) {
				Property::Absent => false,
				Property::Unknown => true,
				Property::Value(value) => self.address(value, budget, false),
			},
			_ => true,
		}
	}

	/// Engine が取得する形式だけを数え、写真や同梱素材の識別子は除く。
	fn url(&self, text: &str) -> bool {
		text.starts_with("https://") || (self.allow_http && text.starts_with("http://"))
	}

	/// オブジェクトの後ろの指定を優先する。定数による展開も同じ規則で扱う。
	fn property<'b>(
		&self,
		expr: &'b Expression<'a>,
		key: &str,
		budget: &mut usize,
	) -> Property<'b, 'a> {
		if *budget == 0 {
			return Property::Unknown;
		}

		*budget -= 1;
		let expr = expr.get_inner_expression();

		if let Some(init) = self.initializer(expr) {
			return self.property(init, key, budget);
		}

		let Expression::ObjectExpression(object) = expr else {
			return Property::Unknown;
		};

		for item in object.properties.iter().rev() {
			match item {
				ObjectPropertyKind::ObjectProperty(item) => match item.key.static_name() {
					Some(name) if name == key => return Property::Value(&item.value),
					None => return Property::Unknown,
					_ => {}
				},
				ObjectPropertyKind::SpreadProperty(item) => {
					let value = self.property(&item.argument, key, budget);

					if !matches!(value, Property::Absent) {
						return value;
					}
				}
			}
		}

		Property::Absent
	}

	/// SDK の画像部品とその別名だけを選び、同名のローカル部品を除く。
	fn component(&self, expr: &Expression<'a>, depth: usize) -> bool {
		if depth == 0 {
			return false;
		}

		let expr = expr.get_inner_expression();

		match expr {
			Expression::StaticMemberExpression(member) => {
				matches!(member.property.name.as_str(), "Image" | "ImageBackground")
					&& self
						.imported(&member.object)
						.is_some_and(crate::resolve::is_sdk)
			}
			_ => self
				.initializer(expr)
				.is_some_and(|init| self.component(init, depth - 1)),
		}
	}

	/// JSX と部品の直接呼び出しを扱う。SDK と同じ順序で src を優先し、未指定なら source を使う。
	fn image(&self, call: &CallExpression<'a>) -> bool {
		let callee = match call.callee.get_inner_expression() {
			Expression::SequenceExpression(sequence) => sequence.expressions.last(),
			other => Some(other),
		};
		let Some(callee) = callee else {
			return false;
		};
		let name = match callee {
			Expression::StaticMemberExpression(member) => member.property.name.as_str(),
			Expression::Identifier(name) => name.name.as_str(),
			_ => return false,
		};
		let mut args = call.arguments.iter().map(|a| a.as_expression());
		let jsx = matches!(name, "jsx" | "jsxs" | "jsxDEV" | "createElement");
		let tag = if jsx {
			args.next().flatten()
		} else {
			Some(callee)
		};
		let intrinsic =
			jsx && matches!(tag, Some(Expression::StringLiteral(tag)) if tag.value == "image");

		if !intrinsic && !tag.is_some_and(|tag| self.component(tag, 32)) {
			return false;
		}

		let Some(props) = args.next().flatten() else {
			return false;
		};

		if matches!(props, Expression::NullLiteral(_)) {
			return false;
		}

		let fallback = !intrinsic
			&& match self.property(props, "source", &mut 64) {
				Property::Absent => false,
				Property::Unknown => true,
				Property::Value(source) => self.address(source, &mut 64, false),
			};

		match self.property(props, "src", &mut 64) {
			Property::Absent => fallback,
			Property::Unknown => true,
			Property::Value(src) => self.address(src, &mut 64, fallback),
		}
	}
}

impl<'a> Visit<'a> for Images<'a> {
	/// 最初の外部参照が見つかれば、残りの呼び出しは調べなくてよい。
	fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
		if !self.found {
			self.found = self.image(call);
			if !self.found {
				walk::walk_call_expression(self, call);
			}
		}
	}

	/// タブの `icon` と `selectedIcon` に直接書いた URL も、外部の画像として数える。
	fn visit_object_property(&mut self, property: &ObjectProperty<'a>) {
		let icon = property
			.key
			.static_name()
			.is_some_and(|name| name == "icon" || name == "selectedIcon");

		if icon
			&& let Expression::StringLiteral(value) = property.value.get_inner_expression()
			&& value.value.as_str().is_some_and(|text| self.url(text))
		{
			self.found = true;
		}

		if !self.found {
			walk::walk_object_property(self, property);
		}
	}
}
