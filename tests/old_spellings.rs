//! Spellings of the old language that are refused with the way to write them.
/// Two spellings of the old language, each refused with the way to write it.
#[test]
fn an_old_spelling_of_a_sum_and_of_a_set_says_how_to_write_it() {
    let cases = [
        ("echo [{n: 1}]->sum(.n)", "write list->map(.field)->sum()"),
        ("let ids = [1] as set", "give the value a set type"),
    ];
    for (source, says) in cases {
        let refused = crate::support::program::Program::new(source).invoke("check", &[], 1);
        assert!(
            refused["message"].as_str().unwrap().contains(says),
            "{refused}"
        );
    }
}
