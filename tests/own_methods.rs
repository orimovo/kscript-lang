//! A `self:` function is a method in the file that declares it.
use crate::support::program::{Program, rejects};

#[test]
fn a_function_of_the_file_is_a_method() {
    Program::new(
        r#"struct Box { size: int }
fn shout(self: string): string => self->upper()
fn double(self: int): int => self * 2
fn grow(self: Box, by: int): Box => Box(size: self.size + by)
fn last(self: list<int>): int => self.length == 0 ? 0 : self->last() ?? 0
echo "a"->shout()->shout()
echo 4->double()
echo Box(size: 1)->grow(by: 2).size
echo [7, 8]->map(fn(n: int) => n->double())"#,
    )
    .prints("A\n8\n3\n[14, 16]");
}

#[test]
fn a_built_in_name_stays_the_built_in() {
    Program::new(
        r#"struct Book { title: string }
fn upper(self: string): string => "own " + self
fn split(self: string, by: string, max: int): list<string> => [by]
fn set(self: Book, key: string, value: string): Book => self
echo "a"->upper()
echo "a,b"->split(",")
echo upper("a")
echo Book(title: "x")->toJson()"#,
    )
    .prints("A\n[a, b]\nown a\n{\"title\":\"x\"}");
}

#[test]
fn a_method_of_the_type_or_of_an_import_comes_first() {
    Program::new(
        r#"import "./books.kscript" as books
fn label(self: books.Book): string => "book " + self->label()
fn allowed(self: books.Book, who: string): bool => true
fn shout(self: string): string => "own " + self
fn shelf(self: books.Book): string => "own shelf"
let book = books.Book(title: "Dune")
echo book->label()
echo label(book)
echo book->allowed("eve")
echo "a"->shout()
echo book->shelf()"#,
    )
    .file(
        "books.kscript",
        r#"export struct Book {
    title: string
    fn label(): string => "[{this.title}]"
    fn allowed(who: string): bool => who == "ada"
}
export fn shout(self: string): string => self->upper()"#,
    )
    .prints("[Dune]\nbook [Dune]\nfalse\nA\nown shelf");
}
