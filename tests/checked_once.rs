//! A set or a typed list that was checked is not checked again: only what was
//! added is. What it holds is what checking all of it would give.
use crate::support::program::Program;

#[test]
fn a_set_that_grows_is_the_set_of_all_its_items() {
    // Added out of order and twice, written by index, taken from, given to a
    // function and kept in a struct.
    Program::new(
        r#"struct Holder {
    tags: set<int>
    n: int = 0
}
fn same(s: set<int>): set<int> => s
var s: set<int> = [5, 1]
for i in [9, 3, 5, 7, 1, 0, 9] { s->add(i) }
echo s
echo same(s) == s
var held = Holder(tags: s)
held->set("n", 1)
var tags = held.tags
tags->add(4)
tags->add(4)
echo tags
echo s
var t = same(s)
t->add(2)
t->removeAt(0)
t->add(0)
echo t
echo s->union([8, 1])
echo s->difference([0, 9])
echo 7 in s
var words: set<string> = []
for w in ["b", "a", "b", "c", "a"] { words->add(w) }
echo words->join("")
"#,
    )
    .prints(
        "[0, 1, 3, 5, 7, 9]\ntrue\n[0, 1, 3, 4, 5, 7, 9]\n[0, 1, 3, 5, 7, 9]\n[0, 1, 2, 3, 5, 7, 9]\n[0, 1, 3, 5, 7, 8, 9]\n[1, 3, 5, 7]\ntrue\nabc",
    );
}

#[test]
fn what_is_added_to_a_typed_list_is_still_checked() {
    Program::new(
        r#"type Few with [list<int>] { max: 3 }
var l: list<email> = []
l->push("a@b.co")
l->push("c@d.co")
echo l
echo l[1].domain
var few: Few = [1]
few->push(2)
few->push(3)
echo few
"#,
    )
    .prints("[a@b.co, c@d.co]\nd.co\n[1, 2, 3]");
    for (source, code) in [
        (
            "var l: list<email> = [\"a@b.co\"]\nl->push(\"no\")",
            "KS_EMAIL",
        ),
        (
            "type Few with [list<int>] { max: 1 }\nvar few: Few = [1]\nfew->push(2)",
            "KS_REFINEMENT",
        ),
        (
            "var l: list<money> = [\"GBP1\"]\nlet more: any = \"x\"\nl->push(more)",
            "KS_MONEY",
        ),
    ] {
        let failed = Program::new(source).invoke("run", &[], 3);
        let found = failed["code"].as_str().unwrap();
        assert_eq!(found, code, "{source}: {failed}");
    }
}
