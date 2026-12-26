//! The check of a stored value that the compiler gives a model library. A
//! library cannot know what a list of records or enums holds, so a field
//! whose type says more than its column carries the check itself.
use crate::model_records::Project;

const LIB: &str = r#"
export interface FieldType { name: string, nullable: bool, refinement: string?, default: any, fits?: fn(any): bool }
export interface Model { table: string, fits: map }
export fn block(name: string): Model => {table: name, fits: {}}
export fn field(self: Model, name: string, type: FieldType): Model {
    if type.fits == null => return self
    return {table: self.table, fits: self.fits->set(name, type.fits)}
}
export fn takes(self: Model, name: string, value: any): bool {
    if not self.fits->has(name) { return true }
    return self.fits[name](value)
}
export fn checked(self: Model): string => self.fits->keys()->sortBy(fn(k) => k)->join(" ")
"#;

// A record needs every field, as a read of a whole row does, and a key that
// it does not have is dropped.
#[test]
fn a_field_that_says_more_than_its_column_carries_its_check() {
    let p = Project::new();
    p.put("orm.kscript", LIB);
    p.parity(
        r#"type Rating with [int] { min: 1 }
type Name with [string] { min: 2 }
enum Color { red, blue }
struct Sticker { text: string, size: int = 1, note: hidden string? = null }
orm Bag {
    stickers: list<Sticker>,
    shades: hidden list<Color>?,
    marks: list<Rating>,
    shade: Color?,
    pin: Sticker?,
    name: Name,
    plain: int,
    words: list<string>,
}
echo Bag->checked()
echo [[{text: "a", size: 1, note: null}], [], [7], [{size: 2}], "a", [{text: "a"}]]->map(fn(value) => Bag->takes("stickers", value) ? "y" : "n")->join("")
echo [["red", "blue"], ["green"], [1]]->map(fn(value) => Bag->takes("shades", value) ? "y" : "n")->join("")
echo [[1, 2], [0], ["1"], 1]->map(fn(value) => Bag->takes("marks", value) ? "y" : "n")->join("")
echo ["red", "green", 1]->map(fn(value) => Bag->takes("shade", value) ? "y" : "n")->join("")
echo [{text: "a", size: 1, note: null, more: 2}, {text: "a", size: "x", note: null}, "a"]->map(fn(value) => Bag->takes("pin", value) ? "y" : "n")->join("")
echo ["ab", "a", 4]->map(fn(value) => Bag->takes("name", value) ? "y" : "n")->join("")
echo ["x"]->map(fn(value) => Bag->takes("plain", value) ? "y" : "n")->join("")"#,
        &[
            "marks name pin shade shades stickers",
            "yynnnn",
            "ynn",
            "ynnn",
            "ynn",
            "ynn",
            "ynn",
            "y",
        ],
    );
}
