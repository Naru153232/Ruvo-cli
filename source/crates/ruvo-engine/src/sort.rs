//! 同じ優先度の要素は元の順に保ち、Web では型ごとのソート処理の重複を減らす。

use std::cmp::Ordering;

/// 同順位の順序が不要な列は、Web 以外では作業領域のいらない標準のソートを使う。
pub(crate) fn unstable_by<T>(items: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
	#[cfg(not(target_arch = "wasm32"))]
	items.sort_unstable_by(compare);

	#[cfg(target_arch = "wasm32")]
	compact(items, compare);
}

/// キーの昇順に並べる。
pub(crate) fn by_key<T, K: Ord>(items: &mut [T], key: impl Fn(&T) -> K) {
	#[cfg(not(target_arch = "wasm32"))]
	items.sort_by_key(key);

	#[cfg(target_arch = "wasm32")]
	compact(items, |a, b| key(a).cmp(&key(b)));
}

/// 比較関数に従って安定ソートする。
pub(crate) fn by<T>(items: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
	#[cfg(not(target_arch = "wasm32"))]
	items.sort_by(compare);

	#[cfg(target_arch = "wasm32")]
	compact(items, compare);
}

/// 短い列はその場で挿入し、長い列で順番が前後するときだけ添字の配列を作る。
#[cfg(any(target_arch = "wasm32", test))]
fn compact<T>(items: &mut [T], compare: impl Fn(&T, &T) -> Ordering) {
	if items.len() <= 16 {
		for i in 1..items.len() {
			let mut at = i;

			while at > 0 && compare(&items[at], &items[at - 1]).is_lt() {
				items.swap(at, at - 1);
				at -= 1;
			}
		}
		return;
	}

	if items.is_sorted_by(|a, b| !compare(a, b).is_gt()) {
		return;
	}

	let mut order = indices(items.len(), &|a, b| compare(&items[a], &items[b]));

	// 移動元を順にたどる。元の先頭要素は交換のたびに次の位置へ移り、最後の位置に収まる。
	for start in 0..order.len() {
		let mut to = start;

		while order[to] != start {
			let from = order[to];

			items.swap(to, from);
			order[to] = to;
			to = from;
		}
		order[to] = to;
	}
}

/// 比較を関数経由にし、要素の型によらず添字の安定ソートを共有する。
#[cfg(any(target_arch = "wasm32", test))]
#[inline(never)]
fn indices(len: usize, compare: &dyn Fn(usize, usize) -> Ordering) -> Vec<usize> {
	let mut order: Vec<_> = (0..len).collect();

	order.sort_by(|&a, &b| compare(a, b));
	order
}

#[cfg(test)]
mod tests {
	use super::compact;

	/// 短い列、長い列ともに、同順位の要素の順番まで標準の安定ソートと一致するか調べる。
	#[test]
	fn order_matches_stable_sort() {
		for len in [0, 1, 2, 15, 16, 17, 18, 31, 64, 127, 512, 2048] {
			for distinct in [1, 2, 5, 17, 131, 4096] {
				let mut seed = 42_u32;
				let mut items: Vec<_> = (0..len)
					.map(|i| {
						seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
						((seed >> 8) % distinct, i.to_string())
					})
					.collect();
				let mut expected = items.clone();

				expected.sort_by_key(|item| item.0);
				compact(&mut items, |a, b| a.0.cmp(&b.0));
				assert_eq!(items, expected);
			}
		}
	}

	/// 整列済み、逆順、全体が1つの巡回、複数の巡回に分かれる場合の入れ替えを確認する。
	#[test]
	fn follows_each_permutation_cycle_once() {
		let expected: Vec<_> = (0..48).collect();

		for offset in 0..expected.len() {
			let mut items = expected.clone();

			items.rotate_left(offset);
			compact(&mut items, Ord::cmp);
			assert_eq!(items, expected);
			compact(&mut items, |a, b| b.cmp(a));
			assert!(items.iter().rev().eq(&expected));
		}
	}
}
