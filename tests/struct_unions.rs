//! Plan step 15: `type AnyMember = UsaMember | GbMember`. Shared fields are
//! read any time, the rest after a `match` by struct, and untyped data needs a
//! literal field that names the struct.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

const UNSHOWN: &str = "sk-zq9-never-shown";

// `AnyMember` can be read from data. `Pet` cannot: nothing tells its structs
// apart.
const TYPES: &str = r#"struct Member { id: int, nick?: string }
struct UsaMember with [Member] { country: "US", zip: string with { min: 5 } }
struct GbMember with [Member] { country: "GB", postcode: string }
type AnyMember = UsaMember | GbMember
struct Cat { name: string, lives: int }
struct Dog { name: string }
type Pet = Cat | Dog
struct Home { pet: Pet, pets: list<Pet> }
fn area(m: AnyMember): string => match m {
    UsaMember => m.zip
    GbMember => m.postcode
}
fn say(p: Pet): string => match p {
    Cat => "cat {p.name} {p.lives}"
    Dog => "dog {p.name}"
}
"#;

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Project {
    fn new(source: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ks-unions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let project = Self(dir);
        project.put("main.kscript", source);
        project
    }

    fn using(body: &str) -> Self {
        Self::new(&format!("{TYPES}{body}\n"))
    }

    fn put(&self, file: &str, source: &str) {
        fs::write(self.0.join(file), source).unwrap();
    }

    fn invoke(&self, command: &str, args: &[&str], status: i32) -> Value {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .arg(command)
            .arg(self.0.join("main.kscript"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(if status == 3 {
                crate::support::stopped(command)
            } else {
                status
            }),
            "{output:?}"
        );
        let mut json: Value = serde_json::from_slice(&output.stdout).unwrap();
        match status {
            0 => json["result"].take(),
            _ => json["diagnostics"][0].take(),
        }
    }

    fn native(&self) -> std::process::Output {
        let binary = self.0.join(format!("app{}", std::env::consts::EXE_SUFFIX));
        // One project may build several sources.
        let _ = fs::remove_file(&binary);
        self.invoke("build", &["--out", binary.to_str().unwrap()], 0);
        Command::new(binary).output().unwrap()
    }

    // The VM and the standalone executable print the same lines.
    fn parity(&self, expected: &str) {
        self.parity_with(expected, None);
    }

    fn parity_with(&self, expected: &str, built: Option<&std::process::Output>) {
        self.invoke("check", &[], 0);
        assert_eq!(self.invoke("run", &[], 0)["output"], expected);
        let native = match built {
            Some(output) => output,
            None => &self.native(),
        };
        assert_eq!(native.status.code(), Some(0), "{native:?}");
        assert_eq!(native.stdout, format!("{expected}\n").as_bytes());
    }

    // A failure at run time has the same code in both, and no value in it.
    fn parity_fails(&self, code: &str) {
        self.parity_fails_with(code, None);
    }

    fn parity_fails_with(&self, code: &str, built: Option<&std::process::Output>) {
        self.invoke("check", &[], 0);
        let failed = self.invoke("run", &[], 3);
        assert_eq!(failed["code"], code, "{failed}");
        assert!(!failed.to_string().contains(UNSHOWN));
        let native = match built {
            Some(output) => output,
            None => &self.native(),
        };
        assert_eq!(native.status.code(), Some(3), "{native:?}");
        let stderr = std::str::from_utf8(&native.stderr).unwrap();
        assert_eq!(stderr.split_whitespace().next(), Some(code), "{stderr}");
        assert!(!stderr.contains(UNSHOWN));
    }
}

// The diagnostic covers the last `offending` text of `source`.
fn rejects(source: &str, code: &str, offending: &str) -> Value {
    let project = Project::new(source);
    let found = project.invoke("check", &[], 1);
    assert_eq!(found["code"], code, "{source}\n{found}");
    let start = source.rfind(offending).unwrap();
    assert_eq!(found["start"], start, "{source}\n{found}");
    assert_eq!(found["end"], start + offending.len(), "{source}\n{found}");
    found
}

fn refuses(body: &str, code: &str, offending: &str) -> Value {
    rejects(&format!("{TYPES}{body}"), code, offending)
}

#[test]
fn a_match_by_struct_narrows_the_same_variable() {
    Project::using(
        r#"let us = UsaMember(id: 1, zip: "94016")
echo area(us)
echo area(GbMember(id: 2, postcode: "N1", nick: "Bea"))
echo say(Cat(name: "Tom", lives: 9))
echo say(Dog(name: "Rex"))
var m: AnyMember = us
echo m.id
echo m.nick ?? "none"
m = GbMember(id: 3, postcode: "E2")
echo area(m)
echo match m { UsaMember => "us {m.zip}", any => "other {m.id}" }
fn zip(m: UsaMember): string => m.zip
echo match m { UsaMember => zip(m), GbMember => (fn(): string => m.postcode)() }
let none: AnyMember? = null
echo none?.id ?? 0
echo match none { UsaMember => none.zip, GbMember => none.postcode, any => "null" }"#,
    )
    .parity("94016\nN1\ncat Tom 9\ndog Rex\n1\nnone\nE2\nother 3\nE2\n0\nnull");
}

#[test]
fn a_union_without_a_literal_field_holds_typed_values() {
    Project::using(
        r#"let home = Home(pet: Dog(name: "Rex"), pets: [Cat(name: "Tom", lives: 9), Dog(name: "Ace")])
echo say(home.pet)
for pet in home.pets { echo "{pet.name}: {say(pet)}" }
let plain: Home = {pet: Cat(name: "Kit", lives: 1), pets: []}
echo say(plain.pet)
let pets: list<Pet> = [home.pet, Dog(name: "Bo")]
for pet in pets { echo say(pet) }
let copy: any = home
let again: Pet = home.pet
echo say(again)
type Small = Dog | Cat
fn small(p: Small): string => say(p)
echo small(Dog(name: "Jo"))"#,
    )
    .parity("dog Rex\nTom: cat Tom 9\nAce: dog Ace\ncat Kit 1\ndog Rex\ndog Bo\ndog Rex\ndog Jo");
}

#[test]
fn a_member_mark_is_not_part_of_the_value() {
    Project::using(
        r#"let dog = Dog(name: "Rex")
let pet: Pet = dog
echo pet == dog
echo match pet { Dog => pet == Dog(name: "Rex"), any => false }
echo [pet] == [dog]
echo pet
echo pet->toJson()
echo dog == Dog(name: "Bo")"#,
    )
    .parity("true\ntrue\ntrue\n{name: Rex}\n{\"name\":\"Rex\"}\nfalse");
}

#[test]
fn data_becomes_the_struct_its_literal_field_names() {
    Project::using(
        r#"fn read(text: string): string {
    let m: AnyMember = text->parseJson() catch Type => return "{err.code} {err.path}"
    return "{area(m)} {m->toJson()}"
}
echo read('{"country":"GB","id":1,"postcode":"N1","role":"admin"}')
echo read('{"country":"US","id":1,"postcode":"N1"}')
echo read('{"country":"US","id":1,"zip":"1"}')
echo read('{"country":"FR","id":1,"zip":"94016"}')
echo read('{"country":1,"id":1}')
echo read('{"id":1,"zip":"94016"}')
echo read('[]')
struct Team { lead: AnyMember, members: list<AnyMember> }
let team: Team? = '{"lead":{"country":"GB","id":"x","postcode":"N"},"members":[{"country":"FR"}]}'->parseJson() catch Type => null
echo team == null
let good: Team = '{"lead":{"country":"GB","id":1,"postcode":"N"},"members":[{"country":"US","id":2,"zip":"94016"}]}'->parseJson()
echo area(good.lead)
for m in good.members { echo area(m) }
fn report(error: map) {
    for field in error.errors { echo "{field.path} {field.code}" }
    return null
}
let bad: Team? = '{"lead":{"country":"GB","id":"x","postcode":"N"},"members":[{"country":"FR"}]}'->parseJson() catch Type => report(err)"#,
    )
    .parity(
        "N1 {\"country\":\"GB\",\"id\":1,\"postcode\":\"N1\"}\nKS_FIELD zip\nKS_REFINEMENT zip\n\
         KS_REFINEMENT country\nKS_TYPE country\nKS_FIELD country\nKS_TYPE \ntrue\nN\n94016\n\
         lead.id KS_TYPE\nmembers[0].country KS_REFINEMENT",
    );
}

#[test]
fn a_write_through_any_does_not_change_the_union() {
    Project::using(
        r#"let m: AnyMember = UsaMember(id: 1, zip: "94016")
var open: any = m
open["country"] = "GB"
open["postcode"] = "N1"
echo area(m)
let next: AnyMember = open
echo area(next)"#,
    )
    .parity("94016\nN1");
    // The copy lost its mark, and nothing says what it now is.
    Project::using("var open: any = Dog(name: \"Rex\")\nopen[\"lives\"] = 1\nfn f(g: fn(Pet): string, p: any): string => g(p)\necho f(say, open)")
        .invoke("run", &[], 3);
}

#[test]
fn a_kept_result_tells_equal_looking_structs_apart() {
    const LIB: &str = "export modifier cache<T> on fn(..): T {\n    let kept = slot.get(call.key)\n    if kept != null { return kept }\n    let value = next()\n    slot.put(call.key, value, 1h)\n    return value\n}\n";
    let project = Project::new(
        r#"import './lib.kscript' { cache }
struct Admin { name: string }
struct Guest { name: string }
struct Staff { name: string, level: private set int = 0 }
type Who = Admin | Guest
type Any = Staff | Guest
fn role(x: Who): string->cache() {
    echo "run"
    return match x { Admin => "admin", Guest => "guest" }
}
fn all(admin: bool): list<Who>->cache() {
    echo "run"
    if admin { return [Admin(name: "a"), Guest(name: "a")] }
    return [Guest(name: "a")]
}
fn first(n: int): Who->cache() {
    echo "run"
    return Guest(name: "a")
}
fn name(g: Guest): string->cache() => g.name
fn staff(x: Any): string->cache() => match x { Staff => "staff", Guest => "guest" }
echo role(Admin(name: "a"))
echo role(Guest(name: "a"))
echo role(Guest(name: "a"))
echo role(first(1))
echo role(first(1))
for x in all(true) { echo role(x) }
for x in all(true) { echo role(x) }
let w: Who = Guest(name: "b")
echo match w { Guest => name(w), any => "none" }
echo staff(Guest(name: "a"))"#,
    );
    project.put("lib.kscript", LIB);
    project.parity(
        "run\nadmin\nrun\nguest\nguest\nrun\nguest\nguest\nrun\nadmin\nguest\nadmin\nguest\nb\nguest",
    );
    // A private field still has no key, in a union or not.
    let source = fs::read_to_string(project.0.join("main.kscript")).unwrap();
    project.put(
        "main.kscript",
        &source.replace(
            "echo staff(Guest(name: \"a\"))",
            "echo staff(Staff(name: \"a\"))",
        ),
    );
    project.parity_fails("KS_HIDDEN");
}

#[test]
fn a_member_may_have_a_function_field() {
    Project::new(
        "struct A { f: fn(int): int }\nstruct B { n: int }\ntype AB = A | B\nfn two(n: int): int => n * 2\nfn go(x: AB): int => match x { A => 1, B => x.n }\necho go(A(f: two)) + go(B(n: 4))",
    )
    .parity("5");
}

#[test]
fn a_value_checked_as_another_struct_is_no_longer_the_member() {
    let mut cases = Vec::new();
    for (admin, guest) in [
        ("", ""),
        (", level: private set int = 0", ", level: int"),
        (", token?: private string", ", token?: string"),
    ] {
        let types = format!(
            "struct Admin {{ name: string{admin} }}\nstruct Guest {{ name: string{guest} }}\ntype Who = Admin | Guest\nfn role(x: Who): string => match x {{ Admin => \"admin\", Guest => \"guest\" }}\n"
        );
        // A struct that was never in a union, and one that left it.
        for start in [
            "let open: any = Admin(name: \"a\")",
            "let a: Who = Admin(name: \"a\")\nlet open: any = a",
        ] {
            let source = format!("{types}{start}\nlet g: Guest = open\n");
            cases.push((format!("{source}echo role(g)"), true));
            cases.push((format!("{source}echo [g]->map(role)"), false));
        }
        cases.push((format!(
            "{types}fn demote(a: Admin): Guest => a\nlet g = demote(Admin(name: \"a\"))\necho [g]->map(role)"
        ), false));
    }
    let (sources, success): (Vec<_>, Vec<_>) = cases.into_iter().unzip();
    let results = crate::support::program::native_probes("", &sources, &[]);
    for (i, source) in sources.iter().enumerate() {
        let project = Project::new(source);
        let built = results.as_ref().map(|batch| &batch[i]);
        if success[i] {
            project.parity_with("guest", built);
        } else {
            project.parity_fails_with("KS_TYPE", built);
        }
    }
}

#[test]
fn a_union_neither_loses_nor_forges_a_private_field() {
    let project = Project::new("");
    project.put(
        "staff.kscript",
        "export struct Admin { name: string, level: private set int = 0 }\nexport struct Guest { name: string, level: int }\nexport type Who = Admin | Guest\nexport fn admin(): Who => Admin(name: \"a\", level: 7)\nexport fn role(x: Who): string => match x { Admin => \"admin {x.level}\", Guest => \"guest {x.level}\" }\n",
    );
    let head = "import './staff.kscript' as staff\n";
    // Through the plain struct and back, the declaring file's value is kept.
    project.put(
        "main.kscript",
        &format!(
            "{head}let a: any = staff.admin()\nlet g: staff.Guest = a\nlet open: any = g\nlet back: staff.Admin = open\necho back.level\necho staff.role(back)\necho staff.role(g)"
        ),
    );
    project.parity("7\nadmin 7\nguest 7");
    // Another file's value gains nothing by passing through the union.
    for through in [
        "let open: any = g",
        "let w: staff.Who = g\nlet open: any = w",
    ] {
        project.put(
            "main.kscript",
            &format!(
                "{head}let g: staff.Guest = {{name: \"a\", level: 9}}\n{through}\nlet back: staff.Admin = open\necho back.level"
            ),
        );
        project.parity_fails("KS_PRIVATE");
    }
    // A guest that was an admin leaves the union as a guest.
    project.put(
        "main.kscript",
        &format!(
            "{head}let a: any = staff.admin()\nlet g: staff.Guest = a\nlet w: staff.Who = g\necho staff.role(w)\nlet open: any = w\nlet back: staff.Admin = open\necho back.level"
        ),
    );
    project.parity_fails("KS_PRIVATE");
}

#[test]
fn a_union_costs_no_depth_and_long_type_chains_compile() {
    // The deepest data a plain struct takes, at the root and below it.
    for (levels, fits) in [(48, true), (49, false)] {
        let mut json = "{\"k\":\"l\"}".to_owned();
        for _ in 1..levels {
            json = format!("{{\"k\":\"n\",\"c\":{json}}}");
        }
        for types in [
            "struct Leaf { k: \"l\" }\nstruct Node { k: \"n\", c: Tree }\ntype Tree = Leaf | Node",
            "struct Tree { k: string, c?: Tree }",
        ] {
            let project = Project::new(&format!(
                "{types}\nlet t: Tree = '{json}'->parseJson()\necho 1"
            ));
            match (fits, types.contains("Leaf")) {
                (false, _) => project.parity_fails("KS_TYPE"),
                (true, true) => {
                    project.put(
                        "main.kscript",
                        &format!(
                            "{types}\nfn count(t: Tree): int => match t {{ Leaf => 1, Node => 1 + count(t.c) }}\nlet t: Tree = '{json}'->parseJson()\necho count(t)"
                        ),
                    );
                    project.parity("48");
                }
                (true, false) => project.parity("1"),
            }
        }
    }
    let chain = 12_000;
    let mut source = format!(
        "struct A {{ n: int }}\nstruct B {{ m: int }}\ntype AB = A | B\nstruct S{chain} {{ z: AB }}\n"
    );
    for n in 0..chain {
        source += &format!("struct S{n} {{ a?: S{} }}\n", n + 1);
    }
    rejects(&format!("{source}fn f(x: any): S0 => x"), "KS_TYPE", "x");
}

#[test]
fn data_that_names_no_struct_fails_in_both_implementations() {
    for (country, code) in [("FR", "KS_REFINEMENT"), (UNSHOWN, "KS_REFINEMENT")] {
        Project::using(&format!(
            "let m: AnyMember = '{{\"country\":\"{country}\",\"id\":1}}'->parseJson()\necho area(m)"
        ))
        .parity_fails(code);
    }
}

#[test]
fn a_field_not_every_struct_shares_needs_a_match() {
    for (body, code, bad) in [
        ("fn f(m: AnyMember) => m.zip", "KS_FIELD", "zip"),
        ("fn f(m: AnyMember) => m.nope", "KS_FIELD", "nope"),
        // Both have it, each with its own type.
        ("fn f(m: AnyMember) => m.country", "KS_FIELD", "country"),
        ("fn f(p: Pet) => p.lives", "KS_FIELD", "lives"),
        ("fn f(m: AnyMember?) => m.id", "KS_NULLABLE", "m.id"),
        // The text key would answer without the check.
        ("fn f(m: AnyMember) => m[\"zip\"]", "KS_TYPE", "m"),
        ("fn f(m: AnyMember, k: string) => m[k]", "KS_TYPE", "m"),
        (
            "fn f(m: AnyMember) => match m { UsaMember => m.postcode, any => \"\" }",
            "KS_FIELD",
            "postcode",
        ),
        (
            "fn f(m: AnyMember) => match m { UsaMember => m.zip, any => m.postcode }",
            "KS_FIELD",
            "postcode",
        ),
    ] {
        let source = format!("{TYPES}{body}");
        let found = Project::new(&source).invoke("check", &[], 1);
        assert_eq!(found["code"], code, "{body}: {found}");
        if code == "KS_FIELD" {
            assert_eq!(found["start"], source.rfind(bad).unwrap(), "{body}");
        }
    }
    // One name with two types is no shared field.
    refuses(
        "struct A { n: int }\nstruct B { n: string }\ntype AB = A | B\nfn f(x: AB) => x.n",
        "KS_FIELD",
        "n",
    );
}

#[test]
fn a_match_covers_every_struct() {
    let found = refuses(
        "fn f(m: AnyMember) => match m { UsaMember => 1 }",
        "KS_MATCH",
        "}",
    );
    assert_eq!(found["missing"], json!(["GbMember"]));
    assert_eq!(found["arms"], json!(["GbMember"]));
    let found = refuses(
        "fn f(m: AnyMember?) => match m { UsaMember => 1, GbMember => 2 }",
        "KS_MATCH",
        "}",
    );
    assert_eq!(found["arms"], json!(["any"]));
    for (arms, code, bad) in [
        (
            "UsaMember => 1, UsaMember => 2, any => 3",
            "KS_UNREACHABLE",
            "UsaMember",
        ),
        (
            "UsaMember => 1, GbMember => 2, any => 3",
            "KS_UNREACHABLE",
            "any",
        ),
        ("Cat => 1, any => 2", "KS_TYPE", "Cat"),
        ("Member => 1, any => 2", "KS_TYPE", "Member"),
        ("\"US\" => 1, any => 2", "KS_TYPE", "\"US\""),
        ("UsaMember(zip) => 1, any => 2", "KS_TYPE", "UsaMember(zip)"),
    ] {
        refuses(
            &format!("fn f(m: AnyMember) => match m {{ {arms} }}"),
            code,
            bad,
        );
    }
    // A binding with a struct's name is not that struct.
    refuses(
        "fn f(m: AnyMember, Cat: int) => match m { Cat => 1, any => 2 }",
        "KS_TYPE",
        "Cat",
    );
    // Nothing but a union matches by struct, so this could never select.
    refuses(
        "fn f(m: any) => match m { Cat => 1, any => 2 }",
        "KS_TYPE",
        "Cat",
    );
    refuses(
        "fn f(m: Cat) => match m { Cat => 1, any => 2 }",
        "KS_TYPE",
        "Cat",
    );
}

#[test]
fn data_never_becomes_a_union_that_cannot_be_told_apart() {
    for (body, bad) in [
        ("let p: Pet = '{}'->parseJson()", "'{}'->parseJson()"),
        ("let h: Home = '{}'->parseJson()", "'{}'->parseJson()"),
        ("let p: list<Pet> = '[]'->parseJson()", "'[]'->parseJson()"),
        ("let p: Pet = {name: \"Rex\"}", "{name: \"Rex\"}"),
        ("fn f(x: any): Pet => x", "x"),
        ("fn f(x: list<Dog>): list<Pet> => x", "x"),
        (
            "struct Kennel { pet: Dog, pets: list<Pet> }\nfn f(x: Kennel): Home => x",
            "x",
        ),
    ] {
        refuses(body, "KS_TYPE", bad);
    }
    refuses(
        "json HomeApi for Home {}\nlet h: Home = '{}'->parseJson(HomeApi)",
        "KS_TYPE",
        "'{}'->parseJson(HomeApi)",
    );
    refuses(
        "enum Found { pet(pet: Pet), none }\nlet f = Found.decode({})",
        "KS_TYPE",
        "Found.decode({})",
    );
    // Not the same field, not distinct, optional or private: no literal.
    for structs in [
        "struct A { a: \"x\" }\nstruct B { b: \"y\" }",
        "struct A { a: \"x\", n: int }\nstruct B { a: \"x\" }",
        "struct A { a: \"x\" }\nstruct B { a: string }",
    ] {
        refuses(
            &format!("{structs}\ntype AB = A | B\nlet v: AB = '{{}}'->parseJson()"),
            "KS_TYPE",
            "'{}'->parseJson()",
        );
    }
}

#[test]
fn only_a_struct_of_the_union_enters_it() {
    for (body, code, bad) in [
        (
            "let m: AnyMember = Member(id: 1)",
            "KS_TYPE",
            "Member(id: 1)",
        ),
        (
            "let m: AnyMember = Dog(name: \"a\")",
            "KS_TYPE",
            "Dog(name: \"a\")",
        ),
        ("let m: AnyMember = \"US\"", "KS_TYPE", "\"US\""),
        ("fn f(m: AnyMember): UsaMember => m", "KS_TYPE", "m"),
        ("fn f(p: Pet): AnyMember => p", "KS_TYPE", "p"),
        // A wider union may hold a struct the narrower one lacks.
        (
            "type Wide = Cat | Dog | UsaMember\nfn f(p: Wide): Pet => p",
            "KS_TYPE",
            "p",
        ),
    ] {
        refuses(body, code, bad);
    }
    let failed =
        Project::using("var m: AnyMember = UsaMember(id: 1, zip: \"94016\")\nm[\"zip\"] = \"1\"")
            .invoke("check", &[], 1);
    assert_eq!(failed["code"], "KS_TYPE", "{failed}");
}

#[test]
fn a_union_joins_two_or_more_different_structs() {
    for (body, code, bad) in [
        ("type X = Cat | Missing", "KS_TYPE", "Missing"),
        ("type X = Cat | Cat", "KS_DUPLICATE", "Cat"),
        ("type X = Cat | Pet", "KS_TYPE", "Pet"),
        ("enum E { a }\ntype X = Cat | E", "KS_TYPE", "E"),
        (
            "error Gone { id: int }\ntype X = Cat | Gone",
            "KS_TYPE",
            "Gone",
        ),
        (
            "struct Page<T> { items: list<T> }\ntype X = Cat | Page",
            "KS_TYPE",
            "Page",
        ),
        ("type X = Cat | string", "KS_TYPE", "string"),
        ("type X = Cat | Dog?", "KS_SYNTAX", "?"),
        ("type X = Cat | list<Dog>", "KS_SYNTAX", "<"),
    ] {
        refuses(body, code, bad);
    }
    for body in ["type X = Cat", "type X = ", "sealed type X = Cat | Dog"] {
        let found = Project::using(body).invoke("check", &[], 1);
        assert_eq!(found["code"], "KS_SYNTAX", "{body}: {found}");
    }
    // A union is not a struct to compose, derive from or map.
    for body in [
        "struct X with [Pet] { a: int }",
        "struct X { name from Pet }",
        "json X for Pet {}",
    ] {
        let found = Project::using(body).invoke("check", &[], 1);
        assert_eq!(found["code"], "KS_TYPE", "{body}: {found}");
    }
}

const ACCOUNTS: &str = r#"export struct Open { kind: "open", owner: string, secret?: private string }
export struct Shut { kind: "shut", owner: string, secret?: private string, balance: private set int = 0 }
export type Account = Open | Shut
export fn open(): Account => Open(owner: "ann", secret: "sk-zq9-never-shown")
export fn reveal(a: Account): string => match a {
    Open => a.secret->reveal() ?? "none"
    Shut => "shut"
}
"#;

#[test]
fn a_union_does_not_open_private_or_hidden_fields() {
    let project = Project::new(
        r#"import './accounts.kscript' as accounts
let a = accounts.open()
echo a.owner
echo a->toJson()
echo accounts.reveal(a).length
let open: any = a
let back: accounts.Account = open
echo accounts.reveal(back).length
fn read(text: string): string {
    let a: accounts.Account = text->parseJson() catch Type => return "{err.code} {err.path}"
    return a.owner
}
echo read('{"kind":"open","owner":"bob"}')
echo read('{"kind":"open","owner":"bob","secret":"x"}')
echo read('{"kind":"shut","owner":"bob","balance":5}')
echo match a { accounts.Open => "open {a.owner}", accounts.Shut => "{a.balance}" }"#,
    );
    project.put("accounts.kscript", ACCOUNTS);
    project.parity(
        "ann\n{\"kind\":\"open\",\"owner\":\"ann\"}\n18\n18\nbob\nKS_PRIVATE secret\nKS_PRIVATE balance\nopen ann",
    );
    for (body, code) in [
        ("fn f(a: accounts.Account) => a.secret", "KS_FIELD"),
        (
            "fn f(a: accounts.Account) => match a { accounts.Open => a.secret, any => null }",
            "KS_PRIVATE",
        ),
        ("fn f(a: accounts.Account) => a[\"secret\"]", "KS_TYPE"),
        (
            "fn f(a: accounts.Account) => a->withHidden([.secret])->toJson()",
            "KS_TYPE",
        ),
    ] {
        project.put(
            "main.kscript",
            &format!("import './accounts.kscript' as accounts\n{body}\n"),
        );
        let found = project.invoke("check", &[], 1);
        assert_eq!(found["code"], code, "{body}: {found}");
    }
    // Hidden in one struct only is another type, so it is not shared.
    refuses(
        "struct A { t: hidden string }\nstruct B { t: string }\ntype AB = A | B\nfn f(x: AB) => x.t",
        "KS_FIELD",
        "t",
    );
    // A struct's own `toJson` may leave fields out.
    refuses(
        "struct A {\n    n: int\n    fn toJson(): string => \"a\"\n}\ntype AB = A | Dog\nfn f(x: AB) => x->toJson()",
        "KS_METHOD",
        "x->toJson()",
    );
}

#[test]
fn an_imported_union_matches_by_the_name_the_file_writes() {
    let project = Project::new("");
    project.put(
        "pets.kscript",
        "export struct Cat { name: string }\nexport struct Dog { name: string, tag: int }\nexport type Pet = Cat | Dog\n",
    );
    project.put(
        "main.kscript",
        "import './pets.kscript' as pets\nlet d: pets.Dog = {name: \"Rex\", tag: 7}\nlet p: pets.Pet = d\necho match p { pets.Cat => \"cat\", pets.Dog => \"dog {p.tag}\" }",
    );
    project.parity("dog 7");
    project.put(
        "main.kscript",
        "import './pets.kscript' as pets\nfn f(p: pets.Pet) => match p { pets.Cat => 1 }",
    );
    let found = project.invoke("check", &[], 1);
    assert_eq!(found["arms"], json!(["pets.Dog"]), "{found}");
}

#[test]
fn describe_lists_the_structs_and_the_literal_field() {
    let found = Project::using("").invoke("describe", &[], 0);
    let types = found["types"].as_array().unwrap();
    let named = |name: &str| types.iter().find(|t| t["name"] == name).unwrap();
    let member = named("AnyMember");
    assert_eq!(member["kind"], "union");
    assert_eq!(member["members"], json!(["UsaMember", "GbMember"]));
    assert_eq!(member["literal"], "country");
    assert!(named("Pet").get("literal").is_none());
}

#[test]
fn completion_offers_structs_arms_and_narrowed_fields() {
    for (tail, items) in [
        ("fn f(m: AnyMember) => m.▏", json!(["id", "nick"])),
        ("fn f(p: Pet) => p.▏", json!(["name"])),
        (
            "fn f(p: Pet) => match p {\n    Cat => p.▏",
            json!(["lives", "name"]),
        ),
        (
            "fn f(p: Pet) => match p {\n    Cat => p.lives\n    Dog => p.▏",
            json!(["name"]),
        ),
        (
            "fn f(p: Pet) => match p {\n    Cat => 1\n    any => p.▏",
            json!(["name"]),
        ),
        ("fn f(p: Pet) => match p {\n    ▏", json!(["Cat", "Dog"])),
        (
            "fn f(p: Pet) => match p {\n    Cat => 1\n    ▏",
            json!(["Dog"]),
        ),
        ("type New = Cat | Ho▏", json!(["Home"])),
        ("type New = Ca▏", json!(["Cat"])),
    ] {
        let (before, _) = tail.split_once('▏').unwrap();
        let source = format!("{TYPES}{before}");
        let project = Project::new(&source);
        let found = project.invoke("complete", &[&source.len().to_string()], 0);
        let mut found = found["items"].as_array().unwrap().clone();
        found.sort_by_key(|item| item.to_string());
        assert_eq!(json!(found), items, "{tail}");
    }
}

#[cfg(feature = "fmt")]
#[test]
fn the_formatter_keeps_a_union_on_one_line() {
    let output = |source: &str| {
        let project = Project::new(source);
        project.put(
            "kscript.json",
            r#"{"schemaVersion":1,"dependencies":{"kscript/fmt":{"version":"0.1.0"}}}"#,
        );
        let out = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .env_remove("KSCRIPT_ENV")
            .current_dir(&project.0)
            .args(["fmt", "main.kscript", "--env", "dev", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let found: Value = serde_json::from_slice(&out.stdout).unwrap();
        found["result"]["formatted"].as_str().unwrap().to_owned()
    };
    let tidy = "type Pet = Cat | lib.Dog\n";
    assert_eq!(output("type Pet=Cat|lib.Dog\n"), tidy);
    assert_eq!(output("type Pet =\n    Cat\n    | lib.Dog\n"), tidy);
    assert_eq!(output(tidy), tidy);
}

#[cfg(feature = "host")]
mod served {
    use super::*;

    const ROUTES: &str = r#"
export interface State { url: string, path: string, body: map? }
export fn block(url: string, body: map? = null): State => {url: url, path: "", body: body}
export fn get(self: State, path: string): State => {url: self.url, path: path, body: self.body}
export fn matches(self: State): bool => self.url == self.path
export fn input(self: State): map? => self.body
export fn param(self: State, name: string): string? => null
export fn reject(self: State, name: string): string => "reject " + name
export fn invalid(self: State, err: map): string => "422 " + err.path
export fn handle(self: State, value: any): string => value->toJson()
export fn finish(self: State): string => "miss"
"#;

    #[test]
    fn a_typed_body_is_read_as_the_struct_it_names() {
        let source = format!(
            r#"import './routes.kscript' as routes
{TYPES}
struct Gift {{ to: AnyMember, amount: int }}
fn join(input: AnyMember): string => "{{input.id}} {{area(input)}}"
fn give(input: Gift): string => "{{input.amount}} {{area(input.to)}}"
fn serve(url: string, body: map?): string => routes(url, body) {{
    get("/join", join)
    get("/give", give)
}}
echo serve("/join", {{country: "US", id: 1, zip: "94016", role: "admin"}})
echo serve("/join", {{country: "GB", id: "7", postcode: "N1"}})
echo serve("/join", {{country: "US", id: 1, zip: "1"}})
echo serve("/join", {{country: "FR", id: 1}})
echo serve("/join", {{id: 1}})
echo serve("/join", null)
echo serve("/give", {{amount: "5", to: {{country: "GB", id: 1, postcode: "E2"}}}})
echo serve("/give", {{amount: 5, to: {{id: 1}}}})"#
        );
        let project = Project::new(&source);
        project.put("routes.kscript", ROUTES);
        project.parity(
            "\"1 94016\"\n\"7 N1\"\n422 zip\n422 country\n422 country\nreject body\n\"5 E2\"\n422 to.country",
        );
        for handler in [
            "fn join(input: Pet): string => \"\"",
            "fn join(input: Home): string => \"\"",
        ] {
            project.put(
                "main.kscript",
                &format!("import './routes.kscript' as routes\n{TYPES}{handler}\nfn serve(): string => routes(\"/a\") {{ get(\"/a\", join) }}"),
            );
            assert_eq!(project.invoke("check", &[], 1)["code"], "KS_TYPE");
        }
    }

    #[test]
    fn a_union_does_not_carry_an_unexposed_model_out() {
        const ORM: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any }
export interface Model { table: string }
export fn block(name: string, table: string = "t", exposed: bool = false): Model => {table: table}
export fn field(self: Model, name: string, type: FieldType): Model => self
"#;
        let check = |body: &str, status: i32| {
            let project = Project::new(&format!(
                "import './orm.kscript' as orm\nimport './routes.kscript' as routes\n{TYPES}\
                 orm Secret {{ id: int, hash: string }}\norm Post(exposed) {{ id: int }}\n{body}\n\
                 fn serve(): string => routes(\"/a\") {{ get(\"/a\", show) }}\necho serve()"
            ));
            project.put("orm.kscript", ORM);
            project.put("routes.kscript", ROUTES);
            project.invoke("check", &[], status)
        };
        check("fn show(): Pet => Dog(name: \"Rex\")", 0);
        for body in [
            "struct Card { row: Secret }\ntype Any = Card | Dog\nfn show(): Any => Dog(name: \"a\")",
            "struct Card { row: Secret }\ntype Any = Card | Dog\nfn show(): list<Any> => []",
            "struct Bag { all: any }\ntype Any = Bag | Dog\nfn show(): Any => Dog(name: \"a\")",
        ] {
            assert_eq!(check(body, 3)["code"], "KS_EXPOSE", "{body}");
        }
        // A model is not a struct a union joins, exposed or not.
        for model in ["Secret", "Post"] {
            let found = check(&format!("type Any = {model} | Dog\nfn show(): int => 1"), 3);
            assert_eq!(found["code"], "KS_TYPE", "{found}");
        }
    }
}
