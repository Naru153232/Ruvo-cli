//! 印の付いた要素のスタイルを計算し直し、動きを始め、進める。

use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

use ruvo_platform::{NodeId, Size, Time, Viewport};

use crate::css::cascade::{Around, StyleSet, apply_one, query_size};
use crate::css::sheet::Rule;
use crate::css::style::{ContainerType, Display, Position, Style, UserSelect};
use crate::motion::{Frame, NodeMotion, PROPERTIES, covers};
use crate::pseudo;
use crate::tree::{Content, ElementRef, Reach, Tree};

/// 根から数えて、表示する要素の深さの上限。配置、描画、当たり判定は子を再帰でたどるので、
/// スタックの小さいスレッド(1 MiB)でもあふれない深さにする。
const MAX_DEPTH: usize = 256;

/// スタイルの計算に使うもの。
pub struct Restyler<'a> {
	pub tree: &'a mut Tree,
	pub styles: &'a StyleSet,
	pub viewport: &'a Viewport,
	pub now: Time,
}

/// 変わったルールのどれかに一致する要素に、計算し直す印を付ける。
///
/// 他の要素の宣言は変わらない。継承による変化は、計算した結果が変わった要素から子へ伝わる。
pub fn mark_matching(tree: &mut Tree, rules: &[Rule]) {
	let mut found = Vec::new();

	for (id, node) in &tree.nodes {
		// 擬似要素は、もとの要素と一緒に計算し直す。
		if node.element().is_none() || pseudo::is_generated(*id) {
			continue;
		}

		let element = ElementRef { tree, id: *id };
		let mut selectors = rules.iter().flat_map(|rule| rule.selectors.iter());

		if selectors.any(|selector| selector.matches(element)) {
			found.push((*id, Reach::Own));
		}
	}

	tree.restyle.extend(found);
}

/// 配置の結果でコンテナの大きさが変わった要素の子孫に、計算し直す印を付ける。
/// 印を付けたかを返す。
pub fn mark_resized_containers(tree: &mut Tree) -> bool {
	let mut found = Vec::new();

	for (id, node) in &mut tree.nodes {
		let layout = &node.style.layout;
		let size = (layout.container != ContainerType::Normal).then(|| {
			let rect = node.layout.rect;
			let padding = node.layout.padding;
			let border = layout.border;
			let edge = |side: usize| padding[side] + border[side];

			Size {
				width: (rect.width - edge(1) - edge(3)).max(0.0),
				height: (rect.height - edge(0) - edge(2)).max(0.0),
			}
		});

		if node.layout.container != size {
			node.layout.container = size;
			found.push(*id);
		}
	}

	let children = |id: &NodeId| tree.nodes[id].children.clone();
	let marked: Vec<_> = found.iter().flat_map(children).collect();
	let any = !marked.is_empty();

	tree.restyle
		.extend(marked.into_iter().map(|child| (child, Reach::Subtree)));
	any
}

impl Restyler<'_> {
	/// 印の付いた要素と、影響を受ける子孫を計算し直す。
	pub fn run(&mut self) {
		let marked = std::mem::take(&mut self.tree.restyle).into_iter();
		let root = self.tree.root;
		let mut marked: Vec<_> = marked
			.filter(|(id, _)| self.tree.is_shown(*id))
			.map(|(id, reach)| {
				let outer = self.tree.path(id).take_while(|id| Some(*id) != root);

				(outer.count(), Reverse(reach), id)
			})
			.collect();

		// 子は親の値を継承するので、根に近いものから、範囲の広いものを先に計算する。
		marked.sort_unstable();
		let mut done = HashMap::new();

		for (depth, Reverse(reach), id) in marked {
			self.subtree((id, reach), depth, &mut done);
		}

		self.recolor();
	}

	/// 色だけが変わった段落の色を合わせる。合わせられない段落は作り直す。
	fn recolor(&mut self) {
		for id in std::mem::take(&mut self.tree.recolor) {
			let Some(node) = self.tree.get_mut(id) else {
				continue;
			};

			// 作り直す印があれば、配置のときに新しい色になる。
			if node.layout.cache.items.is_none() {
				continue;
			}

			let mut runs = std::mem::take(&mut node.layout.runs);
			let done = runs.iter_mut().all(|run| run.recolor(self.tree));
			let node = self.tree.nodes.get_mut(&id).expect("確認済み");

			node.layout.runs = runs;

			if !done {
				node.layout.cache.items = None;
				self.tree.mark_layout(id);
			}
		}
	}

	/// 動いている要素を、いまの時刻まで進める。まだ続くものがあるかを返す。
	pub fn advance(&mut self) -> bool {
		let mut running = false;

		for id in self.tree.moving.clone() {
			let Some(node) = self.tree.get_mut(id) else {
				continue;
			};
			let (shown, continues) = node.motion.sample(&node.base, self.now);
			let inherited = node.style.text != shown.text;
			let resized = node.style.text.font.size != shown.text.font.size;
			let children = if inherited {
				node.children.clone()
			} else {
				Vec::new()
			};
			let reach = self.reach_below(id, resized);

			self.show(id, shown);
			(self.tree.restyle).extend(children.into_iter().map(|child| (child, reach)));

			if !continues {
				self.tree.moving.remove(&id);
			}

			running |= continues;
		}

		running
	}

	/// 値が変わった要素の子を、どの範囲まで計算し直すかを返す。`resized` は文字の大きさの変化。
	/// 根の文字の大きさは `rem` の基準なので、すべての子孫に影響する。
	fn reach_below(&self, id: NodeId, resized: bool) -> Reach {
		if resized && self.tree.root == Some(id) {
			Reach::Subtree
		} else {
			Reach::Own
		}
	}

	/// 1つの要素と、範囲に含まれるか影響を受ける子孫を計算し直す。
	/// `depth` は根からの深さ。`done` には、済んだ要素と、その範囲を記録する。
	fn subtree(
		&mut self,
		(id, reach): (NodeId, Reach),
		depth: usize,
		done: &mut HashMap<NodeId, Reach>,
	) {
		let mut stack = vec![(id, reach, depth)];

		while let Some((id, reach, depth)) = stack.pop() {
			let Some(node) = self.tree.get(id) else {
				continue;
			};
			let known = done.get(&id).is_some_and(|known| *known >= reach);

			if matches!(node.content, Content::Text(_)) || known {
				continue;
			}

			let old = node.style.clone();

			done.insert(id, reach);
			self.element(id, depth, None);

			if (self.styles.has_generated || self.tree.has_generated) && !pseudo::is_generated(id) {
				self.generate(id, depth, done);
			}

			let node = &self.tree.nodes[&id];
			let changed = !Rc::ptr_eq(&old, &node.style) && *old != *node.style;

			if !changed && reach == Reach::Own {
				continue;
			}

			let resized = old.text.font.size != node.style.text.font.size;
			let was_hidden = old.layout.display == Display::None;
			let is_hidden = node.style.layout.display == Display::None;
			let mut below = reach.max(self.reach_below(id, resized));

			if was_hidden != is_hidden {
				if was_hidden {
					self.tree.revealed.insert(id);
				}

				// 中の動きは、隠すと終わり、見せると始めからになる。
				if below == Reach::Own && self.has_motion_below(id) {
					below = Reach::Subtree;
				}
			}

			let children = self.tree.nodes[&id].children.iter().rev();

			stack.extend(children.map(|child| (*child, below, depth + 1)));
		}
	}

	/// 要素の `::before` と `::after` の箱を、作るか直すか消す。
	fn generate(&mut self, host: NodeId, depth: usize, done: &mut HashMap<NodeId, Reach>) {
		for which in 0..2 {
			let node = &self.tree.nodes[&host];
			let data = node.element().filter(|data| pseudo::allows(data));
			let found = data.and_then(|_| {
				let element = ElementRef {
					tree: self.tree,
					id: host,
				};

				self.styles.compute_generated(
					element,
					which,
					&node.style,
					self.root_font_size(pseudo::id(host, which)),
					self.viewport,
				)
			});
			let child = pseudo::id(host, which);
			let Some((text, mut style)) = found else {
				self.tree.drop_generated(child);
				continue;
			};

			// ブラウザと同じように、足した文字は選択もコピーもしない。
			style.text.select = UserSelect::None;
			self.tree.set_generated(host, which, &text);
			self.element(child, depth + 1, Some(style));
			done.insert(child, Reach::Subtree);
		}
	}

	/// 子孫に、動いているものか、アニメーションの指定があるかを返す。
	fn has_motion_below(&self, id: NodeId) -> bool {
		let mut stack = self.tree.nodes[&id].children.clone();

		while let Some(node) = stack.pop().and_then(|id| self.tree.get(id)) {
			if node.motion.is_active() || !node.base.motion.animations.is_empty() {
				return true;
			}

			stack.extend(&node.children);
		}

		false
	}

	/// 根から親までに、条件に合う要素があるかを返す。根の外側は見せないので調べない。
	fn any_above(&self, id: NodeId, test: impl Fn(NodeId) -> bool) -> bool {
		let mut next = Some(id);

		while let Some(id) = next.filter(|id| self.tree.root != Some(*id)) {
			next = self.tree.get(id).and_then(|node| node.parent);

			if next.is_some_and(&test) {
				return true;
			}
		}

		false
	}

	/// 自分か祖先が `display: none` かを返す。`own` は自分の新しいスタイル。
	fn is_hidden(&self, id: NodeId, own: &Style) -> bool {
		let is_none = |style: &Style| style.layout.display == Display::None;

		is_none(own) || self.any_above(id, |above| is_none(&self.tree.nodes[&above].style))
	}

	/// 自分か祖先が、今回の更新で初めて見えたかを返す。
	fn is_revealed(&self, id: NodeId) -> bool {
		let revealed = &self.tree.revealed;

		revealed.contains(&id) || self.any_above(id, |above| revealed.contains(&above))
	}

	/// 1つの要素を計算し直す。深すぎる要素は、異常終了を避けるために表示しない。
	/// 擬似要素は、もとの要素のルールで作った `computed` を使う。
	fn element(&mut self, id: NodeId, depth: usize, computed: Option<Style>) {
		let too_deep = depth > MAX_DEPTH;

		if too_deep {
			self.tree.warn_too_deep(MAX_DEPTH);
		}

		let node = &self.tree.nodes[&id];
		let parent = node
			.parent
			.map(|parent| self.tree.nodes[&parent].style.clone());
		let parent = parent.unwrap_or_else(Style::initial);
		let root_size = self.root_font_size(id);
		let data = node.element().expect("文字列は渡されない");
		let element = ElementRef {
			tree: self.tree,
			id,
		};
		let query = query_size(element, self.viewport);
		let mut new = match computed {
			Some(style) => style,
			None if pseudo::is_generated(id) => {
				let host = ElementRef {
					tree: self.tree,
					id: pseudo::origin(id),
				};
				let which = usize::from(&*data.tag == "::after");
				let found =
					self.styles
						.compute_generated(host, which, &parent, root_size, self.viewport);
				let Some((_, mut style)) = found else {
					return;
				};

				style.text.select = UserSelect::None;
				style
			}
			None => self.styles.compute(
				element,
				&data.hints,
				&data.inline,
				&parent,
				root_size,
				self.viewport,
			),
		};

		if too_deep {
			new.layout.display = Display::None;
		}

		// `@keyframes` だけが変わることもあるので、アニメーションのある要素は続ける。
		let animates = !new.motion.animations.is_empty();

		let moves = animates || node.motion.is_active() || !new.motion.transitions.is_empty();
		// 見えない要素は動かさない。見せたときは、新しい値から始める。
		let hidden = moves && self.is_hidden(id, &new);
		let stops = hidden && node.motion.is_active();

		if node.styled && !animates && !stops && *node.base == new {
			return;
		}

		// 値の同じ要素と領域を共有する。
		let new = self.tree.recent_styles.share(new);
		let node = &self.tree.nodes[&id];
		let (old, shown, styled) = (node.base.clone(), node.style.clone(), node.styled);
		let mut motion =
			std::mem::take(&mut self.tree.nodes.get_mut(&id).expect("確認済み").motion);
		let still = hidden || self.viewport.reduced_motion;

		if hidden {
			motion = NodeMotion::default();
		}

		let was_shown = old.layout.display != Display::None && !(moves && self.is_revealed(id));

		if styled && !still && was_shown {
			motion.start_transitions(&old, &new, &shown, self.now);
		}

		// `@container` の計算し直しは、初めて見せる値を決める途中なので、遷移させない。
		if !styled && (self.styles.has_containers || self.tree.has_container_units) {
			self.tree.revealed.insert(id);
		}

		let animations = if still {
			&[][..]
		} else {
			&new.motion.animations[..]
		};

		motion.set_animations(animations, self.now, |name| {
			self.frames(id, name, &new, &parent, root_size, query)
		});
		let (shown, continues) = motion.sample(&new, self.now);

		// 終わったアニメーションは、`forwards` の結果を保つために `motion` には残る。
		match continues {
			true => self.tree.moving.insert(id),
			false => self.tree.moving.remove(&id),
		};
		let node = self.tree.nodes.get_mut(&id).expect("確認済み");

		(node.motion, node.base, node.styled) = (motion, new, true);
		self.show(id, shown);
	}

	/// 根の文字の大きさを返す。根自身を計算しているときは `None`。
	fn root_font_size(&self, id: NodeId) -> Option<f32> {
		let root = self.tree.root.filter(|root| *root != id)?;

		Some(self.tree.nodes[&root].style.text.font.size)
	}

	/// 名前の一致するキーフレームを、この要素での値にする。
	fn frames(
		&self,
		id: NodeId,
		name: &str,
		base: &Style,
		parent: &Style,
		root_size: Option<f32>,
		query: Size,
	) -> Option<Vec<Frame>> {
		// TS で作った画面の動きは要素が持ち、アプリの CSS より優先する。
		let own = (self.tree.nodes[&id].element())
			.and_then(|element| element.keyframes.iter().find(|item| &*item.name == name));
		let keyframes = own.or_else(|| self.styles.keyframes(name))?;
		let around = Around {
			parent,
			root_font_size: root_size,
			viewport: self.viewport,
			query,
			origins: None,
		};
		let frames = keyframes.frames.iter().map(|(at, declarations)| {
			let mut style = base.clone();

			for declaration in declarations.iter() {
				apply_one(&mut style, declaration, around);
			}

			let written = |property: &str| {
				declarations.iter().any(|d| covers(&d.name, property))
					&& !(base.motion.important.iter()).any(|name| covers(name, property))
			};
			let properties = (0..PROPERTIES.len())
				.filter(|index| written(PROPERTIES[*index].name))
				.collect();

			Frame {
				at: *at,
				style,
				properties,
			}
		});

		Some(frames.collect())
	}

	/// 見せるスタイルを入れ替え、配置に影響する違いがあれば印を付ける。
	fn show(&mut self, id: NodeId, shown: Rc<Style>) {
		let node = self.tree.nodes.get_mut(&id).expect("呼び出し元で確認済み");
		let old = std::mem::replace(&mut node.style, shown.clone());

		if old.paint.backgrounds != shown.paint.backgrounds || old.paint.mask != shown.paint.mask {
			let mut urls = old
				.paint
				.background_urls()
				.chain(shown.paint.background_urls());

			self.tree.stale_pictures |= urls.next().is_some();
		}

		if shown.layout.is_out_of_flow() {
			self.tree.out_of_flow.insert(id);
		} else {
			self.tree.out_of_flow.remove(&id);
		}

		self.tree.uses_floats |= shown.layout.is_float();

		// 外すのは、ずらした位置を戻す `sticky::apply` で行う。
		if shown.layout.position == Position::Sticky {
			self.tree.sticky.insert(id);
		}

		let reshaped = !old.text.has_same_shape(&shown.text)
			|| old.paint.ellipsis != shown.paint.ellipsis
			|| old.paint.line_clamp != shown.paint.line_clamp;

		if !reshaped && old.text.visible_color() != shown.text.visible_color() {
			self.mark_recolor(id);
		}

		if reshaped {
			let node = self.tree.nodes.get_mut(&id).expect("呼び出し元で確認済み");

			node.layout.cache.items = None;

			match node.may_join_run() {
				true => self.tree.invalidate_runs(id),
				false => self.tree.mark_layout(id),
			}
		}

		// 中の `position: fixed` の基準が、画面とこの要素の間で入れ替わる。
		if old.paint.holds_fixed() != shown.paint.holds_fixed() && !self.tree.out_of_flow.is_empty()
		{
			self.tree.mark_layout(id);
		}

		let rearranged =
			old.layout.display != shown.layout.display || old.layout.outer != shown.layout.outer;

		if rearranged {
			let node = self.tree.nodes.get_mut(&id).expect("呼び出し元で確認済み");

			// 子を段落に入れるかは、親の `display` でも決まる。
			node.layout.cache.items = None;

			// 子が親の Grid の列や行を使うかも変わる。
			for child in node.children.clone() {
				let Some(child) = self.tree.nodes.get_mut(&child) else {
					continue;
				};

				if child.layout.shared_tracks.iter().any(Option::is_some) {
					child.layout.shared_tracks = Default::default();
					child.layout.cache.clear();
				}
			}
		}

		// 文中の要素の余白と上下の位置は、段落が持つ。
		let in_text = old.layout != shown.layout && self.tree.nodes[&id].may_join_run();
		let left_flow = old.layout.is_out_of_flow() != shown.layout.is_out_of_flow()
			|| old.layout.is_float() != shown.layout.is_float();

		if rearranged || in_text || left_flow {
			self.tree.invalidate_runs(id);
		} else if old.layout != shown.layout {
			self.tree.mark_layout(id);
		}
	}

	/// 要素の文字を含みうる段落に、色を合わせる印を付ける。
	/// 段落は、その要素か、段落に入りうる間の祖先のどれかが持つ。
	fn mark_recolor(&mut self, id: NodeId) {
		let mut next = Some(id);

		while let Some(id) = next {
			let node = &self.tree.nodes[&id];

			next = node.parent.filter(|_| node.may_join_run());
			self.tree.recolor.insert(id);
		}
	}
}
