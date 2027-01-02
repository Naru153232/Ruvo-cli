//! 属性が1つだけの要素は、ハッシュ表を作らず名前と値を直接持つ。

use std::collections::HashMap;

use serde_json::Value;

/// `class` だけを持つ一覧の行などは `One` になる。属性の種類による区別はしない。
#[derive(Default)]
pub enum Props {
	#[default]
	Empty,
	One(Box<str>, Value),
	Many(HashMap<Box<str>, Value>),
}

impl Props {
	/// 名前で値を調べる。
	pub fn get(&self, name: &str) -> Option<&Value> {
		match self {
			Self::One(key, value) if &**key == name => Some(value),
			Self::Many(props) => props.get(name),
			_ => None,
		}
	}

	/// 属性の有無を調べる。
	pub fn contains_key(&self, name: &str) -> bool {
		self.get(name).is_some()
	}

	/// 属性を加えるか、同じ名前の値を差し替える。
	pub fn insert(&mut self, name: &str, value: Value) {
		match self {
			Self::Empty => *self = Self::One(name.into(), value),
			Self::One(key, old) if &**key == name => *old = value,
			Self::One(key, old) => {
				let first = (std::mem::take(key), old.take());

				*self = Self::Many(HashMap::from([first, (name.into(), value)]));
			}
			Self::Many(props) => {
				props.insert(name.into(), value);
			}
		}
	}

	/// 残りが1つになれば、表も手放す。
	pub fn remove(&mut self, name: &str) {
		match self {
			Self::One(key, _) if &**key == name => *self = Self::Empty,
			Self::Many(props) => {
				props.remove(name);

				if props.len() == 1 {
					let (key, value) = props.drain().next().expect("残り1つ");

					*self = Self::One(key, value);
				}
			}
			_ => {}
		}
	}

	/// SVG の書き出しなどで、すべての組を順に渡す。
	pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
		let (one, many) = match self {
			Self::Empty => (None, None),
			Self::One(key, value) => (Some((key, value)), None),
			Self::Many(props) => (None, Some(props)),
		};

		one.into_iter()
			.chain(many.into_iter().flatten())
			.map(|(name, value)| (&**name, value))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	/// 属性の追加順や削除順にかかわらず、同じ名前を二重に持たない。
	#[test]
	fn keeps_first_and_remaining_properties_in_sync() {
		let mut props = Props::default();

		props.insert("class", "row".into());
		assert!(matches!(props, Props::One(..)));
		props.insert("value", 1.into());
		props.insert("disabled", true.into());
		props.remove("class");
		props.insert("value", 2.into());
		assert_eq!(props.get("value"), Some(&Value::from(2)));
		assert_eq!(props.iter().count(), 2);
		props.remove("missing");
		props.remove("value");
		assert!(matches!(props, Props::One(..)));
		assert_eq!(
			props.iter().collect::<Vec<_>>(),
			[("disabled", &Value::Bool(true))]
		);
		props.remove("disabled");
		assert_eq!(props.iter().count(), 0);
	}
}
