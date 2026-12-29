//! "Move X to its own file": a type of this file that stands alone and that
//! no other file imports, so nothing but this file has to change.
use super::analysis::Analysis;
use crate::{json::json, syntax};
use serde_json::Value;

impl Analysis<'_> {
    pub(super) fn move_type(&self, uri: &str, params: &Value) -> Option<Value> {
        let selection = self.requested_range(params)?;
        let symbol = self.symbols.iter().find(|s| {
            s.parent.is_none()
                && matches!(s.kind, "type" | "enum" | "interface")
                && !s.exported
                && s.selection.start <= selection.end
                && selection.start <= s.selection.end
        })?;
        let from = crate::doc::declaration_start(
            self.source,
            symbol.span.start.min(symbol.selection.start),
        );
        let end = symbol.span.end;
        let to = self.source[end..]
            .find('\n')
            .map_or(self.source.len(), |i| end + i + 1);
        let declaration = self.source.get(from..to)?;
        // A name it takes from this file would have to move with it.
        let borrows = syntax::words(declaration)
            .into_iter()
            .any(|(_, word, kind)| {
                kind == syntax::Word::Name
                    && word != symbol.name
                    && (self
                        .symbols
                        .iter()
                        .any(|s| s.parent.is_none() && s.name == word)
                        || self.listed.contains_key(word)
                        || self.imports.iter().any(|(_, _, alias)| alias == word))
            });
        if borrows || self.source.trim() == declaration.trim() {
            return None;
        }
        let mut letters = symbol.name.chars();
        let file = format!(
            "{}{}.kscript",
            letters.next()?.to_ascii_lowercase(),
            letters.as_str()
        );
        let target = format!("{}/{file}", uri.rsplit_once('/')?.0);
        let keyword = symbol.span.start.checked_sub(from)?;
        if !["struct ", "type ", "enum ", "interface ", "error "]
            .iter()
            .any(|k| declaration[keyword..].starts_with(k))
        {
            return None;
        }
        let new = format!(
            "{}export {}",
            &declaration[..keyword],
            &declaration[keyword..]
        );
        let (at, import) = self.import_edit(&format!("./{file}"), &symbol.name);
        let edit = |span: std::ops::Range<usize>, text: &str| json!({"range":self.range(&span),"newText":text});
        // The new import can belong where the declaration was.
        let here = if from <= at.start && at.start <= to {
            vec![edit(from..to, &import)]
        } else {
            vec![edit(from..to, ""), edit(at, &import)]
        };
        let at_start = json!({"start":{"line":0,"character":0},"end":{"line":0,"character":0}});
        Some(json!({
            "name":symbol.name,"kind":"refactor.move","range":self.range(&symbol.selection),"newText":"",
            "title":format!("Move {} to {file}", symbol.name),
            "edit":{"documentChanges":[
                {"kind":"create","uri":target},
                {"textDocument":{"uri":target,"version":null},
                    "edits":[{"range":at_start,"newText":new}]},
                {"textDocument":{"uri":uri,"version":self.doc.version},"edits":here}
            ]}
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Document;
    use super::*;

    #[test]
    fn a_type_that_stands_alone_moves_with_its_documentation() {
        let source = "/// A point.\nstruct Point { x: int }\nlet p = Point(x: 1)\necho p.x\n";
        let document = Document::new(1, source.to_owned(), false);
        let a = Analysis::analyze(&document, None);
        let at = json!({"line":1,"character":8});
        let params = json!({"range":{"start":at,"end":at}});
        let action = a.move_type("file:///p/main.kscript", &params).unwrap();
        let changes = &action["edit"]["documentChanges"];
        assert_eq!(changes[0]["uri"], "file:///p/point.kscript");
        assert_eq!(
            changes[1]["edits"][0]["newText"],
            "/// A point.\nexport struct Point { x: int }\n"
        );
        assert_eq!(
            changes[2]["edits"][0]["newText"], "import \"./point.kscript\" { Point }\n\n",
            "{changes}"
        );
    }

    #[test]
    fn attributes_and_the_documentation_above_them_move_with_a_type() {
        let declaration = "/// A point.\n@deprecated(\"use Dot\")\n@see(Point) @experimental\nstruct Point { x: int }\n";
        let source = format!("let n = @joan\n{declaration}let p = Point(x: 1)\necho p.x\n");
        let document = Document::new(1, source, false);
        let a = Analysis::analyze(&document, None);
        let at = json!({"line":4,"character":8});
        let params = json!({"range":{"start":at,"end":at}});
        let action = a.move_type("file:///p/main.kscript", &params).unwrap();
        assert_eq!(
            action["edit"]["documentChanges"][1]["edits"][0]["newText"],
            declaration.replace("struct Point", "export struct Point")
        );
    }

    #[test]
    fn every_kind_of_declaration_keeps_its_keyword_after_export() {
        for (declaration, name) in [
            ("enum Colour { Red }\n", "Colour"),
            ("error Lost(status: 404) { id: int }\n", "Lost"),
            ("type Slug with [string] { max: 9 }\n", "Slug"),
            (
                "// about\n@experimental type Id with [int] { min: 1 }\n",
                "Id",
            ),
        ] {
            let source = format!("{declaration}echo 1\n");
            let document = Document::new(1, source, false);
            let a = Analysis::analyze(&document, None);
            let line = declaration.lines().count() - 1;
            let col = declaration.lines().last().unwrap().find(name).unwrap();
            let at = json!({"line":line,"character":col});
            let params = json!({"range":{"start":at,"end":at}});
            let action = a
                .move_type("file:///p/main.kscript", &params)
                .expect(declaration);
            let moved = action["edit"]["documentChanges"][1]["edits"][0]["newText"]
                .as_str()
                .unwrap();
            assert!(moved.contains("export "), "{moved}");
            assert_eq!(moved.replace("export ", ""), declaration);
        }
    }
}
