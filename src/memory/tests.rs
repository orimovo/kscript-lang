use super::*;

#[test]
fn a_size_is_a_whole_number_of_units() {
    assert_eq!(size("64MB"), Some(64 * MB));
    assert_eq!(size("2GB"), Some(2048 * MB));
    for bad in [
        "",
        "MB",
        "64",
        "64mb",
        "064MB",
        "+1MB",
        "1.5GB",
        "-1MB",
        "64 MB",
        "99999999999999999GB",
    ] {
        assert_eq!(size(bad), None, "{bad}");
    }
}

#[test]
fn a_cgroup_line_names_its_limit_file() {
    assert_eq!(
        group("0::/a/b"),
        Some(("/sys/fs/cgroup", "/a/b", "memory.max"))
    );
    let old = Some((
        "/sys/fs/cgroup/memory",
        "/docker/x",
        "memory.limit_in_bytes",
    ));
    assert_eq!(group("4:memory:/docker/x"), old);
    assert_eq!(group("4:cpu,memory:/docker/x"), old);
    assert_eq!(group("3:cpuset:/docker/x"), None);
    assert_eq!(group("nonsense"), None);
}

#[test]
fn the_lowest_limit_on_the_way_up_counts() {
    let root = std::env::temp_dir().join(format!("ks-memory-{}", std::process::id()));
    let deep = root.join("a/b");
    std::fs::create_dir_all(&deep).unwrap();
    let write = |at: &std::path::Path, text: &str| std::fs::write(at.join("max"), text).unwrap();
    write(&root, "max\n");
    write(&root.join("a"), "1000\n");
    write(&deep, "5000\n");
    let text = root.to_str().unwrap();
    assert_eq!(lowest(text, "/a/b", "max"), Some(1000));
    assert_eq!(lowest(text, "/", "max"), None);
    // A path outside this view of the tree leaves the root's own limit.
    write(&root, "70\n");
    assert_eq!(lowest(text, "/../../x", "max"), Some(70));
    std::fs::remove_dir_all(&root).unwrap();
}

fn parts(budget: usize, workers: usize) -> (isize, isize) {
    Pool {
        budget,
        workers,
        running: 0,
        base: 0,
        lent: 0,
        shelf: 0,
    }
    .parts()
}

#[test]
fn every_part_comes_from_the_budget_and_they_never_exceed_it() {
    for budget in [MIN, 102 * MB, DEFAULT, 8192 * MB] {
        for workers in [1, 2, 4, 32] {
            let (share, common) = parts(budget, workers);
            let total = share as usize * workers + common as usize + RESERVE * workers;
            assert!(total <= budget.max(RESERVE * workers), "{budget} {workers}");
        }
    }
    assert!(parts(102 * MB, 4).0 as usize > 8 * MB);
    assert_eq!(parts(MB, 1), (0, 0));
}
