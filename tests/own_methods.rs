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
fn a_built_in_name_is_two_methods() {
    rejects(
        "fn upper(self: string): string => self\necho \"a\"->upper()",
        "KS_METHOD_AMBIGUOUS",
        "\"a\"->upper()",
    );
}
