use super::*;
use std::collections;

/// The same few thousand steps on every run.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

macro_rules! same_as_std {
    ($name:ident, $Map:ident, $sorted:expr) => {
        #[test]
        fn $name() {
            for keys in [6, 40, 900] {
                let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
                let mut ours = $Map::new();
                let mut std = collections::BTreeMap::new();
                for step in 0..6_000u64 {
                    let key = format!("k{}", dice.roll(keys));
                    match dice.roll(9) {
                        0..=3 => assert_eq!(ours.insert(key.clone(), step), std.insert(key, step)),
                        4 | 5 => assert_eq!(ours.remove(&key), std.remove(&key)),
                        6 => {
                            let added = ours.entry(key.clone()).and_modify(|n| *n += 1);
                            let (a, b) = (added.or_insert(step), std.entry(key));
                            assert_eq!(a, b.and_modify(|n| *n += 1).or_insert(step));
                        }
                        7 if step % 50 == 0 => {
                            ours.retain(|_, n| *n % 3 != 0);
                            std.retain(|_, n| *n % 3 != 0);
                        }
                        _ => assert_eq!(ours.get(key.as_str()), std.get(&key)),
                    }
                    assert_eq!(ours.len(), std.len());
                }
                let mut left: Vec<_> = ours.clone().into_iter().collect();
                if !$sorted {
                    left.sort();
                }
                assert_eq!(left, std.clone().into_iter().collect::<Vec<_>>());
                assert!(std.iter().all(|(key, n)| ours[key.as_str()] == *n));
                assert!(ours.iter().all(|(key, n)| std.get(key) == Some(n)));
            }
        }
    };
}
same_as_std!(a_hash_map_answers_as_the_standard_one, HashMap, false);
same_as_std!(an_ordered_map_answers_as_the_standard_one, BTreeMap, true);

#[test]
fn a_range_has_the_entries_between_its_edges() {
    let keys = [2, 3, 5, 8, 13];
    let (ours, std) = (BTreeSet::from(keys), collections::BTreeSet::from(keys));
    for from in 0..15 {
        for to in from..15 {
            let pairs = [
                (ours.range(from..to).count(), std.range(from..to).count()),
                (ours.range(from..=to).count(), std.range(from..=to).count()),
            ];
            assert!(pairs.iter().all(|(a, b)| a == b), "{from} {to}");
        }
        assert_eq!(ours.range(from..).next(), std.range(from..).next());
        assert_eq!(
            ours.range(..from).next_back(),
            std.range(..from).next_back()
        );
    }
}

#[test]
fn sets_compare_as_the_standard_ones() {
    let (all, some) = (BTreeSet::from([1, 2, 3, 4]), BTreeSet::from([2, 4]));
    assert_eq!(all.difference(&some).copied().collect::<Vec<_>>(), [1, 3]);
    assert!(some.is_subset(&all) && !all.is_subset(&some));
    assert!(!some.is_disjoint(&all) && some.is_disjoint(&BTreeSet::from([1, 5])));
    let mut seen = HashSet::from(["a"]);
    assert!(!seen.insert("a") && seen.insert("b") && seen.contains("b") && seen.remove("a"));
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn the_last_of_two_pairs_with_one_key_counts() {
    let map = ordered([("b", 1), ("a", 2), ("b", 3)]);
    assert_eq!(map.into_iter().collect::<Vec<_>>(), [("a", 2), ("b", 3)]);
}

/// Filled all at once, from nothing and behind entries that are there.
#[test]
fn an_ordered_map_fills_as_the_standard_one() {
    let mut dice = Dice(11);
    for length in 0..90u64 {
        let mut ours = BTreeMap::new();
        let mut std = collections::BTreeMap::new();
        for round in 0..3 {
            let next: Vec<_> = (0..length)
                .map(|at| (dice.roll(60).to_string(), (round, at)))
                .collect();
            ours.extend(next.clone());
            std.extend(next);
            assert_eq!(ours.len(), std.len());
            assert!(ours.iter().eq(std.iter()));
        }
        let names = || std.keys().rev().chain(std.keys()).cloned();
        assert!(names().collect::<BTreeSet<_>>().iter().eq(std.keys()));
    }
}

/// A lock file can hold this many names in any order. Moving every entry for
/// each of them takes minutes.
#[test]
fn many_names_in_falling_order_take_no_longer_than_rising_ones() {
    let names = |at: u32| format!("{at:06}");
    let start = std::time::Instant::now();
    let set: BTreeSet<_> = (0..400_000).rev().map(names).collect();
    let mut list: Vec<_> = (0..400_000).rev().map(names).collect();
    sort(&mut list);
    assert!(set.iter().eq(&list) && list.is_sorted());
    assert!(start.elapsed().as_secs() < 30);
}

#[test]
fn a_list_sorts_as_with_the_standard_sort() {
    let mut dice = Dice(7);
    for length in 0..60 {
        let mut ours: Vec<_> = (0..length).map(|_| dice.roll(20).to_string()).collect();
        let mut std = ours.clone();
        sort(&mut ours);
        std.sort();
        assert_eq!(ours, std);
        // Equal items keep their order.
        let mut pairs: Vec<_> = (0..length).map(|at| (dice.roll(9), at)).collect();
        arrange(&mut pairs, &mut |a, b| a.0.cmp(&b.0));
        assert!(pairs.is_sorted());
    }
}

#[test]
fn a_long_list_sorts_as_with_the_standard_sort_in_any_order() {
    let mut dice = Dice(5);
    let many = 60_000u64;
    let shapes: [&mut dyn FnMut(u64) -> u64; 5] = [
        &mut |at| at,
        &mut |at| many - at,
        &mut |_| dice.roll(many),
        &mut |at| at % 7,
        &mut |_| 1,
    ];
    for key in shapes {
        let mut ours: Vec<_> = (0..many).map(|at| (key(at), at)).collect();
        let mut std = ours.clone();
        arrange(&mut ours, &mut |a, b| a.0.cmp(&b.0));
        std.sort_by_key(|pair| pair.0);
        assert!(ours == std);
    }
}

#[test]
fn removing_every_written_key_moves_only_a_linear_number_of_entries() {
    let mut map: Written<_> = (0..2048).map(|n| (n.to_string(), n)).collect();
    let mut moved = 0;
    for n in 0..2048 {
        let key = n.to_string();
        moved += map.removal_work(&key, 1);
        assert_eq!(map.remove(&key), Some(n));
        assert_eq!(map.remove(&key), None);
        assert!(map.places() <= 2 * map.len());
    }
    assert!(moved <= (2 + 4) * 2048 + FEW * FEW);
    assert!(map.is_empty());
}

#[test]
fn repeated_deletions_and_reinsertions_keep_the_written_order() {
    let mut dice = Dice(83);
    let mut map = Written::new();
    let mut keys = vec![];
    for n in 0..3000 {
        let key = dice.roll(100).to_string();
        keys.retain(|(k, _)| k != &key);
        map.remove(&key);
        if dice.roll(2) == 1 {
            map.insert(key.clone(), n);
            keys.push((key, n));
        }
        assert_eq!(map.len(), keys.len());
        assert!(map.places() <= 2 * map.len());
        assert!(map.iter().eq(keys.iter().map(pair)));
        assert!(keys.iter().all(|(k, v)| map.get(k) == Some(v)));
    }
    map.sort_keys();
    keys.sort();
    assert!(map.into_iter().eq(keys));
}

#[test]
fn compacting_a_written_map_counts_the_surviving_keys() {
    let mut map: Written<_> = (0..17).map(|n| (n.to_string(), n)).collect();
    map.insert("x".repeat(65536), 17);
    for n in 0..8 {
        map.remove(&n.to_string());
    }
    let before = map.removal_work("8", 1);
    assert_eq!(map.removal_work("missing", 1), 0);
    assert_eq!(map.clone().places(), 10);
    map.remove("8");
    assert_eq!(before, 18 + map.key_bytes());
    map.retain(|_, v| *v < 17);
    assert_eq!(
        map.indexing_work(),
        map.keys().map(String::len).sum::<usize>()
    );
    assert!(map.indexing_work() < 65536);
}
