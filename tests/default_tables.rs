//! A model without `table:` gets its name in snake case and plural. Two models
//! may not share a default table.
#![cfg(feature = "host")]
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export type Id with [int] { min: 1 }
export interface Model { table: string, columns: list<string> }
export fn block(name: string, table: string? = null, exposed: bool = false): Model => {table: table ?? "", columns: []}
export fn field(self: Model, name: string, type: FieldType): Model => self->set("columns", self.columns->push(name))
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-tables-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("orm.kscript", ORM);
        project
    }
    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }
    fn run(&self, action: &str, source: &str) -> (Option<i32>, Value) {
        let text = format!("import \"./orm.kscript\" as orm\n{source}");
        self.write("main.kscript", &text);
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args([action, "main.kscript"])
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    fn output(&self, source: &str) -> String {
        let (status, data) = self.run("run", source);
        assert_eq!(status, Some(0), "{source}\n{data}");
        data["result"]["output"].as_str().unwrap().to_owned()
    }
    fn refused(&self, source: &str) -> String {
        let (status, data) = self.run("check", source);
        assert_eq!(status, Some(1), "{source}\n{data}");
        data["diagnostics"][0]["code"].as_str().unwrap().to_owned()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_default_table_is_the_plural_of_the_model_name() {
    let p = Project::new("plural");
    for (model, table) in [
        ("Book", "books"),
        ("BlogPost", "blog_posts"),
        ("HTTPLog", "http_logs"),
        ("Category", "categories"),
        ("Day", "days"),
        ("Status", "statuses"),
        ("Box", "boxes"),
        ("Branch", "branches"),
        ("Dish", "dishes"),
        ("Fez", "fezes"),
        ("Address", "addresses"),
    ] {
        let source = format!("orm {model} {{ id: orm.Id }}\necho {model}.table");
        assert_eq!(p.output(&source), table, "{model}");
    }
    assert_eq!(
        p.output("orm Person(table: \"people\") { id: orm.Id }\necho Person.table"),
        "people"
    );
}

#[test]
fn a_default_table_belongs_to_one_model() {
    let p = Project::new("shared");
    p.write(
        "other.kscript",
        "import \"./orm.kscript\" as orm\nexport orm User { id: orm.Id }\n",
    );
    for source in [
        "orm HTTPLog { id: orm.Id }\norm HttpLog { id: orm.Id }",
        "orm BlogPost { id: orm.Id }\norm Blog_Post { id: orm.Id }",
        "orm Category { id: orm.Id }\norm Categorie { id: orm.Id }",
        // Another file.
        "import \"./other.kscript\" as other\norm User { id: orm.Id }",
        // One side wrote the table, the other did not.
        "orm Book { id: orm.Id }\norm Volume(table: \"books\") { id: orm.Id }",
    ] {
        assert_eq!(p.refused(source), "KS_DUPLICATE", "{source}");
    }
    // Both write it, so sharing is meant.
    let shared = "import \"./other.kscript\" as other\n\
                  orm User(table: \"users\") { id: orm.Id }\n\
                  orm Login(table: \"users\") { id: orm.Id }\necho Login.table";
    p.write(
        "other.kscript",
        "import \"./orm.kscript\" as orm\nexport orm User(table: \"users\") { id: orm.Id }\n",
    );
    assert_eq!(p.output(shared), "users");
}

#[test]
fn a_library_model_holds_its_default_table_too() {
    let p = Project::new("library");
    fs::create_dir(p.0.join("shop")).unwrap();
    p.write("shop/orm.kscript", ORM);
    p.write(
        "shop/index.kscript",
        "import \"./orm.kscript\" as orm\nexport orm Order { id: orm.Id }\n",
    );
    p.write(
        "shop/kscript.json",
        r#"{"schemaVersion":1,"kind":"library","name":"acme/shop","version":"1.0.0",
            "exports":{".":"index.kscript"},"dependencies":{}}"#,
    );
    p.write(
        "kscript.json",
        r#"{"schemaVersion":1,"dependencies":{"acme/shop":{"path":"shop"}}}"#,
    );
    let (status, data) = p.run("lock", "");
    assert_eq!(status, Some(0), "{data}");
    let source = "import \"acme/shop\" as shop\norm Order { id: orm.Id }";
    assert_eq!(p.refused(source), "KS_DUPLICATE");
}

#[test]
fn a_flag_is_not_a_table_and_a_positional_text_is() {
    let p = Project::new("header");
    assert_eq!(
        p.output("orm Book(exposed) { id: orm.Id }\necho Book.table"),
        "books"
    );
    assert_eq!(
        p.output("orm Book(\"library\") { id: orm.Id }\necho Book.table"),
        "library"
    );
}

#[test]
fn a_model_inside_a_function_or_block_holds_its_table() {
    let p = Project::new("nested");
    let top = "orm Secret(table: \"books\") { id: orm.Id }\n";
    for source in [
        "fn leak(): string {\n orm Book { id: orm.Id }\n return Book.table\n}\necho leak()",
        // Never called.
        "fn leak(): string {\n orm Book { id: orm.Id }\n return Book.table\n}",
        "if true {\n orm Book { id: orm.Id }\n echo Book.table\n}",
    ] {
        assert_eq!(
            p.refused(&format!("{top}{source}")),
            "KS_DUPLICATE",
            "{source}"
        );
    }
    // Two declarations of one name in one file are two models.
    let twice = "fn f(): string {\n orm Book { id: orm.Id }\n return Book.table\n}\n\
                 fn g(): string {\n orm Book { id: orm.Id }\n return Book.table\n}\necho f() + g()";
    assert_eq!(p.refused(twice), "KS_DUPLICATE");
}

#[test]
fn a_computed_table_is_resolved_or_refused() {
    let p = Project::new("computed");
    let book = "orm Book { id: orm.Id }\n";
    p.write("names.kscript", "export const T: string = \"books\"\n");
    for source in [
        "const T: string = \"books\"\norm Volume(table: T) { id: orm.Id }",
        "const T = \"books\"\norm Volume(T) { id: orm.Id }",
        "import \"./names.kscript\" as n\norm Volume(table: n.T) { id: orm.Id }",
    ] {
        assert_eq!(
            p.refused(&format!("{source}\n{book}")),
            "KS_DUPLICATE",
            "{source}"
        );
    }
    for source in [
        "orm Volume(table: \"boo\" + \"ks\") { id: orm.Id }",
        "let t = \"books\"\norm Volume(table: t) { id: orm.Id }",
        "orm Volume(table: null) { id: orm.Id }",
        "fn f(t: string): string {\n orm Volume(table: t) { id: orm.Id }\n return Volume.table\n}",
    ] {
        assert_eq!(
            p.refused(&format!("{book}{source}")),
            "KS_CONST",
            "{source}"
        );
    }
    let named =
        "const T: string = \"shelf\"\norm Volume(table: T) { id: orm.Id }\necho Volume.table";
    assert_eq!(p.output(named), "shelf");
}

#[test]
fn a_hidden_link_table_is_not_a_models_table() {
    let p = Project::new("links");
    let pair = "orm Post { id: orm.Id, tags: orm.ManyToMany<Tags> }\norm Tags { id: orm.Id }\n";
    let model = "orm PostTag { id: orm.Id }";
    for source in [format!("{pair}{model}"), format!("{model}\n{pair}")] {
        assert_eq!(p.refused(&source), "KS_DUPLICATE", "{source}");
    }
    // A written table reads the hidden pairs just the same, in either order and
    // from another file.
    let written = "orm Pick(table: \"post_tags\") { id: orm.Id }";
    let constant = "const T: string = \"post_tags\"\norm Pick(table: T) { id: orm.Id }";
    p.write(
        "pick.kscript",
        &format!("import \"./orm.kscript\" as orm\nexport {written}\n"),
    );
    for source in [
        format!("{pair}{written}"),
        format!("{written}\n{pair}"),
        format!("{constant}\n{pair}"),
        format!("import \"./pick.kscript\" as pick\n{pair}"),
        format!("{pair}fn f(): string {{\n {written}\n return Pick.table\n}}"),
    ] {
        assert_eq!(p.refused(&source), "KS_DUPLICATE", "{source}");
    }
    // A declared link model has no hidden table, so it may take the name.
    let through = "orm Post { id: orm.Id, tags: orm.ManyToMany<Tags>(through: Pick) }\n\
                   orm Tags { id: orm.Id }\n\
                   orm Pick(table: \"post_tags\") { id: orm.Id, post: Post.Id, tag: Tags.Id }\n\
                   echo Pick.table";
    assert_eq!(p.output(through), "post_tags");
    // Both sides of one relation share their table.
    let both = "orm Post { id: orm.Id, tags: orm.ManyToMany<Tag> }\n\
                orm Tag { id: orm.Id, posts: orm.ManyToMany<Post> }\necho Post.table";
    assert_eq!(p.output(both), "posts");
}

#[test]
fn only_the_table_parameter_takes_a_positional_table() {
    let p = Project::new("positional");
    // Here the second parameter is the key.
    p.write(
        "keyed.kscript",
        &ORM.replace(
            "name: string, table: string? = null,",
            "name: string, key: string = \"id\", table: string? = null,",
        ),
    );
    let import = "import \"./keyed.kscript\" as keyed\n";
    let keyed = format!("{import}keyed User(\"uid\") {{ id: keyed.Id }}\necho User.table");
    assert_eq!(p.output(&keyed), "users");
    let third =
        format!("{import}keyed User(\"uid\", \"people\") {{ id: keyed.Id }}\necho User.table");
    assert_eq!(p.output(&third), "people");
}

#[test]
fn a_model_default_takes_an_enum_member_bare_or_qualified() {
    let p = Project::new("bare-default");
    for source in [
        "enum S { open }\norm Book { id: orm.Id, state: S = open }\necho Book.table",
        "enum S { open }\norm Book { id: orm.Id, state: S = S.open }\necho Book.table",
    ] {
        assert_eq!(p.output(source), "books", "{source}");
    }
    p.write(
        "models.kscript",
        "import \"./orm.kscript\" as orm\nexport enum S { open }\nexport orm Book { id: orm.Id, state: S = open }\n",
    );
    // The file that imports the model is checked through it.
    assert_eq!(
        p.output("import \"./models.kscript\" as models\necho 1"),
        "1"
    );
}
