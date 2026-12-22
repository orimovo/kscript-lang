//! Plan step 19: `target: Post.Id | Video.Id`, the ID of one of several
//! models. The value says which, so `match` narrows it to that model's ID.
#![cfg(feature = "host")]
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

const ORM: &str = r#"
export interface Relation { kind: string, by: string, target?: string, to?: string, key?: string, toKey?: string, model?: Model, through?: Model }
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, unique?: bool, relation?: Relation, targets?: list<string> }
export type Id with [int] { min: 1 }
export struct HasMany<T> { items: list<T>, loaded: bool = false }
export struct ManyToMany<T> { items: list<T>, loaded: bool = false }
export interface Model { columns: map, relations: map }
export fn block(name: string, exposed: bool = false): Model => {columns: {}, relations: {}}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.relation != null => return self->set("relations", self.relations->set(name, type.relation))
    return self->set("columns", self.columns->set(name, type))
}
export fn where(self: Model, values: Self): map => values
"#;

const MODELS: &str = "orm Post { id: orm.Id, comments: orm.HasMany<Comment> }\n\
                      orm Video { id: orm.Id }\n\
                      orm Comment { id: orm.Id, target: Post.Id | Video.Id }\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("ks-targets-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        let project = Self(root);
        project.write("orm.kscript", ORM);
        project
    }
    fn write(&self, file: &str, text: &str) {
        fs::write(self.0.join(file), text).unwrap();
    }
    fn invoke(&self, args: &[&str]) -> (Option<i32>, Value) {
        let output = Command::new(env!("CARGO_BIN_EXE_kscript"))
            .current_dir(&self.0)
            .env_remove("KSCRIPT_ENV")
            .args(args)
            .output()
            .unwrap();
        let data = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
        (output.status.code(), data)
    }
    fn run(&self, action: &str, source: &str) -> (Option<i32>, Value) {
        let text = format!("import \"./orm.kscript\" as orm\n{source}");
        self.write("main.kscript", &text);
        self.invoke(&[action, "main.kscript"])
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

#[test]
fn a_match_narrows_to_the_id_of_one_model() {
    let p = Project::new("match");
    let source = format!(
        "{MODELS}fn post(id: Post.Id): string => \"p{{id}}\"\n\
         fn video(id: Video.Id): string => \"v{{id}}\"\n\
         fn show(t: Comment.target): string => match t {{ Post.Id => post(t.id)  Video.Id => video(t.id) }}\n\
         let c: Comment = {{id: 1, target: {{type: \"video\", id: 3}}}}\n\
         echo show(c.target)\necho show({{type: \"post\", id: 4}})\n\
         let read: Comment = '{{\"id\":2,\"target\":{{\"type\":\"post\",\"id\":9}}}}'->parseJson()\n\
         echo show(read.target)\necho c->toJson()"
    );
    let expected = "v3\np4\np9\n{\"id\":1,\"target\":{\"id\":3,\"type\":\"video\"}}";
    assert_eq!(p.output(&source), expected);
    let exe = format!("targets{}", std::env::consts::EXE_SUFFIX);
    let mode = if cfg!(feature = "fast-build") {
        "--fast"
    } else {
        "--native"
    };
    let (status, data) = p.invoke(&["build", "main.kscript", "--out", &exe, mode]);
    assert_eq!(status, Some(0), "{data}");
    let output = Command::new(p.0.join(&exe)).output().unwrap();
    assert_eq!(output.stdout, format!("{expected}\n").as_bytes());
}

#[test]
fn the_id_of_another_model_is_refused() {
    let p = Project::new("mixed");
    let value = "let c: Comment = {id: 1, target: {type: \"video\", id: 3}}\nlet t = c.target\n\
                 fn post(id: Post.Id): int => id\n";
    for (source, code) in [
        // The ID does not say its model.
        ("let d: Comment = {id: 1, target: 3}", "KS_TYPE"),
        (
            "let v: Video.Id = 3\nlet d: Comment = {id: 1, target: v}",
            "KS_TYPE",
        ),
        // Another model than `type` names, also in a query.
        (
            "let v: Video.Id = 3\nlet d: Comment = {id: 1, target: {type: \"post\", id: v}}",
            "KS_TYPE",
        ),
        (
            "let v: Video.Id = 3\necho Comment->where(target: {type: \"post\", id: v})",
            "KS_TYPE",
        ),
        // A `type` the compiler reads through, or cannot read at all.
        (
            "const KIND = \"post\"\nlet v: Video.Id = 3\nlet d: Comment = {id: 1, target: {type: KIND, id: v}}",
            "KS_TYPE",
        ),
        (
            "let kind = \"post\"\nlet d: Comment = {id: 1, target: {type: kind, id: 3}}",
            "KS_CONST",
        ),
        (
            "let d: Comment = {id: 1, target: {type: \"{\"post\"}\", id: 3}}",
            "KS_CONST",
        ),
        // A model the field cannot hold.
        (
            "let d: Comment = {id: 1, target: {type: \"comment\", id: 3}}",
            "KS_TYPE",
        ),
        (
            "echo match t { Post.Id => 1  Comment.Id => 2  any => 3 }",
            "KS_TYPE",
        ),
        ("echo match t { Post.Id => 1 }", "KS_MATCH"),
        (
            "echo match t { Post.Id => 1  Post.Id => 2  any => 3 }",
            "KS_UNREACHABLE",
        ),
        (
            "echo match t { Video.Id => post(t.id)  any => 0 }",
            "KS_TYPE",
        ),
        // Before a match nobody knows whose ID it is.
        ("echo post(t.id)", "KS_FIELD"),
    ] {
        assert_eq!(
            p.refused(&format!("{MODELS}{value}{source}")),
            code,
            "{source}"
        );
    }
    // Data is checked when it arrives: the model, then its ID's own rule.
    for text in [
        "{\"type\":\"user\",\"id\":1}",
        "{\"type\":\"post\",\"id\":0}",
        "{\"id\":1}",
        "3",
    ] {
        let source = format!(
            "{MODELS}fn read(text: string): string {{\n\
             let t: Comment.target = text->parseJson() catch Type => return \"no\"\n return \"yes\"\n}}\n\
             echo read('{text}')"
        );
        assert_eq!(p.output(&source), "no", "{text}");
    }
}

#[test]
fn a_catch_does_not_hide_whose_id_a_literal_holds() {
    let p = Project::new("caught");
    let models = "orm Post { id: orm.Id }\norm Video { id: orm.Id }\n\
                  orm Note { id: orm.Id, on: Post.Id | Video.Id }\norm Pin { id: orm.Id, post: Post.Id }\n\
                  struct Board { first: Pin, rest: list<Pin> }\n\
                  fn note(on: Note.on): any => on\nfn pin(p: Pin): any => p\n";
    let bound = |kind: &str, value: &str, filter: &str| {
        format!(
            "{models}fn f(kind: string, v: Video.Id): string {{\n\
             let t: {kind} = {value} catch {filter} => return \"caught\"\n return t->toJson()\n}}\necho f(\"post\", 3)"
        )
    };
    for (kind, value) in [
        ("Note.on", "{type: \"post\", id: v}"),
        ("Note.on?", "{type: \"post\", id: v}"),
        ("Pin", "{id: 1, post: v}"),
        ("Note", "{id: 1, on: {type: \"post\", id: v}}"),
        ("Board", "{first: {id: 1, post: v}, rest: []}"),
        (
            "Board",
            "{first: {id: 1, post: 1}, rest: [{id: 1, post: v}]}",
        ),
        ("list<Post.Id>", "[v]"),
        ("list<Note.on>", "[{type: \"post\", id: v}]"),
    ] {
        // Whatever the handler admits.
        for filter in ["Type", "", "Other"] {
            let source = bound(kind, value, filter);
            assert_eq!(p.refused(&source), "KS_TYPE", "{kind} {value} {filter}");
        }
    }
    let unread = bound("Note.on", "{type: kind, id: v}", "Type");
    assert_eq!(p.refused(&unread), "KS_CONST");
    // A catch inside the literal keeps the field's type too.
    for (kind, value) in [
        (
            "Note",
            "({id: 1, on: ({type: \"post\", id: v} catch Type => {type: \"post\", id: 1})})",
        ),
        ("Pin", "({id: 1, post: (v catch Type => 1)})"),
    ] {
        let source = bound(kind, value, "Type");
        assert_eq!(p.refused(&source), "KS_TYPE", "{kind} {value}");
    }
    // Outside a binding as well, and in what a catch falls back to.
    for body in [
        "return note({type: \"post\", id: v} catch Type => {type: \"post\", id: 1})",
        "return pin({id: 1, post: 1} catch Type => {id: 1, post: v})",
        "var t: Pin = {id: 1, post: 1}\n t = {id: 1, post: v} catch Type => {id: 1, post: 1}\n return t",
    ] {
        let source = format!("{models}fn f(v: Video.Id): any {{\n {body}\n}}\necho f(3)");
        assert_eq!(p.refused(&source), "KS_TYPE", "{body}");
    }
    // The right model's ID is kept, and a value that breaks a rule is still caught.
    for (kind, value, expected) in [
        (
            "Note.on",
            "{type: \"video\", id: v}",
            "{\"id\":3,\"type\":\"video\"}",
        ),
        ("Note.on", "{type: \"post\", id: 0}", "caught"),
        ("Pin", "{id: 0, post: 1}", "caught"),
        ("Pin", "{id: \"x\", post: 1}", "caught"),
        ("list<Post.Id>", "[1, 0]", "caught"),
    ] {
        let source = bound(kind, value, "Type");
        assert_eq!(p.output(&source), expected, "{kind} {value}");
    }
}

#[test]
fn the_library_learns_the_models_and_a_relation_says_which_it_matches() {
    let p = Project::new("described");
    let out = p.output(&format!(
        "{MODELS}echo Comment.columns->toJson()\necho Post.relations->toJson()"
    ));
    let mut lines = out
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap());
    let columns = lines.next().unwrap();
    // Stored by the type of the IDs, beside the model's name.
    assert_eq!(columns["target"]["name"], "int");
    assert_eq!(columns["target"]["targets"], json!(["post", "video"]));
    assert_eq!(columns["id"].get("targets"), None);
    let comments = &lines.next().unwrap()["comments"];
    assert_eq!(
        (&comments["by"], &comments["target"]),
        (&json!("target"), &json!("post"))
    );
    // A field of one model's ID needs no such word.
    let plain = "orm Post { id: orm.Id, notes: orm.HasMany<Note> }\norm Note { id: orm.Id, post: Post.Id }\n\
                 echo Post.relations->toJson()";
    let notes: Value = serde_json::from_str(&p.output(plain)).unwrap();
    assert_eq!(notes["notes"].get("target"), None);
    // Two fields hold a post, so the relation names one.
    let two = "orm Post { id: orm.Id, notes: orm.HasMany<Note>OPTION }\norm Video { id: orm.Id }\n\
               orm Note { id: orm.Id, about: Post.Id | Video.Id, on: Post.Id }\necho Post.relations->toJson()";
    assert_eq!(p.refused(&two.replace("OPTION", "")), "KS_RELATION");
    let named: Value =
        serde_json::from_str(&p.output(&two.replace("OPTION", "(by: .about)"))).unwrap();
    assert_eq!(named["notes"]["target"], "post");
}

#[test]
fn a_library_must_ask_for_such_a_field() {
    let p = Project::new("asks");
    // Without either word it could store or read the wrong model's rows.
    for (word, without) in [
        (", targets?: list<string>", ""),
        ("by: string, target?: string", "by: string"),
    ] {
        p.write("orm.kscript", &ORM.replace(word, without));
        assert_eq!(p.refused(MODELS), "KS_RELATION", "{word}");
    }
}

#[test]
fn only_ids_of_models_of_one_library_are_joined() {
    let p = Project::new("parts");
    p.write("other.kscript", ORM);
    p.write(
        "models.kscript",
        "import \"./orm.kscript\" as orm\nexport orm Post { id: orm.Id }\n",
    );
    let models = "orm Post { id: orm.Id }\norm Video { id: orm.Id }\n";
    for (source, code) in [
        ("orm Note { id: orm.Id, on: Post.Id | int }", "KS_TYPE"),
        ("orm Note { id: orm.Id, on: Post.Id | orm.Id }", "KS_TYPE"),
        (
            "orm Note { id: orm.Id, on: Post.Id | Missing.Id }",
            "KS_TYPE",
        ),
        (
            "orm Note { id: orm.Id, on: Post.Id | Video.Id? }",
            "KS_TYPE",
        ),
        (
            "orm Note { id: orm.Id, on: Post.Id | Post.Id }",
            "KS_DUPLICATE",
        ),
        // The value could not say which file's Post it means.
        (
            "import \"./models.kscript\" as models\norm Note { id: orm.Id, on: Post.Id | models.Post.Id }",
            "KS_DUPLICATE",
        ),
        (
            "import \"./other.kscript\" as other\nother Far { id: other.Id }\norm Note { id: orm.Id, on: Post.Id | Far.Id }",
            "KS_RELATION",
        ),
        (
            "orm Note { id: orm.Id, on: Post.Id | Video.Id = 3 }",
            "KS_TYPE",
        ),
        // Another model's field type opens no way to a null or a list.
        (
            "orm Note { id: orm.Id, on: Post.Id | Video.Id }\norm Copy { id: orm.Id, on: Note.on? }",
            "KS_RELATION",
        ),
        (
            "orm Note { id: orm.Id, on: Post.Id | Video.Id }\norm Copy { id: orm.Id, on: list<Note.on> }",
            "KS_RELATION",
        ),
        // Both would be stored as `http_log`.
        (
            "orm HTTPLog { id: orm.Id }\norm HttpLog { id: orm.Id }\norm Note { id: orm.Id, on: HTTPLog.Id | HttpLog.Id }",
            "KS_DUPLICATE",
        ),
        // A link model holds one model on each side.
        (
            "orm Tag { id: orm.Id, posts: orm.ManyToMany<Post>(through: Pair) }\norm Pair { id: orm.Id, tag: Tag.Id, post: Post.Id | Video.Id }",
            "KS_RELATION",
        ),
    ] {
        assert_eq!(p.refused(&format!("{models}{source}")), code, "{source}");
    }
    // Only a model's field can hold one of several IDs.
    for source in [
        "struct Loose { on: Post.Id | Video.Id }",
        "fn show(on: Post.Id | Video.Id) { echo on }",
    ] {
        assert_eq!(
            p.refused(&format!("{models}{source}")),
            "KS_TYPE",
            "{source}"
        );
    }
}

#[test]
fn an_importing_file_matches_by_the_names_it_uses() {
    let p = Project::new("imported");
    let exported = MODELS.replace("orm Post", "export orm Post");
    let exported = exported.replace("orm Video", "export orm Video");
    let exported = exported.replace("orm Comment", "export orm Comment");
    p.write(
        "models.kscript",
        &format!("import \"./orm.kscript\" as orm\n{exported}"),
    );
    let source = "import \"./models.kscript\" as models\n\
                  let c: models.Comment = {id: 1, target: {type: \"post\", id: 3}}\nlet t = c.target\n\
                  echo match t { models.Post.Id => \"p{t.id}\"  models.Video.Id => \"v\" }";
    assert_eq!(p.output(source), "p3");
    let listed = "import \"./models.kscript\" as models { Post, Video, Comment }\n\
                  let c: Comment = {id: 1, target: {type: \"video\", id: 3}}\nlet t = c.target\n\
                  echo match t { Post.Id => \"p\"  Video.Id => \"v{t.id}\" }";
    assert_eq!(p.output(listed), "v3");
}

#[test]
fn a_comment_can_answer_a_comment() {
    let p = Project::new("self");
    let source = "orm Post { id: orm.Id, answers: orm.HasMany<Comment> }\n\
                  orm Comment { id: orm.Id, on: Post.Id | Comment.Id, answers: orm.HasMany<Comment> }\n\
                  echo Comment.relations->toJson()";
    let relations: Value = serde_json::from_str(&p.output(source)).unwrap();
    assert_eq!(relations["answers"]["by"], "on");
    assert_eq!(relations["answers"]["target"], "comment");
}

#[test]
fn the_editor_offers_the_ids_and_the_fields_behind_them() {
    let p = Project::new("editor");
    let exported = MODELS.replace("\norm ", "\nexport orm ");
    p.write(
        "models.kscript",
        &format!("import \"./orm.kscript\" as orm\nexport {exported}"),
    );
    let own = format!("{MODELS}fn show(t: Comment.target): string => match t {{\n");
    let far = "import \"./models.kscript\" as models\n\
               fn show(t: models.Comment.target): string => match t {\n";
    for (source, expected) in [
        (format!("{own}    "), json!(["Post.Id", "Video.Id"])),
        (
            format!("{own}    Post.Id => \"p\"\n    "),
            json!(["Video.Id"]),
        ),
        // Another match does not hide an arm of this one.
        (
            own.replace(
                "fn show",
                "fn first(t: Comment.target): string => match t { Post.Id => \"p\"  any => \"\" }\nfn show",
            ) + "    ",
            json!(["Post.Id", "Video.Id"]),
        ),
        (
            format!("{far}    models.Post.Id => \"p\"\n    "),
            json!(["models.Video.Id"]),
        ),
        (format!("{own}    Post.Id => t."), json!(["type", "id"])),
        (format!("{far}    models.Post.Id => t."), json!(["type", "id"])),
    ] {
        let text = format!("import \"./orm.kscript\" as orm\n{source}");
        p.write("main.kscript", &text);
        let (status, data) = p.invoke(&["complete", "main.kscript", &text.len().to_string()]);
        assert_eq!(status, Some(0), "{data}");
        assert_eq!(data["result"]["items"], expected, "{source}");
    }
    let (_, data) = p.run("check", &format!("{own}    Post.Id => \"p\"\n}}"));
    assert_eq!(data["diagnostics"][0]["arms"], json!(["Video.Id"]));
}
