//! What each built-in method is for, what it takes and one example that runs.
//! One table for the editor's hover, completion and signature help. Columns:
//! name (or `receiver.name`), argument count, argument names, description,
//! example and what the example prints. `tests/method_docs.rs` runs them all.

const TABLE: &str = include_str!("method_docs.tsv");

pub struct Doc {
    pub parameters: Vec<&'static str>,
    pub description: &'static str,
    pub example: &'static str,
    pub prints: &'static str,
}

/// The entry for a method of `receiver` with `count` arguments.
pub fn lookup(receiver: &str, name: &str, count: usize) -> Option<Doc> {
    let own = format!("{receiver}.{name}");
    let row = |wanted: &str| {
        TABLE.lines().find_map(|line| {
            let mut cells = line.split('\t');
            (cells.next()? == wanted && cells.next()?.parse() == Ok(count)).then_some(())?;
            let parameters = cells.next()?.split(',').filter(|p| !p.is_empty());
            Some(Doc {
                parameters: parameters.collect(),
                description: cells.next()?,
                example: cells.next()?,
                prints: cells.next()?,
            })
        })
    };
    row(&own).or_else(|| row(name))
}
