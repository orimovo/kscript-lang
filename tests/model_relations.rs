//! Plan step 19: each model's own ID type, and relations between models. The
//! compiler describes a relation to the library and never adds a query.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface Relation { kind: string, by: string, model?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct HasOne<T> { item: T?, loaded: bool = false }
export interface Model { table: string, columns: list<string>, relations: map, load: list }
export fn block(name: string, exposed: bool = false): Model => {table: name, columns: [], relations: {}, load: []}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.relation != null => return self->set("relations", self.relations->set(name, type.relation))
    return self->set("columns", self.columns->push(name))
}
export fn with(self: Model, relations: list<Self.Field>): Model => self->set("load", relations)
"#;

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-relation-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        fs::write(root.join("orm.kscript"), ORM).unwrap();
        Self(root)
    }
    fn run(&self, action: &str, source: &str) -> (Option<i32>, Value) {
        let text = format!("import \"./orm.kscript\" as orm\n{source}");
        fs::write(self.0.join("main.kscript"), text).unwrap();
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
        assert_eq!(status, Some(3), "{source}\n{data}");
        data["diagnostics"][0]["code"].as_str().unwrap().to_owned()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MODELS: &str = "orm User { id: orm.Id, name: string, posts: orm.HasMany<Post>, desk: orm.HasOne<Desk> }\n\
                      orm Post { id: orm.Id, author: User.Id, title: string, desk: orm.HasOne<Desk> }\n\
                      orm Desk { id: orm.Id, user: User.Id, post: Post.Id }\n";

#[test]
fn a_model_gets_its_own_id_type() {
    let p = Project::new("ids");
    let models = "orm User { id: orm.Id, name: string }\norm Post { id: orm.Id, author: User.Id }\n\
                  fn post(id: Post.Id): int => id\nfn all(ids: list<Post.Id>): int => ids.length\n\
                  let p: Post = {id: 4, author: 9}\n";
    let ok = format!(
        "{models}echo post(p.id)\necho post(7)\necho all([1, 2])\nlet n: int = p.author\necho n"
    );
    assert_eq!(p.output(&ok), "4\n7\n2\n9");
    for wrong in [
        "echo post(p.author)",
        "let ids: list<User.Id> = [1]\necho all(ids)",
        "let ids: list<Post.Id> = [1, p.author]",
        "let u: User = {id: p.id, name: 'x'}",
        "let maybe: User.Id? = 3\nlet q: Post.Id? = maybe",
    ] {
        assert_eq!(p.refused(&format!("{models}{wrong}")), "KS_TYPE", "{wrong}");
    }
    // A model's own ID fits its own list, nullable or not.
    let listed = format!(
        "{models}let ids: list<Post.Id> = [p.id, 5]\nlet more: list<Post.Id>? = [p.id]\n\
         echo all(ids)\necho all([p.id])\necho more == null"
    );
    assert_eq!(p.output(&listed), "2\n1\nfalse");
    // The library's own rule carries over.
    assert_eq!(p.refused(&format!("{models}echo post(0)")), "KS_REFINEMENT");
}

#[test]
fn an_id_type_is_usable_from_an_importing_file_and_as_a_bare_name() {
    let p = Project::new("imported");
    fs::write(
        p.0.join("models.kscript"),
        "import \"./orm.kscript\" as orm { Id }\nexport orm User { id: Id, name: string }\n",
    )
    .unwrap();
    let source = "import \"./models.kscript\" as models\n\
                  orm Post { id: orm.Id, author: models.User.Id }\n\
                  fn user(id: models.User.Id): int => id\nlet p: Post = {id: 4, author: 9}\n";
    assert_eq!(p.output(&format!("{source}echo user(p.author)")), "9");
    assert_eq!(p.refused(&format!("{source}echo user(p.id)")), "KS_TYPE");
}

#[test]
fn a_relation_reaches_the_library_with_the_field_that_holds_the_id() {
    let p = Project::new("described");
    let out = p.output(&format!(
        "{MODELS}echo User->toJson()\nfn inside(): string => Post->toJson()\necho inside()"
    ));
    let mut lines = out
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    let user = lines.next().unwrap();
    assert_eq!(user["columns"], json!(["id", "name"]));
    let posts = &user["relations"]["posts"];
    assert_eq!(
        (&posts["kind"], &posts["by"]),
        (&json!("HasMany"), &json!("author"))
    );
    assert_eq!(posts["model"]["columns"], json!(["id", "author", "title"]));
    // The other side names its relations and goes no further, so two models
    // can name each other.
    assert_eq!(posts["model"]["relations"]["desk"]["model"], Value::Null);
    assert_eq!(user["relations"]["desk"]["by"], "user");
    let post = lines.next().unwrap();
    assert_eq!(post["relations"]["desk"]["by"], "post");
}

#[test]
fn a_model_related_to_itself_needs_a_second_id_field() {
    let p = Project::new("itself");
    // The key is the field of the library's type, wherever it is written.
    for fields in ["id: orm.Id, parent: Cat.Id?", "parent: Cat.Id, id: orm.Id"] {
        let out = p.output(&format!(
            "orm Cat {{ {fields}, kittens: orm.HasMany<Cat> }}\necho Cat->toJson()"
        ));
        let cat: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(cat["relations"]["kittens"]["by"], "parent", "{fields}");
    }
    let alone = "orm Cat { id: orm.Id, kittens: orm.HasMany<Cat> }";
    assert_eq!(p.refused(alone), "KS_RELATION");
}

#[test]
fn a_relation_can_name_a_model_of_an_imported_file() {
    let p = Project::new("across");
    fs::write(
        p.0.join("models.kscript"),
        "import \"./orm.kscript\" as orm\nexport orm User { id: orm.Id }\n\
         export orm Post { id: orm.Id, author: User.Id, twin: orm.HasMany<Note> }\n\
         export orm Note { id: orm.Id, post: Post.Id }\n",
    )
    .unwrap();
    let out = p.output("import \"./models.kscript\" as models\necho models.Post()->toJson()");
    let post: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(post["relations"]["twin"]["model"]["table"], "Note");
}

#[test]
fn a_relation_without_one_matching_id_field_is_refused() {
    let p = Project::new("links");
    for source in [
        // None, two, and a model with no ID of its own.
        "orm User { id: orm.Id, posts: orm.HasMany<Post> }\norm Post { id: orm.Id }",
        "orm User { id: orm.Id, posts: orm.HasMany<Post> }\norm Post { id: orm.Id, a: User.Id, b: User.Id }",
        "orm User { id: int, posts: orm.HasMany<Post> }\norm Post { id: orm.Id }",
        "struct Post { id: int }\norm User { id: orm.Id, posts: orm.HasMany<Post> }",
    ] {
        assert_eq!(p.refused(source), "KS_RELATION", "{source}");
    }
}

#[test]
fn a_list_of_fields_is_written_in_place_and_checked() {
    let p = Project::new("fields");
    let load = |list: &str| format!("{MODELS}echo User->with({list}).load->toJson()");
    assert_eq!(p.output(&load("[.posts, desk]")), "[\"posts\",\"desk\"]");
    assert_eq!(p.output(&load("[]")), "[]");
    for (list, code) in [
        ("[.nope]", "KS_ENUM"),
        ("[posts, 'desk; --']", "KS_ENUM"),
        ("['a']->push('b')", "KS_ARGUMENT"),
    ] {
        assert_eq!(p.refused(&load(list)), code, "{list}");
    }
}
