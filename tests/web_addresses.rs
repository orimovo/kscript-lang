//! `url`: one spelling, its parts, and what changes them.
use crate::support::program::{Program, documented, rejects};

#[test]
fn an_address_has_parts() {
    Program::new(
        r#"let page: url = "HTTPS://Example.com:443/books?sort=title&tag=a&tag=b%20c&x#top"
echo page
echo page.scheme
echo page.host
echo page.port
echo page.path
echo page.fragment
echo page.origin
echo page.query->toJson()
let local: url = "http://[::1]:8080"
echo local
echo local.port
echo local.origin
echo local.fragment == ""
echo local.query.length
echo page == "https://example.com:443/books?sort=title&tag=a&tag=b%20c&x#top"
struct Link { to: url }
fn read(data: any): Link => data
echo read({to: "ws://a.test"})->toJson()
echo local->toJson()
fn text(value: string): int => value.length
echo text(local)
echo page->startsWith("https://example.com/")"#,
    )
    .prints(
        r#"https://example.com/books?sort=title&tag=a&tag=b%20c&x#top
https
example.com
443
/books
top
https://example.com
{"sort":"title","tag":["a","b c"],"x":""}
http://[::1]:8080/
8080
http://[::1]:8080
true
0
true
{"to":"ws://a.test/"}
"http://[::1]:8080/"
18
true"#,
    );
}

#[test]
fn a_part_is_changed_and_left_out() {
    Program::new(
        r#"let page: url = "https://example.com/books?sort=title#top"
echo page->with(query: {page: 2})
echo page->with(query: {sort: null})
echo page->with(query: {sort: ["a", "ü&"]})
echo page->without(query, fragment)
echo page->without(fragment)
echo page->with(query: null, fragment: "end")
echo page->with(path: "a b/../c?d")
echo page->with(path: "/x/", query: {q: "1+1=2"}, fragment: null)
echo page->join("../about")
echo page->join("/a/./b?c#d")
echo page->join("?p=1")
echo page->join("ftp://f.test/x")
let query = 1
echo page->without(query)
let loose: any = page
echo loose->join("next")"#,
    )
    .prints(
        "https://example.com/books?sort=title&page=2#top
https://example.com/books#top
https://example.com/books?sort=a&sort=%C3%BC%26#top
https://example.com/books
https://example.com/books?sort=title
https://example.com/books#end
https://example.com/c%3Fd?sort=title#top
https://example.com/x/?sort=title&q=1%2B1%3D2
https://example.com/about
https://example.com/a/b?c#d
https://example.com/books?p=1
ftp://f.test/x
https://example.com/books#top
https://example.com/next",
    );
}

#[test]
fn a_mark_that_comes_twice_and_a_space_are_part_of_the_text() {
    Program::new(
        r#"let page: url = "https://example.com/a??x=1##b"
echo page.query->keys()
echo page.fragment
echo page->with(path: "/c")
echo page->with(query: null)
echo page->with(fragment: "two words")"#,
    )
    .prints(
        "[?x]
#b
https://example.com/c??x=1##b
https://example.com/a##b
https://example.com/a??x=1#two%20words",
    );
}

#[test]
fn a_link_that_leads_nowhere_can_be_caught() {
    Program::new(
        r#"let page: url = "https://example.com/a"
for link in ["//evil.test/", "javascript:x", "https://me:pw@evil.test/", "b"] {
    echo page->join(link) catch Type => "no"
}
echo page->join("//evil.test/") catch => "no"
try { echo page->join("x y") } catch Type | Missing { echo "no" } finally { echo "end" }"#,
    )
    .prints("no\nno\nno\nhttps://example.com/b\nno\nno\nend");
}

#[test]
fn what_misleads_is_refused() {
    for text in [
        "https://me:pw@example.com",
        "https://a b.test",
        "javascript:alert(1)",
        "https://",
        "//a.test",
        "https://b\u{fc}cher.example",
        "http://2130706433",
        "https://a.test:70000",
    ] {
        let (failure, _) = Program::new(&format!(
            "let text = \"{text}\"\nfn read(to: url): url => to\necho read(text)"
        ))
        .stops("KS_URL");
        // `https://` alone is in the advice.
        assert!(
            text == "https://" || !failure.to_string().contains(text),
            "{text}"
        );
    }
    let long = "let text = \"https://a.test/\" + \"a\"->repeat(8192)\nlet to: url = text\necho to";
    Program::new(long).stops("KS_URL");
    for link in ["//evil.test/", "/\\\\evil.test", "javascript:x"] {
        Program::new(&format!(
            "let page: url = \"https://a.test/\"\necho page->join(\"{link}\")"
        ))
        .stops("KS_URL");
    }
    rejects(
        "let to: url = \"https://me:pw@example.com\"",
        "KS_URL",
        "\"https://me:pw@example.com\"",
    );
}

#[test]
fn a_wrong_change_is_refused_when_it_is_checked() {
    let page = "let page: url = \"https://a.test/\"\n";
    for (line, code, offending) in [
        ("echo page->with(host: \"b\")", "KS_LABEL", "host: \"b\""),
        ("echo page->with(\"/b\")", "KS_LABEL", "\"/b\""),
        ("echo page->with(path: 1)", "KS_TYPE", "1"),
        (
            "echo page->with(path: \"a\", path: \"b\")",
            "KS_DUPLICATE",
            "path: \"b\"",
        ),
        ("echo page->without(path)", "KS_ARGUMENT", "path"),
        ("echo page->without()", "KS_ARGUMENT", "page->without()"),
        ("echo page.user", "KS_FIELD", "user"),
    ] {
        rejects(&format!("{page}{line}"), code, offending);
    }
}

#[test]
fn the_documented_addresses_run() {
    documented("native-types.md", "## Web addresses");
    documented("native-types.md", "### A link that a visitor sent");
}
