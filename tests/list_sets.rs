use crate::support::program::Program;

#[test]
fn set_operations_on_plain_data_agree_with_equality() {
    // A map is the same in any order of its keys, and 1 is 1.0.
    Program::new(
        "let a: list = [{k: 1, n: \"x\"}, [1, 2], null, true, 1, \"1\", {k: 1, n: \"x\"}]\n\
         let b: list = [{n: \"x\", k: 1.0}, [1.0, 2], 1.0]\n\
         echo a->difference(b)\necho a->intersect(b)\necho b->union(a)->count(fn(x) => true)\n",
    )
    .prints("[null, true, 1]\n[{k: 1, n: x}, [1, 2], 1]\n6");
    // `unique` still tells 1 from 1.0.
    Program::new("echo [1, 1.0, 1]->unique()\n").prints("[1, 1.0]");
}

#[test]
fn a_union_of_many_records_stays_within_its_steps() {
    let source = "var a: list = []\nfor i in 0..5000 { a = a->push({id: i}) }\n\
                  echo a->union(a->reverse()).length\necho a->difference(a->reverse()).length\n";
    Program::new(source).prints("5000\n0");
}
