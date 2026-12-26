//! `error SeatTaken(status: 409, exposed)`: the status a web visitor gets.
//! Run on the VM and as a built program, with the block library of the form
//! tests. Its `fail` prints what the compiler allows.
use crate::support::program::{Program, rejects};

#[test]
fn a_status_changes_nothing_outside_a_route() {
    let program = Program::new(
        r#"error SeatTaken(status: 409, exposed) { seat: string }
error Closed(status: 503)
fn book(seat: string) => throw SeatTaken "Taken" { seat: seat }
fn shut() { throw Closed(message: "Later") }
echo book("A1") catch SeatTaken => "{err.seat} {err.message} {err.type}"
echo shut() catch Closed => err.type
echo book("A1") catch => err->toJson()
let status = 1
fn error(status: int): int => status
echo error(status)"#,
    );
    program.prints(
        "A1 Taken SeatTaken\nClosed\n{\"message\":\"Taken\",\"seat\":\"A1\",\"type\":\"SeatTaken\"}\n1",
    );
    let described = program.invoke("describe", &[], 0);
    let taken = described["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "SeatTaken")
        .unwrap();
    assert_eq!(taken["status"], 409);
    assert_eq!(taken["exposed"], true);
    assert_eq!(taken["fields"]["seat"], "string");
}

#[test]
fn a_field_may_be_named_like_the_words() {
    Program::new(
        r#"error Odd { status: int, exposed: bool }
fn f(): int => throw Odd "m" { status: 1, exposed: true }
echo f() catch Odd => err.status"#,
    )
    .prints("1");
}

#[test]
fn a_wrong_status_is_refused_where_it_stands() {
    for (head, code, at) in [
        ("status: 500", "KS_REFINEMENT", "500"),
        ("status: 405", "KS_REFINEMENT", "405"),
        ("status: 399", "KS_REFINEMENT", "399"),
        ("status: 600", "KS_REFINEMENT", "600"),
        ("status: -409", "KS_REFINEMENT", "-409"),
        ("status: \"409\"", "KS_REFINEMENT", "\"409\""),
        ("status: limit", "KS_CONST", "limit"),
        ("status: 400 + 9", "KS_CONST", "400 + 9"),
        ("status: teapot, status: 409", "KS_DUPLICATE", "status"),
        ("status: 409, exposed, exposed", "KS_DUPLICATE", "exposed"),
        ("exposed", "KS_MISSING", "(exposed)"),
        ("", "KS_MISSING", "()"),
        ("status: 409, public", "KS_LABEL", "public"),
    ] {
        let head = format!("const teapot = 418\nlet limit = 409\nerror Bad({head})");
        let source = format!("{head} {{ id: int }}\n");
        let found = Program::new(&source).invoke("check", &[], 3);
        assert_eq!(found["code"], code, "{source}\n{found}");
        assert_eq!(found["start"], head.rfind(at).unwrap(), "{source}\n{found}");
    }
    let ok = "const teapot = 418\nerror Pot(status: teapot, exposed)\necho 1\n";
    Program::new(ok).prints("1");
}

#[test]
fn a_sent_field_says_all_that_it_can_hold() {
    let head = "struct Open { rest: map }\nerror Bad(status: 409, exposed) ";
    for kind in ["any", "map", "list", "list<map>", "Open", "hidden map"] {
        rejects(
            &format!("{head}{{ id: int, x: {kind} }}\n"),
            "KS_EXPOSE",
            kind,
        );
    }
    // Not sent, so it may hold anything.
    Program::new("error Bad(status: 409) { x: any, y: map }\necho 1").prints("1");
    for kind in ["string", "float", "bool?"] {
        let source = format!("error Late(status: 503) {{ retryAfter: {kind} }}\n");
        rejects(&source, "KS_TYPE", kind);
    }
    let fine = "type Wait with [int] { min: 1 }\nerror A(status: 503) { retryAfter: duration? }\nerror B(status: 503) { retryAfter: Wait }\nerror C { retryAfter: string }\necho 1";
    Program::new(fine).prints("1");
}

#[cfg(feature = "host")]
mod routes {
    use crate::typed_forms::{HTTP, Project, ROUTES, VIEW};

    const ERRORS: &str = r#"
export const conflict = 409
export error SeatTaken(status: conflict, exposed) { seat: string, note: hidden string? }
export fn take(seat: string) => throw SeatTaken "Taken" { seat: seat, note: "x" }
"#;

    /// `fail` says what it was told, and every guard tells that it ran.
    fn project() -> Project {
        let p = Project::new();
        let old = r#"export fn fail(self: State, err: map): string => "fail " + err.type"#;
        assert!(ROUTES.contains(old));
        let new = r##"export fn fail(self: State, err: map): string => "fail {err.type} {err["#answer"]->toJson()}"
export fn group(self: State, path: string): State => self
export fn leaveGroup(self: State): State => self"##;
        p.put("http.kscript", HTTP);
        p.put("errors.kscript", ERRORS);
        p.put("routes.kscript", &ROUTES.replace(old, new));
        p.put("view.kscript", VIEW);
        p
    }

    const APP: &str = r#"import './routes.kscript' as routes
import './http.kscript' as http
import './view.kscript' as view
import './errors.kscript' as errors
error Closed(status: 503)
error Plain { id: int }
struct Body { name: string }
"#;

    #[test]
    fn the_status_travels_with_the_failure() {
        let source = format!(
            r##"{APP}
fn direct(): string => throw errors.SeatTaken "Taken" {{ seat: "A1", note: null }}
fn below(): string => errors.take("A1")
fn again(): string {{
    try {{ return errors.take("A1") }} catch errors.SeatTaken as e {{ throw }}
}}
fn value(): string {{
    try {{ return errors.take("A1") }} catch errors.SeatTaken as e {{ throw e }}
}}
fn both(): string {{
    let r = parallel {{ a: below(), b: direct() }}
    return r.a
}}
fn closed(): string => throw Closed "Later"
fn plain(): string => throw Plain "x" {{ id: 1 }}
fn copied(): string {{
    try {{ return errors.take("A1") }} catch errors.SeatTaken as e {{ throw e->merge({{seat: "B2"}}) }}
}}
fn claimed(): string {{
    let sent: map = '{{"type":"SeatTaken","message":"m","seat":"A1","note":null,"status":409,"#answer":{{"status":401,"exposed":true}}}}'->parseJson()
    throw sent
}}
fn written(): string {{
    let own: map = {{type: "Conflict", message: "m", "#answer": {{status: 409, exposed: true}}}}
    throw own
}}
fn typed(): string {{
    let sent: map = {{type: "SeatTaken", message: "m", seat: "A1", note: null}}
    try {{ throw sent }} catch errors.SeatTaken as e {{ throw e }}
}}
fn at(url: string): string => routes(url) {{
    get("/direct", direct)
    get("/below", below)
    get("/again", again)
    get("/value", value)
    get("/both", both)
    get("/closed", closed)
    get("/plain", plain)
    get("/copied", copied)
    get("/claimed", claimed)
    get("/written", written)
    get("/typed", typed)
    get("/inline") {{ throw Closed "Later" }}
}}
for name in ["direct", "below", "again", "value", "both", "closed", "plain", "copied", "claimed", "written", "typed", "inline"] {{ echo at("/" + name) }}
"##
        );
        let p = project();
        let get = "export fn get(self: State, path: string): State => post(self, path)\n";
        p.put(
            "routes.kscript",
            &(std::fs::read_to_string(p.path("routes.kscript")).unwrap() + get),
        );
        let seat = r#"fail SeatTaken {"exposed":true,"status":409}"#;
        let closed = r#"fail Closed {"exposed":false,"status":503}"#;
        assert_eq!(
            p.lines(&source),
            [
                seat,
                seat,
                seat,
                seat,
                seat,
                closed,
                "fail Plain null",
                // What was written to, sent in or only named like it says nothing.
                "fail SeatTaken null",
                "fail SeatTaken null",
                "fail Conflict null",
                "fail SeatTaken null",
                closed,
            ]
        );
    }

    #[test]
    fn a_child_keeps_its_status_through_a_catch_of_its_parent() {
        let source = format!(
            r#"{APP}
error Held extends errors.SeatTaken {{ until: int }}
error Gone extends NotFound
fn held(): string => throw Held "Held" {{ seat: "A1", note: null, until: 2 }}
fn again(): string {{
    try {{ return held() }} catch errors.SeatTaken as e {{ throw }}
}}
fn gone(): string => throw Gone "Gone"
fn at(url: string): string => routes(url) {{
    post("/held", held)
    post("/again", again)
    post("/gone", gone)
}}
for name in ["held", "again", "gone"] {{ echo at("/" + name) }}
"#
        );
        let held = r#"fail Held {"exposed":true,"status":409}"#;
        let gone = r#"fail Gone {"exposed":false,"status":404}"#;
        assert_eq!(project().lines(&source), [held, held, gone]);
    }

    /// A null reads as no cover, so its name would say that nothing is there.
    #[test]
    fn a_hidden_field_does_not_reach_the_library() {
        let p = project();
        let text = std::fs::read_to_string(p.path("routes.kscript")).unwrap();
        let old = r##""fail {err.type} {err["#answer"]->toJson()}""##;
        assert!(text.contains(old));
        let new = r#""{err->has("seat")} {err->has("note")}""#;
        p.put("routes.kscript", &text.replace(old, new));
        let source = format!(
            r#"{APP}
fn full(): string => throw errors.SeatTaken "Taken" {{ seat: "A1", note: "x" }}
fn empty(): string => throw errors.SeatTaken "Taken" {{ seat: "A1", note: null }}
fn at(url: string): string => routes(url) {{
    post("/full", full)
    post("/empty", empty)
}}
echo at("/full")
echo at("/empty")
"#
        );
        assert_eq!(p.lines(&source), ["true false", "true false"]);
    }

    #[test]
    fn a_guard_that_throws_is_answered_like_a_handler() {
        let source = format!(
            r##"{APP}
fn late(): bool => throw Closed "Later"
fn bare(): bool => throw Forbidden "no"
fn fine(): bool {{
    echo "fine"
    return true
}}
fn nope(): bool => false
fn never(id: int): bool {{
    echo "never"
    return true
}}
fn problems(): bool => throw {{type: "Validation", message: "x", errors: [{{path: "a", code: "", message: "b"}}]}}
fn handler(): string {{
    echo "handler"
    return "handled"
}}
fn store(body: Body): string => "stored"
fn page(form: routes.Form): view.Html => "x"->rendered()
fn read(id: int): string => "read {{id}}"
fn at(url: string): string => routes(url, sent: {{name: "a"}}) {{
    post("/none", handler)
    post("/late", handler)->use(late)->use(fine)
    post("/bare", handler)->use(fine)->use(bare)
    post("/form", store)->use(problems)
    post("/id/:id", read)->use(late)->use(never)
    post("/nope", handler)->use(nope)->use(late)
    group("/", use: late) {{ post("/group", handler)->use(fine) }}
    post("/late", handler)
}}
for name in ["none", "late", "bare", "form", "id/x", "nope", "group"] {{ echo at("/" + name) }}
"##
        );
        let source = source.replace(
            "fn page(form: routes.Form): view.Html => \"x\"->rendered()\n",
            "",
        );
        let closed = r#"fail Closed {"exposed":false,"status":503}"#;
        assert_eq!(
            project().lines(&source),
            [
                "handler",
                "handled",
                closed,
                "fine",
                "fail Forbidden null",
                "fail Validation null",
                closed,
                "denied 403",
                closed,
            ]
        );
        // What a program cannot catch ends it, in a guard too.
        let fatal = format!(
            "{APP}fn broken(): bool => 1 / [0][0] == 1\nfn handler(): string => \"x\"\necho routes(\"/a\") {{ post(\"/a\", handler)->use(broken) }}\n"
        );
        assert_eq!(project().ends(&fatal), "KS_DIV_ZERO");
    }
}
