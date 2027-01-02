//! 画像の取得待ちと展開後のキャッシュの上限を確認する。

use super::*;

/// 新規の URL を断る状態でも、待ち行列を増やさず共有できる。
#[test]
fn limit_waiting_urls_but_allow_sharing() {
	let mut images = RemoteImages::default();

	for index in 0..WAITING_LIMIT {
		assert!(images.want(&index.to_string(), index as u64));
	}

	assert!(!images.want("extra", u64::MAX));
	assert!(images.want("0", u64::MAX));
	assert_eq!(images.pending["0"].users.len(), 2);
	assert_eq!(images.waiting.len(), WAITING_LIMIT);
	assert_eq!(images.pending.len(), WAITING_LIMIT);
}

/// 小さな画像にも件数の上限があり、最近使ったものが優先して残る。
#[test]
fn limit_cached_urls() {
	let mut images = RemoteImages::default();

	for index in 0..CACHE_ENTRIES {
		images.keep(index as u64, index.to_string().into(), vec![1].into());
	}

	assert_eq!(images.cached("0", 0).as_deref(), Some([1].as_slice()));
	images.keep(CACHE_ENTRIES as u64, "extra".into(), vec![2].into());
	assert_eq!(images.cache.len(), CACHE_ENTRIES);
	assert_eq!(images.size, CACHE_ENTRIES);
	assert_eq!(images.cached("0", 0).as_deref(), Some([1].as_slice()));
	assert!(images.cached("1", 1).is_none());
}

/// 残した中身は上限まで持ち、捨てると合計の大きさも 0 に戻る。
#[test]
fn kept_data_is_bounded_and_can_be_forgotten() {
	let mut images = RemoteImages::default();

	images.keep(0, "a".into(), vec![0; CACHE_BYTES / 2].into());
	images.keep(1, "b".into(), vec![0; CACHE_BYTES / 2].into());
	images.keep(2, "c".into(), vec![0; CACHE_BYTES / 2].into());
	assert_eq!(images.size, CACHE_BYTES);
	assert!(images.cached("a", 2).is_none());

	images.forget();
	assert_eq!(images.size, 0);
	assert!(images.cached("c", 3).is_none());
}

/// 展開の成功・失敗は一度だけ受け取り、失敗した中身の分だけ上限の集計から引く。
#[test]
fn decoding_finishes_once_per_owner() {
	let mut images = RemoteImages::default();

	images.keep(1, "a".into(), vec![1; 3].into());
	images.keep(2, "b".into(), vec![2; 5].into());
	assert!(images.cached("a", 10).is_some());
	assert!(images.cached("b", 11).is_some());
	images.decoded(10, true);
	images.decoded(10, false);
	images.decoded(11, false);
	images.decoded(11, false);
	assert_eq!(images.size, 3);
	assert_eq!(images.cache.len(), 1);
	assert!(images.decoding.is_empty());
	assert!(images.cached("a", 12).is_some());
	images.forget();
	assert!(images.decoding.is_empty());
}
