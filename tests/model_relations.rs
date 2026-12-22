//! Plan step 19: each model's own ID type, and relations between models. The
//! compiler describes a relation to the library and never adds a query.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface Relation { kind: string, by: string, to?: string, key?: string, toKey?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export struct HasOne<T> { item: T?, loaded: bool = false }
export interface Model { table: string, columns: list<string>, relations: map, load: list }
export fn block(name: string, exposed: bool = false): Model => {table: name, columns: [], relations: {}, load: []}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.relation != null => return self->set("relations", self.relations->set(name, type.relation))
    return self->set("columns", self.columns->push(name))
}
export fn with(self: Model, relations: list<Self.Field>): Model => self->set("load", relations)
export fn create(self: Model, values: Self): string => values->keys()->join(",")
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

fn relation(p: &Project, source: &str, model: &str, field: &str) -> Value {
    let out = p.output(&format!("{source}\necho {model}->toJson()"));
    let model: Value = serde_json::from_str(&out).unwrap();
    model["relations"][field].clone()
}

#[test]
fn by_names_one_of_several_linking_fields() {
    let p = Project::new("by");
    let post = "orm Post { id: orm.Id, author: User.Id, editor: User.Id?, title: string }";
    let user =
        |fields: &str| format!("orm User {{ id: orm.Id, name: string, {fields} }}\n{post}\n");
    let both =
        user("written: orm.HasMany<Post>(by: .author), edited: orm.HasMany<Post>(by: .editor)");
    assert_eq!(relation(&p, &both, "User", "written")["by"], "author");
    assert_eq!(relation(&p, &both, "User", "edited")["by"], "editor");
    // Naming the only linking field is allowed.
    let one = "orm User { id: orm.Id, posts: orm.HasOne<Post>(by: .author) }\n\
               orm Post { id: orm.Id, author: User.Id }";
    assert_eq!(relation(&p, one, "User", "posts")["by"], "author");
    for (field, code) in [
        ("posts: orm.HasMany<Post>", "KS_RELATION"),
        // Another field, an unknown one and the other model's own key.
        ("posts: orm.HasMany<Post>(by: .title)", "KS_RELATION"),
        ("posts: orm.HasMany<Post>(by: .nope)", "KS_RELATION"),
        ("posts: orm.HasMany<Post>(by: .id)", "KS_RELATION"),
        ("posts: orm.HasMany<Post>(by: 'author')", "KS_ARGUMENT"),
        ("posts: orm.HasMany<Post>(by)", "KS_RELATION"),
        ("posts: orm.HasMany<Post>(via: .author)", "KS_ARGUMENT"),
        ("posts: orm.HasMany<Post>(through: Post)", "KS_ARGUMENT"),
        ("nick: string(by: .author)", "KS_ARGUMENT"),
        (
            "posts: orm.HasMany<Post>(by: .author, by: .editor)",
            "KS_DUPLICATE",
        ),
    ] {
        assert_eq!(p.refused(&user(field)), code, "{field}");
    }
}

#[test]
fn many_to_many_names_the_columns_of_a_hidden_table() {
    let p = Project::new("many");
    let models = "orm BlogPost { id: orm.Id, tags: orm.ManyToMany<Tag> }\n\
                  orm Tag { id: orm.Id, name: string, posts: orm.ManyToMany<BlogPost> }";
    let tags = relation(&p, models, "BlogPost", "tags");
    assert_eq!(
        (&tags["kind"], &tags["by"], &tags["to"]),
        (&json!("ManyToMany"), &json!("blog_post"), &json!("tag"))
    );
    assert_eq!(tags["model"]["columns"], json!(["id", "name"]));
    assert_eq!(tags["model"]["relations"]["posts"]["model"], Value::Null);
    assert_eq!(tags["through"], Value::Null);
    let posts = relation(&p, models, "Tag", "posts");
    assert_eq!(
        (&posts["by"], &posts["to"]),
        (&json!("tag"), &json!("blog_post"))
    );
    let tag = "orm Tag { id: orm.Id }";
    for source in [
        // One table cannot hold two relations, or two IDs under one name.
        format!("{tag}\norm Post {{ id: orm.Id, a: orm.ManyToMany<Tag>, b: orm.ManyToMany<Tag> }}"),
        "orm Post { id: orm.Id, similar: orm.ManyToMany<Post> }".into(),
        format!("{tag}\norm Post {{ id: orm.Id, tags: orm.ManyToMany<Tag>(by: .id) }}"),
        // Either side without an ID, and a target that is no model.
        format!("{tag}\norm Post {{ id: int, tags: orm.ManyToMany<Tag> }}"),
        "orm Tag { id: int }\norm Post { id: orm.Id, tags: orm.ManyToMany<Tag> }".into(),
        "struct Tag { id: int }\norm Post { id: orm.Id, tags: orm.ManyToMany<Tag> }".into(),
    ] {
        assert_eq!(p.refused(&source), "KS_RELATION", "{source}");
    }
}

#[test]
fn through_uses_the_ids_of_a_declared_link_model() {
    let p = Project::new("through");
    let models = |options: &str, link: &str| {
        format!(
            "orm Post {{ id: orm.Id, tags: orm.ManyToMany<Tag>({options}) }}\norm Tag {{ id: orm.Id }}\n\
             orm PostTag {{ id: orm.Id, {link} }}"
        )
    };
    let good = models("through: PostTag", "label: Tag.Id, entry: Post.Id");
    let tags = relation(&p, &good, "Post", "tags");
    assert_eq!(
        (&tags["by"], &tags["to"]),
        (&json!("entry"), &json!("label"))
    );
    assert_eq!(tags["through"]["table"], "PostTag");
    // A model linked to itself says which field holds its own ID.
    let follow = "orm User { id: orm.Id, following: orm.ManyToMany<User>(through: Follow, by: .follower) }\n\
                  orm Follow { id: orm.Id, follower: User.Id, followed: User.Id }";
    let following = relation(&p, follow, "User", "following");
    assert_eq!(
        (&following["by"], &following["to"]),
        (&json!("follower"), &json!("followed"))
    );
    // Two relations to one model are fine once one names its own table.
    let two = "orm Post { id: orm.Id, tags: orm.ManyToMany<Tag>, pinned: orm.ManyToMany<Tag>(through: Pin) }\n\
               orm Tag { id: orm.Id }\norm Pin { id: orm.Id, post: Post.Id, tag: Tag.Id }";
    assert_eq!(
        relation(&p, two, "Post", "pinned")["through"]["table"],
        "Pin"
    );
    for (options, link, code) in [
        ("through: PostTag", "post: Post.Id", "KS_RELATION"),
        ("through: PostTag", "tag: Tag.Id", "KS_RELATION"),
        (
            "through: PostTag",
            "a: Post.Id, b: Post.Id, tag: Tag.Id",
            "KS_RELATION",
        ),
        (
            "through: PostTag",
            "post: Post.Id, a: Tag.Id, b: Tag.Id",
            "KS_RELATION",
        ),
        (
            "through: PostTag, by: .tag",
            "post: Post.Id, tag: Tag.Id",
            "KS_RELATION",
        ),
        ("through: Tag", "post: Post.Id, tag: Tag.Id", "KS_RELATION"),
        ("through: Nope", "post: Post.Id, tag: Tag.Id", "KS_TYPE"),
        (
            "through: string",
            "post: Post.Id, tag: Tag.Id",
            "KS_RELATION",
        ),
        (
            "through: 'PostTag'",
            "post: Post.Id, tag: Tag.Id",
            "KS_ARGUMENT",
        ),
    ] {
        let source = models(options, link);
        assert_eq!(p.refused(&source), code, "{source}");
    }
}

#[test]
fn a_link_model_of_an_imported_file_works_and_a_composed_one_is_refused() {
    let p = Project::new("link-across");
    fs::write(
        p.0.join("models.kscript"),
        "import \"./orm.kscript\" as orm\nexport orm Tag { id: orm.Id }\n\
         export orm Post { id: orm.Id }\nexport orm Mark { id: orm.Id, tag: Tag.Id, post: Post.Id }\n\
         export orm Entry { id: orm.Id, tags: orm.ManyToMany<Tag>(through: Pair) }\n\
         export orm Pair { id: orm.Id, entry: Entry.Id, tag: Tag.Id }\n",
    )
    .unwrap();
    let out = p.output("import \"./models.kscript\" as models\necho models.Entry()->toJson()");
    let entry: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(entry["relations"]["tags"]["through"]["table"], "Pair");
    let local = |import: &str, name: &str| {
        format!(
            "import \"./models.kscript\" as models{import}\n\
             orm Note {{ id: orm.Id, tags: orm.ManyToMany<models.Tag>(through: {name}) }}\n\
             orm NoteTag {{ id: orm.Id, note: Note.Id, tag: models.Tag.Id }}"
        )
    };
    let tags = relation(&p, &local("", "NoteTag"), "Note", "tags");
    assert_eq!(tags["to"], "tag");
    // A link model that does not hold this model's ID.
    for (import, name) in [("", "models.Mark"), (" { Mark }", "Mark")] {
        assert_eq!(p.refused(&local(import, name)), "KS_RELATION", "{name}");
    }
    let composed = "import \"./models.kscript\" as models { Entry }\n\
                    orm Draft with [Entry] { key: orm.Id }";
    assert_eq!(p.refused(composed), "KS_RELATION");
}

// The name of a hidden table comes from the two models' names, so no other
// pair of models in the program may arrive at it.
#[test]
fn a_hidden_table_belongs_to_one_pair_of_models() {
    let p = Project::new("tables");
    for (file, extra) in [
        (
            "a",
            "export orm Post { id: orm.Id, tags: orm.ManyToMany<Tag> }",
        ),
        ("b", ""),
    ] {
        let text =
            format!("import \"./orm.kscript\" as orm\nexport orm Tag {{ id: orm.Id }}\n{extra}\n");
        fs::write(p.0.join(format!("{file}.kscript")), text).unwrap();
    }
    for source in [
        // Two targets, and two owners, of one name.
        "import \"./a.kscript\" as a\nimport \"./b.kscript\" as b\n\
         orm Entry { id: orm.Id, x: orm.ManyToMany<a.Tag>, y: orm.ManyToMany<b.Tag> }",
        "import \"./a.kscript\" as a\norm Post { id: orm.Id, tags: orm.ManyToMany<a.Tag> }",
        // Names that fold together, and pairs that join to one name.
        "orm HTMLTag { id: orm.Id }\norm HtmlTag { id: orm.Id }\n\
         orm Post { id: orm.Id, x: orm.ManyToMany<HTMLTag>, y: orm.ManyToMany<HtmlTag> }",
        "orm Blog { id: orm.Id, x: orm.ManyToMany<PostTag> }\norm PostTag { id: orm.Id }\n\
         orm BlogPost { id: orm.Id, y: orm.ManyToMany<Tag> }\norm Tag { id: orm.Id }",
        // One side reads a link model, the other the hidden table.
        "orm Post { id: orm.Id, tags: orm.ManyToMany<Tag>(through: Pair) }\n\
         orm Tag { id: orm.Id, posts: orm.ManyToMany<Post> }\n\
         orm Pair { id: orm.Id, post: Post.Id, tag: Tag.Id }",
    ] {
        assert_eq!(p.refused(source), "KS_RELATION", "{source}");
    }
    // Both sides of the link model are written, so the hidden table is a
    // relation of its own.
    let beside = "orm Post { id: orm.Id, tags: orm.ManyToMany<Tag>, pinned: orm.ManyToMany<Tag>(through: Pin) }\n\
                  orm Tag { id: orm.Id, pinnedBy: orm.ManyToMany<Post>(through: Pin) }\n\
                  orm Pin { id: orm.Id, post: Post.Id, tag: Tag.Id }";
    assert_eq!(relation(&p, beside, "Post", "tags")["to"], "tag");
}

#[test]
fn a_relation_says_which_fields_its_ids_come_from() {
    let p = Project::new("keys");
    let models = "orm Post { code: int, ref: orm.Id, tags: orm.ManyToMany<Tag>, notes: orm.HasMany<Note> }\n\
                  orm Tag { num: orm.Id }\norm Note { id: orm.Id, post: Post.Id }";
    let tags = relation(&p, models, "Post", "tags");
    assert_eq!(
        (&tags["key"], &tags["toKey"]),
        (&json!("ref"), &json!("num"))
    );
    assert_eq!(relation(&p, models, "Post", "notes")["key"], "ref");
}

// The rows a relation names are not the record's own data.
#[test]
fn a_whole_record_leaves_its_relations_out() {
    let p = Project::new("whole");
    let models = "orm Post { id: orm.Id, author: Author.Id }\norm Author { id: orm.Id, posts: orm.HasMany<Post> }\n";
    assert_eq!(
        p.output(&format!("{models}echo Author->create(id: 1)"))
            .trim(),
        "id"
    );
    for (call, code) in [
        ("Author->create()", "KS_FIELD"),
        ("Post->create(id: 1)", "KS_FIELD"),
        ("Author->create(id: 1, posts: null)", "KS_ARGUMENT"),
    ] {
        assert_eq!(p.refused(&format!("{models}echo {call}")), code, "{call}");
    }
}

// The same record comes back from a library, and reaches a block's own method,
// without its relations. Any other field is still required, and reading a
// relation that is not there fails: it never gives null.
#[test]
fn a_whole_record_passes_a_library_without_its_relations() {
    let p = Project::new("back");
    let library = "export interface Relation { kind: string, by: string }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, relation?: Relation }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export interface Model { table: string }
export fn block(name: string, exposed: bool = false): Model => {table: name}
export fn field(self: Model, name: string, type: FieldType): Model => self
export fn back(self: Model, values: Self): Self => values
export fn maybe(self: Model, values: Self): Self? => values
export fn rows(self: Model): list<Self> => [{id: 6}]
export fn bad(self: Model): list<Self> => [{posts: {items: [], loaded: true}}]
export fn row(self: Model): Self => {id: 1, posts: {items: [], loaded: true}}
export fn short(self: Model): Self => {posts: {items: [], loaded: true}}
export fn wrong(self: Model): Self => {id: 1, posts: 3}
export fn empty(self: Model): Self => {id: 1, posts: null}
export fn perform(self: Model, values: Self): bool => self->handle(values)
export fn requiredHandle(self: Model, item: Self): bool => true
";
    fs::write(p.0.join("task.kscript"), library).unwrap();
    let models = "import \"./task.kscript\" as task
task Post {
    id: task.Id
    author: Author.Id
    fn handle(item: Post): bool => true
}
task Author {
    id: task.Id
    posts: task.HasMany<Post>
    fn handle(item: Author): bool => item.id == 5
}
";
    let valid = format!(
        "{models}echo Author->back(id: 1)\necho Author->maybe(id: 2)?.id\necho Author->perform(id: 5)\necho Author->row().posts.loaded\necho Author->rows()"
    );
    let expected = "{id: 1}\n2\ntrue\ntrue\n[{id: 6}]";
    assert_eq!(p.output(&valid), expected);
    let failing = [
        "Author->short()",
        "Author->bad()",
        "Author->rows()[0].posts",
        "Author->wrong()",
        "Author->empty()",
        "Author->back(id: 1).posts",
        "Author->back(id: 1).posts.items.length",
    ];
    let modes: &[&str] = if cfg!(feature = "fast-build") {
        &["--fast", "--native"]
    } else {
        &["--native"]
    };
    let exe = format!("app{}", std::env::consts::EXE_SUFFIX);
    let build = |source: &str, mode: &str| {
        let text = format!("import \"./orm.kscript\" as orm\n{source}");
        fs::write(p.0.join("main.kscript"), text).unwrap();
        // A build never replaces a file.
        let _ = fs::remove_file(p.0.join(&exe));
        let built = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&p.0)
            .args(["build", "main.kscript", "--out", &exe, mode])
            .output()
            .unwrap();
        assert!(built.status.success(), "{mode} {built:?}");
        Command::new(p.0.join(&exe)).output().unwrap()
    };
    for mode in modes {
        let ran = build(&valid, mode);
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout).trim_end(),
            expected,
            "{mode} {ran:?}"
        );
    }
    for call in failing {
        let source = format!("{models}echo {call}");
        assert_eq!(p.run("run", &source).0, Some(3), "{call}");
        assert!(!build(&source, modes[0]).status.success(), "{call}");
    }
    // Only the library's own value may lack one. Data from elsewhere, alone
    // or inside another struct, is still refused where it is checked.
    for value in [
        "let raw: any = {id: 1}\nlet a: Author = raw",
        "let raw: any = {who: {id: 1}}\nlet a: Pair = raw",
        "let raw: any = [{id: 1}]\nlet a: list<Author> = raw",
    ] {
        let source = format!("{models}struct Pair {{ who: Author }}\n{value}\necho 1");
        assert_eq!(p.run("run", &source).0, Some(3), "{value}");
    }
    assert_eq!(
        p.output(&format!(
            "{models}let a: Author = Author->back(id: 1) catch Type => throw Bad \"x\"\necho a"
        )),
        "{id: 1}"
    );
    // A literal is written out in full, as before.
    assert_eq!(
        p.refused(&format!("{models}let a: Author = {{id: 1}}")),
        "KS_FIELD"
    );
}
