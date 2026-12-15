// Semantic versions keep the original spelling for display. Compare their
// components, so metadata never affects precedence or loose equality.
use std::cmp::Ordering;

#[derive(Debug, PartialEq)]
pub struct Version {
    pub parts: [i64; 3],
    pub text: String,
    pub pre: String,
}

const INVALID: &str = "KS_SEMVER";

fn number(part: &str) -> Result<i64, &'static str> {
    if part.len() > 1 && part.starts_with('0') || !part.bytes().all(|c| c.is_ascii_digit()) {
        return Err(INVALID);
    }
    part.parse().map_err(|_| INVALID)
}

fn identifiers(text: &str) -> bool {
    text.split('.')
        .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
}

impl Version {
    pub fn parse(input: &str) -> Result<Self, &'static str> {
        let text = input.strip_prefix(['v', 'V']).unwrap_or(input);
        let mut core = text;
        if let Some((left, build)) = core.split_once('+') {
            if !identifiers(build) {
                return Err(INVALID);
            }
            core = left;
        }
        let mut pre = "";
        if let Some((left, suffix)) = core.split_once('-') {
            if !identifiers(suffix)
                || suffix.split('.').any(|s| {
                    s.len() > 1 && s.starts_with('0') && s.bytes().all(|c| c.is_ascii_digit())
                })
            {
                return Err(INVALID);
            }
            core = left;
            pre = suffix;
        }
        let mut segments = core.split('.');
        let mut parts = [0; 3];
        for n in &mut parts {
            *n = number(segments.next().ok_or(INVALID)?)?;
        }
        if segments.next().is_some() {
            return Err(INVALID);
        }
        Ok(Self {
            parts,
            text: text.to_owned(),
            pre: pre.to_owned(),
        })
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        let numeric = self.parts.cmp(&other.parts);
        if !numeric.is_eq() {
            return numeric;
        }
        if self.pre.is_empty() || other.pre.is_empty() {
            return self.pre.is_empty().cmp(&other.pre.is_empty());
        }
        let mut a = self.pre.split('.');
        let mut b = other.pre.split('.');
        loop {
            let pair = (a.next(), b.next());
            let (Some(x), Some(y)) = pair else {
                return pair.0.cmp(&pair.1);
            };
            let digits = |s: &str| s.bytes().all(|c| c.is_ascii_digit());
            let order = match (digits(x), digits(y)) {
                (true, true) => {
                    let x = x.trim_start_matches('0');
                    let y = y.trim_start_matches('0');
                    x.len().cmp(&y.len()).then_with(|| x.cmp(y))
                }
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                _ => x.cmp(y),
            };
            if !order.is_eq() {
                return order;
            }
        }
    }

    pub fn bump(&self, part: &str) -> Result<Self, &'static str> {
        let mut p = self.parts;
        let i = match part {
            "major" => 0,
            "minor" => 1,
            "patch" => 2,
            _ => return Err("KS_ARGUMENT"),
        };
        if i != 2 || self.pre.is_empty() {
            p[i] = p[i].checked_add(1).ok_or("KS_OVERFLOW")?;
        }
        p[i + 1..].fill(0);
        Ok(Self {
            parts: p,
            text: format!("{}.{}.{}", p[0], p[1], p[2]),
            pre: String::new(),
        })
    }

    pub fn satisfies(&self, range: &str) -> Result<bool, &'static str> {
        self.range_matches(range, false)
    }

    #[cfg(feature = "ide")]
    pub fn satisfies_package(&self, range: &str) -> Result<bool, &'static str> {
        self.range_matches(range, true)
    }

    fn range_matches(&self, range: &str, package: bool) -> Result<bool, &'static str> {
        // Keep the number of comparisons bounded even with a long prerelease.
        let mut budget = 1024usize;
        let mut matched = false;
        for group in range.split("||") {
            if group.trim().is_empty() {
                return Err("KS_SEMVER_RANGE");
            }
            let mut all = true;
            // A package prerelease requires a comparator for the same core
            // within this AND group. Another OR branch cannot opt it in.
            let mut eligible = !package || self.pre.is_empty();
            for filter in group.split_whitespace() {
                budget = budget.checked_sub(1).ok_or("KS_VALUE_LIMIT")?;
                let (pass, prerelease) = self.matches(filter).ok_or("KS_SEMVER_RANGE")?;
                all &= pass;
                eligible |= prerelease;
            }
            matched |= all && eligible;
        }
        Ok(matched)
    }

    fn matches(&self, filter: &str) -> Option<(bool, bool)> {
        let rest = filter.trim_start_matches(['^', '~', '>', '<', '=']);
        let op = &filter[..filter.len() - rest.len()];
        let rest = rest.strip_prefix(['v', 'V']).unwrap_or(rest);
        let mut given = 0;
        let mut parts = [0; 3];
        let mut wild = false;
        let low = if rest.contains(['-', '+']) {
            given = 3;
            Self::parse(rest).ok()?
        } else {
            for (i, part) in rest.split('.').enumerate() {
                if i >= 3 {
                    return None;
                }
                if matches!(part, "x" | "X" | "*") {
                    wild = true;
                    continue;
                }
                if wild {
                    return None;
                }
                parts[i] = number(part).ok()?;
                given += 1;
            }
            Self {
                parts,
                pre: String::new(),
                text: String::new(),
            }
        };
        let cmp = self.compare(&low);
        let prefix = |n: usize| self.parts[..n] == low.parts[..n];
        let result = match op {
            "" | "=" if given < 3 => prefix(given),
            "" | "=" => cmp.is_eq(),
            ">" => cmp.is_gt(),
            ">=" => cmp.is_ge(),
            "<" => cmp.is_lt(),
            "<=" => cmp.is_le(),
            "~" => cmp.is_ge() && prefix(given.min(2)),
            "^" => {
                let stable = low.parts.iter().position(|&p| p != 0).map_or(3, |i| i + 1);
                cmp.is_ge() && prefix(given.min(stable))
            }
            _ => return None,
        };
        Some((result, !low.pre.is_empty() && given == 3 && prefix(3)))
    }
}
