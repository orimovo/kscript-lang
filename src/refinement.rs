// A rule is data only. The same code checks constants and dynamic inputs in
// both backends. Values keep the representation of their base type.
use crate::values::Val;

#[derive(Debug)]
pub struct Rule {
    pub base: &'static str,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub numbers: Vec<i64>,
    pub text: Vec<String>,
}

impl Rule {
    pub fn check(&self, input: Val, nullable: bool, choice: bool) -> Result<Val, String> {
        if (nullable && matches!(input, Val::Null)) || (choice && matches!(input, Val::Bool(false)))
        {
            return Ok(Val::Null);
        }
        let value = input.coerce(self.base)?;
        let (n, denied) = match &value {
            Val::Int(n) => (*n, self.numbers.binary_search(n).is_ok()),
            Val::Str(s) => (
                s.chars().count() as i64,
                self.text.binary_search_by(|t| t.as_str().cmp(s)).is_ok(),
            ),
            // A checked handle includes its leading @ and is ASCII.
            Val::Handle(s) => ((s.len() - 1) as i64, self.text.binary_search(s).is_ok()),
            _ => return Err("KS_TYPE".into()),
        };
        if denied || self.min.is_some_and(|min| n < min) || self.max.is_some_and(|max| n > max) {
            Err("KS_REFINEMENT".into())
        } else {
            Ok(value)
        }
    }
}
