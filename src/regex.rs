//! Regular expressions that take time linear in the text, for every pattern.
//!
//! `matches` and a `pattern:` rule follow all the ways through a pattern at
//! once. Finding matches reads the text backwards first, to know from which
//! places a match can still end. The way forward then never tries in vain.
use crate::{
    gc::Shared,
    values::{MAX_BYTES, MAX_ITEMS, SECRET, Val, ordered},
};
use std::{cell::Cell, cell::RefCell, rc::Rc};

const MAX_PATTERN: usize = 1024;
const MAX_OPS: usize = 1024;
const MAX_COUNT: usize = 1000;
const MAX_GROUPS: usize = 32;
const MAX_DEPTH: usize = 16;
/// Longer text fails a `pattern:` rule.
const MAX_WHOLE: usize = 1 << 16;
/// One call does no more than this, in characters times places in the pattern.
const MAX_WORK: usize = 1 << 27;
/// So much work is one step of the program.
const STEP: usize = 64;
/// How many characters are read before the budget and the deadline are asked.
const BLOCK: usize = 4096;
/// So much uncharged work asks for the deadline between two short texts.
const POLL: usize = 1 << 22;
/// The matches that `replace` hands to a function at once, and their size.
const ROUND: usize = 4096;
const ROUND_BYTES: usize = 1 << 19;
const LIMIT: &str = "KS_VALUE_LIMIT";
const NONE: usize = usize::MAX;

type R<T> = Result<T, Fault>;
type Checked<T> = Result<T, &'static str>;

/// What is wrong, and where in `pattern/flags`.
#[derive(Debug)]
pub struct Fault {
    pub start: usize,
    pub end: usize,
    pub message: String,
}

fn fault<T>(start: usize, end: usize, message: &str) -> R<T> {
    #[inline(never)]
    fn made(start: usize, end: usize, message: &str) -> Fault {
        Fault {
            start,
            end,
            message: message.to_owned(),
        }
    }
    Err(made(start, end, message))
}

#[derive(Debug)]
pub struct Regex {
    pub pattern: String,
    pub flags: String,
    /// Each name, its group and whether every match passes it.
    pub names: Vec<(String, usize, bool)>,
    pub groups: usize,
    fold: bool,
    ops: Vec<Op>,
    sets: Vec<Set>,
    /// The places that lead to place `n` without a character:
    /// `into[from[n]..from[n + 1]]`.
    from: Vec<u16>,
    into: Vec<u16>,
    /// The places right after one that takes a character.
    after: Vec<u64>,
}

impl PartialEq for Regex {
    fn eq(&self, other: &Self) -> bool {
        self.pattern == other.pattern && self.flags == other.flags
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Set(u16),
    // The first one is preferred.
    Split(u16, u16),
    Jump(u16),
    Save(u16),
    Look(Look),
    Done,
}

#[derive(Clone, Copy, Debug)]
enum Look {
    Start,
    End,
    LineStart,
    LineEnd,
    Word,
    NoWord,
}

impl Look {
    fn holds(self, before: Option<char>, here: Option<char>) -> bool {
        let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        match self {
            Look::Start => before.is_none(),
            Look::End => here.is_none(),
            Look::LineStart => matches!(before, None | Some('\n')),
            Look::LineEnd => matches!(here, None | Some('\n')),
            Look::Word => word(before) != word(here),
            Look::NoWord => word(before) == word(here),
        }
    }
}

/// Bits for ASCII, complete, and ranges and properties for the rest.
#[derive(Debug, Default)]
struct Set {
    bits: u128,
    rest: Vec<(char, char)>,
    properties: u8,
    not: bool,
    /// The work of one question about a character that is not ASCII.
    cost: usize,
}

const ALL: (char, char) = ('\u{80}', char::MAX);

// The four that `\p{..}` names, and four more for `\P{..}`.
const PROPERTIES: [&str; 4] = ["L", "Lu", "Ll", "N"];
fn property(set: u8, c: char) -> bool {
    set != 0
        && (0..8).any(|i| {
            set >> i & 1 == 1
                && match i & 3 {
                    0 => c.is_alphabetic(),
                    1 => c.is_uppercase(),
                    2 => c.is_lowercase(),
                    _ => c.is_numeric(),
                } == (i < 4)
        })
}

/// The other case of a letter that is not ASCII, never an ASCII one.
fn cases(c: char) -> [char; 3] {
    fn one(mut all: impl Iterator<Item = char>, c: char) -> char {
        match (all.next(), all.next()) {
            (Some(other), None) if !other.is_ascii() => other,
            _ => c,
        }
    }
    let upper = one(c.to_uppercase(), c);
    [
        one(c.to_lowercase(), c),
        upper,
        one(upper.to_lowercase(), c),
    ]
}

impl Set {
    fn add(&mut self, low: char, high: char) {
        for c in low as u32..=(high as u32).min(127) {
            self.bits |= 1 << c;
        }
        if !high.is_ascii() {
            // In order and without overlaps, to look one up.
            let (mut low, mut high) = (low.max(ALL.0), high);
            let from = self.rest.partition_point(|range| range.1 < low);
            while let Some(range) = self.rest.get(from).filter(|range| range.0 <= high) {
                (low, high) = (low.min(range.0), high.max(range.1));
                self.rest.remove(from);
            }
            self.rest.insert(from, (low, high));
        }
    }
    fn letter(&mut self, c: char, fold: bool) {
        self.add(c, c);
        if fold && !c.is_ascii() {
            cases(c).into_iter().for_each(|c| self.add(c, c));
        }
    }
    /// `\d`, `\w` and `\s`, and in capitals everything else.
    fn class(&mut self, c: char) {
        let mut set = Set::default();
        let ranges: &[(char, char)] = match c.to_ascii_lowercase() {
            'd' => &[('0', '9')],
            'w' => &[('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')],
            _ => &[(' ', ' '), ('\t', '\r')],
        };
        ranges.iter().for_each(|&(a, b)| set.add(a, b));
        if c.is_ascii_uppercase() {
            set.bits = !set.bits;
            self.add(ALL.0, ALL.1);
        }
        self.bits |= set.bits;
    }
    fn property(&mut self, index: usize, not: bool) {
        let bit = 1 << (index + 4 * usize::from(not));
        self.properties |= bit;
        for c in 0..128_u8 {
            self.bits |= u128::from(property(bit, c.into())) << c;
        }
    }
    fn finish(&mut self, fold: bool, not: bool) {
        if fold {
            let letters = 0x3ff_ffff_u128;
            self.bits |= (self.bits >> 65 & letters) << 97 | (self.bits >> 97 & letters) << 65;
        }
        if not {
            self.bits = !self.bits;
        }
        self.not = not;
        let asked = if fold { 4 } else { 1 };
        self.cost = asked * (1 + 4 * self.properties.count_ones() as usize);
    }
    fn has(&self, c: char, fold: bool) -> bool {
        if c.is_ascii() {
            return self.bits >> c as u32 & 1 == 1;
        }
        let hit = |c: char| {
            let after = self.rest.partition_point(|&(low, _)| low <= c);
            after > 0 && c <= self.rest[after - 1].1 || property(self.properties, c)
        };
        (hit(c) || fold && cases(c).into_iter().any(hit)) != self.not
    }
}

enum Node {
    Set(u16),
    Look(Look),
    Group(usize, Box<Node>),
    All(Vec<Node>),
    Any(Vec<Node>),
    Repeat(Box<Node>, usize, Option<usize>, bool),
}

impl Node {
    /// Whether it can match no character at all.
    fn empty(&self) -> bool {
        match self {
            Node::Set(_) => false,
            Node::Look(_) => true,
            Node::Group(_, node) => node.empty(),
            Node::All(nodes) => nodes.iter().all(Node::empty),
            Node::Any(nodes) => nodes.iter().any(Node::empty),
            Node::Repeat(node, least, ..) => *least == 0 || node.empty(),
        }
    }
    /// Notes each group that every match passes.
    fn passed(&self, groups: &mut Vec<usize>) {
        match self {
            Node::Group(n, node) => {
                groups.push(*n);
                node.passed(groups);
            }
            Node::All(nodes) => nodes.iter().for_each(|node| node.passed(groups)),
            Node::Repeat(node, 1.., ..) => node.passed(groups),
            _ => {}
        }
    }
}

struct Parser<'a> {
    source: &'a str,
    at: usize,
    lines: bool,
    dot: bool,
    spaced: bool,
    re: Regex,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.source[self.at..].chars().next()
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }
    fn eat(&mut self, text: &str) -> bool {
        let found = self.source[self.at..].starts_with(text);
        if found {
            self.at += text.len();
        }
        found
    }
    /// Skips what the flag `x` leaves out.
    fn space(&mut self) {
        while self.spaced {
            match self.peek() {
                Some('#') => {
                    let rest = &self.source[self.at..];
                    self.at += rest.find('\n').unwrap_or(rest.len());
                }
                // The same characters that `escape` writes with a backslash.
                Some(' ' | '\t' | '\n' | '\r') => self.at += 1,
                _ => return,
            }
        }
    }
    fn set(&mut self, set: Set) -> Node {
        self.re.sets.push(set);
        Node::Set(self.re.sets.len() as u16 - 1)
    }

    fn choice(&mut self, depth: usize) -> R<Node> {
        let mut nodes = vec![self.sequence(depth)?];
        while self.eat("|") {
            nodes.push(self.sequence(depth)?);
        }
        Ok(match nodes.len() {
            1 => nodes.remove(0),
            _ => Node::Any(nodes),
        })
    }

    fn sequence(&mut self, depth: usize) -> R<Node> {
        let mut nodes = vec![];
        loop {
            self.space();
            if matches!(self.peek(), None | Some('|' | ')')) {
                return Ok(Node::All(nodes));
            }
            let start = self.at;
            let node = self.atom(depth)?;
            nodes.push(self.repeat(node, start)?);
        }
    }

    fn atom(&mut self, depth: usize) -> R<Node> {
        let start = self.at;
        let Some(c) = self.next() else {
            return fault(start, start, "Write a character");
        };
        let mut set = Set::default();
        match c {
            '(' => return self.group(start, depth),
            '[' => return self.class(start),
            '^' if self.lines => return Ok(Node::Look(Look::LineStart)),
            '^' => return Ok(Node::Look(Look::Start)),
            '$' if self.lines => return Ok(Node::Look(Look::LineEnd)),
            '$' => return Ok(Node::Look(Look::End)),
            '.' => {
                set.add('\0', char::MAX);
                if !self.dot {
                    set.bits &= !(1 << u32::from(b'\n'));
                }
            }
            '\\' if self.eat("b") => return Ok(Node::Look(Look::Word)),
            '\\' if self.eat("B") => return Ok(Node::Look(Look::NoWord)),
            '\\' => {
                if let Some(c) = self.escape(start, &mut set)? {
                    set.letter(c, self.re.fold);
                }
            }
            '*' | '+' | '?' => {
                return fault(
                    start,
                    self.at,
                    &format!("Nothing comes before {c} to repeat. Write \\{c} for the character"),
                );
            }
            '{' => return fault(start, self.at, "Write \\{ for a brace"),
            c => set.letter(c, self.re.fold),
        }
        set.finish(self.re.fold, false);
        Ok(self.set(set))
    }

    /// Adds a class to `set`, or answers the one character it stands for.
    fn escape(&mut self, start: usize, set: &mut Set) -> R<Option<char>> {
        let Some(c) = self.next() else {
            return fault(start, self.at, "Write \\\\ for a backslash");
        };
        let end = self.at;
        let message = match c {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => {
                set.class(c);
                return Ok(None);
            }
            'n' => return Ok(Some('\n')),
            't' => return Ok(Some('\t')),
            'r' => return Ok(Some('\r')),
            'u' => return self.code(start).map(Some),
            'p' | 'P' => {
                let name = self.braces();
                let known = name.and_then(|name| PROPERTIES.iter().position(|p| *p == name));
                if let Some(index) = known {
                    set.property(index, c == 'P');
                    return Ok(None);
                }
                return fault(
                    start,
                    self.at,
                    &format!("Write \\{c}{{L}}, \\{c}{{Lu}}, \\{c}{{Ll}} or \\{c}{{N}}"),
                );
            }
            c if c.is_ascii_punctuation() || c == ' ' => return Ok(Some(c)),
            '1'..='9' | 'k' => {
                return fault(
                    start,
                    end,
                    &format!(
                        "\\{c} repeats what a group matched, which cannot run in linear time. \
                         Find both parts as groups and compare them in code"
                    ),
                );
            }
            'A' => "Write ^ for the start of the text",
            'z' | 'Z' => "Write $ for the end of the text",
            '0' | 'x' | 'f' | 'v' | 'a' | 'e' | 'c' => "Write a control character as \\u001F",
            'b' | 'B' => "Use this outside [ ]",
            _ => "",
        };
        if message.is_empty() {
            return fault(
                start,
                end,
                &format!("\\{c} means nothing in a pattern. Write {c}"),
            );
        }
        fault(start, end, message)
    }

    /// The text of a `{...}` that follows.
    fn braces(&mut self) -> Option<&str> {
        let rest = self.source[self.at..].strip_prefix('{')?;
        let length = rest.find('}')?;
        self.at += length + 2;
        Some(&rest[..length])
    }

    fn code(&mut self, start: usize) -> R<char> {
        let digits = if self.peek() == Some('{') {
            self.braces().unwrap_or_default().to_owned()
        } else {
            let digits = self.source.get(self.at..self.at + 4).unwrap_or_default();
            self.at += digits.len();
            digits.to_owned()
        };
        let hex = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit());
        u32::from_str_radix(&digits, 16)
            .ok()
            .filter(|_| hex)
            .and_then(char::from_u32)
            .map_or_else(
                || fault(start, self.at, "Write a character as \\u00E9 or \\u{1F600}"),
                Ok,
            )
    }

    fn class(&mut self, open: usize) -> R<Node> {
        let mut set = Set::default();
        let not = self.eat("^");
        if self.peek() == Some(']') {
            return fault(
                open,
                self.at + 1,
                "Write a character between [ and ]. Write \\] for the character",
            );
        }
        while !self.eat("]") {
            let start = self.at;
            let Some(low) = self.member(open, &mut set)? else {
                continue;
            };
            let rest = &self.source[self.at..];
            if !rest.starts_with('-') || rest.starts_with("-]") || rest.len() == 1 {
                set.letter(low, self.re.fold);
                continue;
            }
            self.at += 1;
            let high = self.member(open, &mut set)?;
            match high {
                Some(high) if low <= high => set.add(low, high),
                Some(high) => {
                    return fault(
                        start,
                        self.at,
                        &format!("Write the smaller character first: {high}-{low}"),
                    );
                }
                None => return fault(start, self.at, "A range ends at one character"),
            }
        }
        set.finish(self.re.fold, not);
        Ok(self.set(set))
    }

    fn member(&mut self, open: usize, set: &mut Set) -> R<Option<char>> {
        let start = self.at;
        match self.next() {
            None => fault(open, open + 1, "Close this [ with ]"),
            Some('\\') => self.escape(start, set),
            Some('[') if self.peek() == Some(':') => fault(
                start,
                self.at + 1,
                "Write \\p{L} for letters, \\d for digits, or \\[ for the character",
            ),
            c => Ok(c),
        }
    }

    fn group(&mut self, open: usize, depth: usize) -> R<Node> {
        if depth == MAX_DEPTH {
            return fault(open, self.at, "Use at most 16 levels of brackets");
        }
        let mut number = None;
        if self.eat("?") {
            if !self.eat(":") {
                let name = self.name(open)?;
                number = Some(self.re.groups + 1);
                self.re.names.push((name, self.re.groups + 1, false));
            }
        } else {
            number = Some(self.re.groups + 1);
        }
        self.re.groups += usize::from(number.is_some());
        if self.re.groups > MAX_GROUPS {
            return fault(
                open,
                self.at,
                "Use at most 32 groups. (?: ) groups without counting",
            );
        }
        let node = self.choice(depth + 1)?;
        if !self.eat(")") {
            return fault(open, open + 1, "Close this ( with )");
        }
        Ok(match number {
            Some(number) => Node::Group(number, Box::new(node)),
            None => node,
        })
    }

    /// The name of `(?<name>`, with an answer to every other `(?`.
    fn name(&mut self, open: usize) -> R<String> {
        let rest = &self.source[self.at..];
        let sign = rest.chars().next().map_or(0, char::len_utf8);
        let end = self.at + sign;
        // What the group would hold, to show it in the pattern to write.
        let body = |skip: usize| {
            let text = rest.get(skip..).unwrap_or_default();
            text.split([')', '(']).next().unwrap_or_default()
        };
        if rest.starts_with('=') {
            let (before, after) = (&self.source[..open], body(1));
            return fault(
                open,
                end,
                &format!(
                    "A pattern cannot look ahead. Match {before}(?<rest>{after}) and use the group"
                ),
            );
        }
        if rest.starts_with('!') {
            return fault(
                open,
                end,
                "A pattern cannot look ahead. Match without this part and test what follows in code",
            );
        }
        if rest.starts_with("<=") || rest.starts_with("<!") {
            return fault(
                open,
                end + 1,
                &format!(
                    "A pattern cannot look behind. Match {}(?<rest>...) and use the group",
                    body(2)
                ),
            );
        }
        if rest.starts_with('>') {
            return fault(
                open,
                end,
                "Write (?: ). Not needed here, nothing is tried twice",
            );
        }
        if rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-') && !rest.starts_with('P')
        {
            return fault(open, end, "Write flags after the closing slash");
        }
        if !self.eat("<") {
            return fault(open, end, "Write (?<name> ) or (?: )");
        }
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            self.at += 1;
        }
        let name = self.source[start..self.at].to_owned();
        let end = self.at;
        if name.is_empty() || name.as_bytes()[0].is_ascii_digit() || !self.eat(">") {
            return fault(start, end, "Write a name of letters and digits: (?<year> )");
        }
        if self.re.names.iter().any(|(other, ..)| *other == name) {
            return fault(start, end, &format!("Another group has the name {name}"));
        }
        Ok(name)
    }

    fn count(&mut self, open: usize) -> R<Option<usize>> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        let digits = &self.source[start..self.at];
        if digits.is_empty() {
            return Ok(None);
        }
        match digits.parse() {
            Ok(n) if n <= MAX_COUNT => Ok(Some(n)),
            _ => fault(open, self.at, "Repeat at most 1000 times"),
        }
    }

    fn repeat(&mut self, node: Node, first: usize) -> R<Node> {
        self.space();
        let start = self.at;
        let (least, most) = match self.next() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let least = self.count(start)?;
                let comma = self.eat(",");
                let most = if comma { self.count(start)? } else { least };
                if !self.eat("}") || least.is_none() && most.is_none() {
                    return fault(start, start + 1, "Write \\{ for a brace, or a count: {2,3}");
                }
                match (least, most) {
                    (Some(least), Some(most)) if least > most => {
                        return fault(
                            start,
                            self.at,
                            &format!("Write the smaller number first: {{{most},{least}}}"),
                        );
                    }
                    (None, Some(most)) => {
                        return fault(
                            start,
                            self.at,
                            &format!("Write the smaller number first: {{0,{most}}}"),
                        );
                    }
                    (least, most) => (least.unwrap_or(0), most),
                }
            }
            _ => {
                self.at = start;
                return Ok(node);
            }
        };
        if matches!(node, Node::Look(_)) {
            return fault(first, self.at, "This matches a place, which cannot repeat");
        }
        let lazy = self.eat("?");
        let end = self.at;
        self.space();
        match self.peek() {
            Some('+') if !lazy => {
                return fault(
                    self.at,
                    self.at + 1,
                    "Not needed here, nothing is tried twice",
                );
            }
            Some('*' | '+' | '?' | '{') => {
                return fault(
                    first,
                    self.at + 1,
                    &format!("Repeat a group instead: (?:{})", &self.source[first..end]),
                );
            }
            _ => {}
        }
        Ok(Node::Repeat(Box::new(node), least, most, lazy))
    }
}

fn split(first: usize, other: usize, lazy: bool) -> Op {
    match lazy {
        true => Op::Split(other as u16, first as u16),
        false => Op::Split(first as u16, other as u16),
    }
}

impl Regex {
    fn put(&mut self, op: Op) -> Option<usize> {
        // One place stays free for the end.
        (self.ops.len() < MAX_OPS - 1).then(|| {
            self.ops.push(op);
            self.ops.len() - 1
        })
    }

    fn emit(&mut self, node: &Node) -> Option<()> {
        match node {
            Node::Set(set) => {
                self.put(Op::Set(*set))?;
            }
            Node::Look(look) => {
                self.put(Op::Look(*look))?;
            }
            Node::Group(n, node) => {
                self.put(Op::Save(2 * *n as u16))?;
                self.emit(node)?;
                self.put(Op::Save(2 * *n as u16 + 1))?;
            }
            Node::All(nodes) => {
                for node in nodes {
                    self.emit(node)?;
                }
            }
            Node::Any(nodes) => {
                let mut ends = vec![];
                let (last, nodes) = nodes.split_last()?;
                for node in nodes {
                    let at = self.put(Op::Done)?;
                    self.emit(node)?;
                    ends.push(self.put(Op::Done)?);
                    self.ops[at] = split(at + 1, self.ops.len(), false);
                }
                self.emit(last)?;
                for end in ends {
                    self.ops[end] = Op::Jump(self.ops.len() as u16);
                }
            }
            Node::Repeat(node, least, most, lazy) => {
                let before = self.ops.len();
                let copies = match most {
                    None => least.saturating_sub(1),
                    _ => *least,
                };
                for _ in 0..copies {
                    self.emit(node)?;
                    // Many copies of nothing are nothing.
                    if self.ops.len() == before {
                        return Some(());
                    }
                }
                match most {
                    None if *least > 0 => self.again(node, *lazy)?,
                    None => {
                        let at = self.put(Op::Done)?;
                        // The order of the ways is only right when a body
                        // that can match nothing runs before the choice.
                        if node.empty() {
                            self.again(node, *lazy)?;
                        } else {
                            self.emit(node)?;
                            self.put(Op::Jump(at as u16))?;
                        }
                        self.ops[at] = split(at + 1, self.ops.len(), *lazy);
                    }
                    Some(most) => {
                        let mut splits = vec![];
                        for _ in *least..*most {
                            splits.push(self.put(Op::Done)?);
                            self.emit(node)?;
                        }
                        for at in splits {
                            self.ops[at] = split(at + 1, self.ops.len(), *lazy);
                        }
                    }
                }
            }
        }
        Some(())
    }

    /// Once, then as often as it goes.
    fn again(&mut self, node: &Node, lazy: bool) -> Option<()> {
        let at = self.ops.len();
        self.emit(node)?;
        let end = self.ops.len() + 1;
        self.put(split(at, end, lazy)).map(drop)
    }

    pub fn new(pattern: &str, flags: &str) -> R<Self> {
        let flag = |c| flags.contains(c);
        for (i, c) in flags.char_indices() {
            let start = pattern.len() + 1 + i;
            let end = start + c.len_utf8();
            if !"imsx".contains(c) {
                let more = match c {
                    'g' => ". ->findAll() and ->replace() already take every match",
                    _ => "",
                };
                return fault(
                    start,
                    end,
                    &format!("{c} is not a flag. Use i, m, s or x{more}"),
                );
            }
            if flags[..i].contains(c) {
                return fault(start, end, &format!("Write the flag {c} once"));
            }
        }
        if pattern.is_empty() {
            return fault(0, 0, "Write a pattern. (?:) matches everywhere");
        }
        let pattern_text = slashed(pattern);
        if pattern_text.len() > MAX_PATTERN {
            return fault(0, pattern.len(), "A pattern has at most 1,024 bytes");
        }
        let mut parser = Parser {
            source: pattern,
            at: 0,
            lines: flag('m'),
            dot: flag('s'),
            spaced: flag('x'),
            re: Regex {
                pattern: pattern_text,
                flags: "imsx".chars().filter(|c| flag(*c)).collect(),
                names: vec![],
                groups: 0,
                fold: flag('i'),
                ops: vec![],
                sets: vec![],
                from: vec![],
                into: vec![],
                after: vec![],
            },
        };
        let node = parser.choice(0)?;
        if parser.at < pattern.len() {
            return fault(
                parser.at,
                parser.at + 1,
                "This ) closes nothing. Write \\) for the character",
            );
        }
        let mut re = parser.re;
        let mut passed = vec![];
        node.passed(&mut passed);
        for (_, group, always) in &mut re.names {
            *always = passed.contains(group);
        }
        if re.emit(&node).is_none() {
            return fault(
                0,
                pattern.len(),
                "A pattern has at most 1,024 places, counting repeats. Repeat less",
            );
        }
        re.ops.push(Op::Done);
        re.link();
        Ok(re)
    }

    fn link(&mut self) {
        let mut into = vec![vec![]; self.ops.len()];
        self.after = vec![0; self.ops.len().div_ceil(64)];
        for (at, op) in self.ops.iter().enumerate() {
            let (next, at) = (at + 1, at as u16);
            match *op {
                Op::Set(_) => self.after[next / 64] |= 1 << (next % 64),
                Op::Split(a, b) => {
                    into[a as usize].push(at);
                    into[b as usize].push(at);
                }
                Op::Jump(a) => into[a as usize].push(at),
                Op::Save(_) | Op::Look(_) => into[next].push(at),
                Op::Done => {}
            }
        }
        self.from.push(0);
        for places in into {
            self.into.extend(places);
            self.from.push(self.into.len() as u16);
        }
    }

    /// `/pattern/flags`, which `read` takes back.
    pub fn text(&self) -> String {
        format!("/{}/{}", self.pattern, self.flags)
    }

    /// Whether it matches anywhere, or as a whole for a `pattern:` rule.
    pub fn is_match(&self, text: &str, whole: bool) -> Checked<bool> {
        if whole && text.len() > MAX_WHOLE {
            return Ok(false);
        }
        let mut work = Work(0);
        // A list of short texts asks between them.
        if SPENT.get() > POLL {
            work.check()?;
        }
        let mut seen = vec![0; self.ops.len()];
        let (mut now, mut next) = (vec![0], vec![]);
        let mut chars = text.chars();
        let mut before = None;
        for turn in 1.. {
            let here = chars.next();
            while let Some(at) = now.pop() {
                if std::mem::replace(&mut seen[at as usize], turn) == turn {
                    continue;
                }
                work.0 += 1;
                match self.ops[at as usize] {
                    Op::Set(set) => {
                        let set = &self.sets[set as usize];
                        if here.is_some_and(|c| !c.is_ascii()) {
                            work.0 += set.cost;
                        }
                        if here.is_some_and(|c| set.has(c, self.fold)) {
                            next.push(at + 1);
                        }
                    }
                    Op::Split(a, b) => now.extend([a, b]),
                    Op::Jump(a) => now.push(a),
                    Op::Save(_) => now.push(at + 1),
                    Op::Look(look) => {
                        if look.holds(before, here) {
                            now.push(at + 1);
                        }
                    }
                    Op::Done if whole && here.is_some() => {}
                    Op::Done => return Ok(true),
                }
            }
            if here.is_none() || whole && next.is_empty() {
                break;
            }
            before = here;
            std::mem::swap(&mut now, &mut next);
            if !whole {
                now.push(0);
            }
            work.0 += 1;
            if turn % BLOCK == 0 || work.0 > MAX_WORK {
                work.check()?;
            }
        }
        Ok(false)
    }
}

/// A slash inside a pattern has a backslash, as in a literal.
fn slashed(pattern: &str) -> String {
    let mut out = String::new();
    let (mut class, mut escaped) = (false, false);
    for c in pattern.chars() {
        match c {
            _ if escaped => {}
            '[' => class = true,
            ']' => class = false,
            '/' if !class => out.push('\\'),
            _ => {}
        }
        escaped = c == '\\' && !escaped;
        out.push(c);
    }
    out
}

thread_local! {
    pub(crate) static SPENT: Cell<usize> = const { Cell::new(0) };
    static CACHE: RefCell<Vec<(String, Rc<Regex>)>> = const { RefCell::new(vec![]) };
}
const CACHED: usize = 64;

/// The steps that matching has cost since the last question. A run asks once
/// when it starts, so it does not pay for what stopped the one before.
pub fn spent() -> usize {
    SPENT.replace(0) / STEP
}

struct Work(usize);

impl Work {
    fn check(&self) -> Checked<()> {
        if self.0 > MAX_WORK {
            return Err("KS_RESOURCE_LIMIT");
        }
        crate::memory::check()?;
        crate::check_deadline()
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        SPENT.set(SPENT.get().saturating_add(self.0));
    }
}

/// Reads `/pattern/flags`.
pub fn parse(text: &str) -> Option<Regex> {
    // Reading costs steps too, for text that a program was sent.
    drop(Work(text.len().min(MAX_PATTERN) * STEP));
    let (pattern, flags) = text.strip_prefix('/')?.rsplit_once('/')?;
    Regex::new(pattern, flags).ok()
}

/// Reads a literal. The first ones of a program are kept for good, beside the
/// memory of its runs. Any other pattern counts for the run that made it.
pub fn literal(text: &str) -> Option<Rc<Regex>> {
    CACHE.with_borrow_mut(|cache| {
        if let Some((_, found)) = cache.iter().find(|(key, _)| key == text) {
            return Some(found.clone());
        }
        if cache.len() == CACHED {
            return parse(text).map(Rc::new);
        }
        crate::memory::aside(|| {
            let found = Rc::new(parse(text)?);
            cache.push((text.to_owned(), found.clone()));
            Some(found)
        })
    })
}

fn bit(row: &[u64], at: u16) -> bool {
    row[at as usize / 64] >> (at % 64) & 1 == 1
}

enum Job {
    Visit(u16),
    Undo(u16, usize),
}

/// Every match of a pattern, from the start of the text.
struct Search<'a> {
    re: &'a Regex,
    text: &'a str,
    /// The byte where each block starts, and the row of each block's start.
    /// One row more is for the end of the text.
    starts: Vec<usize>,
    kept: Vec<u64>,
    /// The block that the search is in, with the row of each character.
    block: usize,
    chars: Vec<char>,
    rows: Vec<u64>,
    /// The place in the text, in characters and in bytes.
    at: usize,
    byte: usize,
    ended: bool,
    /// The turn in which each place was last seen. Each position has its own.
    seen: Vec<usize>,
    turn: usize,
    /// Where the last match started, and its groups in bytes.
    start: usize,
    spans: Vec<usize>,
    work: Work,
}

impl<'a> Search<'a> {
    /// Matches are looked for from character `first` on.
    fn new(re: &'a Regex, text: &'a str, first: usize) -> Checked<Self> {
        let words = re.after.len();
        let mut starts: Vec<_> = text.char_indices().step_by(BLOCK).map(|(i, _)| i).collect();
        if starts.is_empty() {
            starts.push(0);
        }
        let blocks = starts.len();
        let mut search = Self {
            re,
            text,
            starts,
            kept: vec![0; (blocks + 1) * words],
            block: 0,
            chars: vec![],
            rows: vec![],
            at: 0,
            byte: 0,
            ended: false,
            seen: vec![0; re.ops.len()],
            turn: 0,
            start: 0,
            spans: vec![NONE; 2 * re.groups + 2],
            work: Work(0),
        };
        let last = &mut search.kept[blocks * words..];
        search.work.0 += re.row(&[], None, text.chars().next_back(), last, &mut vec![]);
        for block in ((first / BLOCK).min(blocks - 1)..blocks).rev() {
            search.load(block)?;
            search.kept[block * words..][..words].copy_from_slice(&search.rows[..words]);
        }
        Ok(search)
    }

    fn load(&mut self, block: usize) -> Checked<()> {
        let words = self.re.after.len();
        let start = self.starts[block];
        let end = self.starts.get(block + 1).copied();
        self.block = block;
        self.chars.clear();
        self.chars
            .extend(self.text[start..end.unwrap_or(self.text.len())].chars());
        let count = self.chars.len();
        self.rows.clear();
        self.rows.resize((count + 1) * words, 0);
        self.rows[count * words..].copy_from_slice(&self.kept[(block + 1) * words..][..words]);
        let before = self.text[..start].chars().next_back();
        let mut stack = vec![];
        for i in (0..count).rev() {
            let (rows, next) = self.rows.split_at_mut((i + 1) * words);
            let before = if i == 0 {
                before
            } else {
                Some(self.chars[i - 1])
            };
            let row = &mut rows[i * words..];
            self.work.0 +=
                self.re
                    .row(&next[..words], Some(self.chars[i]), before, row, &mut stack);
        }
        self.work.check()
    }

    /// Goes on behind a match that ended at character `end`.
    fn resume(&mut self, end: usize, empty: bool) -> Checked<()> {
        // The block that `new` read last.
        let block = self.block;
        (self.at, self.byte) = (block * BLOCK, self.starts[block]);
        while self.at < end && self.step() {}
        self.spans[1] = self.byte;
        if empty {
            self.ended = !self.step();
        }
        Ok(())
    }

    /// The row of the place in the text.
    fn row(&mut self) -> Checked<usize> {
        if self.at == (self.block + 1) * BLOCK && self.block + 1 < self.starts.len() {
            self.load(self.block + 1)?;
        }
        Ok((self.at - self.block * BLOCK) * self.re.after.len())
    }

    /// Goes one character on, unless the text has ended.
    fn step(&mut self) -> bool {
        match self.chars.get(self.at - self.block * BLOCK) {
            Some(c) => {
                self.at += 1;
                self.byte += c.len_utf8();
                true
            }
            None => false,
        }
    }

    /// Moves behind the next match. An empty one right after another counts
    /// as part of it.
    fn next(&mut self) -> Checked<bool> {
        let last = (self.spans[1] != NONE).then_some(self.spans[1]);
        while !self.ended {
            let row = self.row()?;
            if !bit(&self.rows[row..], 0) {
                self.ended = !self.step();
                continue;
            }
            self.walk()?;
            let empty = self.start == self.at;
            let skipped = empty && last == Some(self.byte);
            if empty {
                self.ended = !self.step();
            }
            if !skipped {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn walk(&mut self) -> Checked<()> {
        self.spans.fill(NONE);
        self.spans[0] = self.byte;
        self.start = self.at;
        self.turn += 1;
        let mut jobs = vec![Job::Visit(0)];
        let mut row = self.row()?;
        while let Some(job) = jobs.pop() {
            let at = match job {
                Job::Undo(slot, old) => {
                    self.spans[slot as usize] = old;
                    continue;
                }
                Job::Visit(at) => at,
            };
            if !bit(&self.rows[row..], at)
                || std::mem::replace(&mut self.seen[at as usize], self.turn) == self.turn
            {
                continue;
            }
            self.work.0 += 1;
            match self.re.ops[at as usize] {
                Op::Split(a, b) => jobs.extend([Job::Visit(b), Job::Visit(a)]),
                Op::Jump(a) => jobs.push(Job::Visit(a)),
                Op::Look(_) => jobs.push(Job::Visit(at + 1)),
                Op::Save(slot) => {
                    let old = std::mem::replace(&mut self.spans[slot as usize], self.byte);
                    jobs.extend([Job::Undo(slot, old), Job::Visit(at + 1)]);
                }
                Op::Set(_) => {
                    // Its row says that this character fits and that a match
                    // can still end after it, so no other way is needed.
                    self.step();
                    self.turn += 1;
                    jobs.clear();
                    jobs.push(Job::Visit(at + 1));
                    row = self.row()?;
                }
                Op::Done => {
                    self.spans[1] = self.byte;
                    return Ok(());
                }
            }
        }
        Err("KS_INSTRUCTION")
    }

    fn group(&self, n: usize) -> Val {
        match self.spans[2 * n..][..2] {
            [start, end] if end != NONE => Val::Str(self.text[start..end].into()),
            _ => Val::Null,
        }
    }

    fn found(&self, end: usize) -> Val {
        let groups = self.re.names.iter();
        let groups = groups.map(|(name, n, _)| (name.clone(), self.group(*n)));
        let captures = (0..=self.re.groups).map(|n| self.group(n)).collect();
        Val::Map(Shared::new(ordered(
            [
                ("text", self.group(0)),
                ("start", Val::Int(self.start as i64)),
                ("end", Val::Int(end as i64)),
                ("groups", Val::Map(Shared::new(ordered(groups)))),
                ("captures", Val::List(Shared::new(captures))),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        )))
    }

    /// The match that `next` moved behind.
    fn value(&self) -> Val {
        // An empty match has moved one character further.
        let empty = self.spans[0] == self.spans[1];
        self.found(if empty { self.start } else { self.at })
    }
}

impl Regex {
    /// The places a match can still end from, before `here`. Answers how many.
    fn row(
        &self,
        next: &[u64],
        here: Option<char>,
        before: Option<char>,
        row: &mut [u64],
        stack: &mut Vec<u16>,
    ) -> usize {
        let last = self.ops.len() as u16 - 1;
        row[last as usize / 64] |= 1 << (last % 64);
        stack.push(last);
        let mut count = 1;
        if let Some(c) = here {
            // The copies of a repeat share one set.
            let mut known = (u16::MAX, false);
            for (word, (next, after)) in next.iter().zip(&self.after).enumerate() {
                let mut bits = next & after;
                while bits != 0 {
                    let at = word * 64 + bits.trailing_zeros() as usize - 1;
                    bits &= bits - 1;
                    if let Op::Set(set) = self.ops[at] {
                        if known.0 != set {
                            let one = &self.sets[set as usize];
                            known = (set, one.has(c, self.fold));
                            if !c.is_ascii() {
                                count += one.cost;
                            }
                        }
                        if known.1 {
                            row[at / 64] |= 1 << (at % 64);
                            stack.push(at as u16);
                        }
                    }
                }
            }
        }
        while let Some(at) = stack.pop() {
            count += 1;
            let at = at as usize;
            for &from in &self.into[self.from[at] as usize..self.from[at + 1] as usize] {
                if bit(row, from) {
                    continue;
                }
                if let Op::Look(look) = self.ops[from as usize]
                    && !look.holds(before, here)
                {
                    continue;
                }
                row[from as usize / 64] |= 1 << (from % 64);
                stack.push(from);
            }
        }
        count
    }
}

fn append(out: &mut String, part: &str) -> Checked<()> {
    if out.len() + part.len() > MAX_BYTES {
        return Err(LIMIT);
    }
    out.push_str(part);
    Ok(())
}

/// Puts a backslash before each character that means something in a pattern.
fn escape(text: &str) -> Checked<String> {
    let mut out = String::new();
    for c in text.chars() {
        let plain = match c {
            '\n' => "\\n",
            '\r' => "\\r",
            '\t' => "\\t",
            _ => "",
        };
        append(&mut out, plain)?;
        if plain.is_empty() {
            if "\\^$.|?*+()[]{}/-# ".contains(c) {
                append(&mut out, "\\")?;
            }
            append(&mut out, c.encode_utf8(&mut [0; 4]))?;
        }
    }
    Ok(out)
}

/// The next matches for `replace` with a function, behind the ones that
/// `state` says. The first item is the state for the next round: twice the
/// character where the last match ended, and one more after an empty match.
/// It is -1 when no match is left.
fn round(re: &Regex, text: &str, state: i64) -> Result<Val, String> {
    let end = usize::try_from(state / 2).map_err(|_| "KS_INDEX")?;
    let mut search = Search::new(re, text, end)?;
    if state > 0 {
        search.resume(end, state % 2 == 1)?;
    }
    let mut items = vec![Val::Int(-1)];
    // What the names and numbers of one match take as text.
    let one = 80 + re.names.iter().map(|n| n.0.len()).sum::<usize>() + 12 * re.groups;
    let (mut size, mut state) = (0, 0);
    while search.next()? {
        let texts = search.spans.chunks(2);
        size += one + 3 * texts.map(|s| s[1].saturating_sub(s[0])).sum::<usize>();
        if items.len() > 1 && (items.len() > ROUND || size > ROUND_BYTES) {
            items[0] = Val::Int(state);
            break;
        }
        items.push(search.value());
        let empty = search.spans[0] == search.spans[1];
        let end = if empty { search.start } else { search.at };
        state = 2 * end as i64 + i64::from(empty);
        crate::memory::check()?;
    }
    Ok(Val::List(Shared::new(items)))
}

/// `out` with one round of matches replaced by their parts.
fn replaced(text: &str, args: &[Val]) -> Result<Val, String> {
    let [
        Val::List(items),
        Val::List(parts),
        Val::Str(done),
        Val::Int(state),
    ] = args
    else {
        return Err("KS_TYPE".into());
    };
    let mut out = done.to_string();
    // Matches come in order, so one way through the text finds them all.
    let mut place = (0, 0);
    let mut byte = |at: i64| {
        let at = usize::try_from(at).ok()?;
        let rest = &text[place.1..];
        let mut places = rest.char_indices().map(|(i, _)| i).chain([rest.len()]);
        place = (at, place.1 + places.nth(at.checked_sub(place.0)?)?);
        Some(place.1)
    };
    let mut from = byte(*state / 2).ok_or("KS_INDEX")?;
    for (item, part) in items.iter().skip(1).zip(parts.iter()) {
        let (Val::Int(start), Val::Str(old), Val::Str(new)) =
            (item.field("start")?, item.field("text")?, part)
        else {
            return Err(if part.holds_hidden() {
                SECRET
            } else {
                "KS_TYPE"
            }
            .into());
        };
        let start = byte(start).ok_or("KS_INDEX")?;
        append(&mut out, text.get(from..start).ok_or("KS_INDEX")?)?;
        append(&mut out, new)?;
        from = start + old.len();
    }
    if let Some(Val::Int(-1)) = items.first() {
        append(&mut out, text.get(from..).ok_or("KS_INDEX")?)?;
    }
    Ok(Val::Str(out.into()))
}

/// The methods of a text that read or make a pattern.
pub fn method(text: &str, name: &str, args: &[Val]) -> Result<Val, String> {
    use crate::domain::Domain;
    let re = match (name, args) {
        ("escapeRegex", []) => return Ok(Val::Str(escape(text)?.into())),
        ("toRegex", [] | [Val::Str(_)]) => {
            let flags = match args {
                [Val::Str(flags)] => flags,
                _ => "",
            };
            if flags.contains('/') {
                return Err("KS_TYPE".into());
            }
            let made = parse(&format!("/{text}/{flags}")).ok_or("KS_TYPE")?;
            return Ok(Val::Native(Domain::Regex(Rc::new(made))));
        }
        ("#replaced", _) => return replaced(text, args),
        ("#round", [Val::Native(Domain::Regex(re)), Val::Int(state)]) => {
            return round(re, text, *state);
        }
        (_, [Val::Native(Domain::Regex(re)), ..]) => re.clone(),
        (_, [Val::Hidden(_), ..]) => return Err(SECRET.into()),
        _ => return Err("KS_TYPE".into()),
    };
    if name == "matches" {
        return Ok(Val::Bool(re.is_match(text, false)?));
    }
    let mut search = Search::new(&re, text, 0)?;
    let mut items = vec![];
    let mut out = String::new();
    let mut from = 0;
    while search.next()? {
        let (start, end) = (search.spans[0], search.spans[1]);
        match (name, args) {
            ("find", _) => return Ok(search.value()),
            ("findAll", _) => items.push(search.value()),
            ("split", _) => {
                if start == end && (end == 0 || end == text.len()) {
                    continue;
                }
                items.push(Val::Str(text[from..start].into()));
            }
            ("replace", [_, Val::Str(with)]) => {
                append(&mut out, &text[from..start])?;
                append(&mut out, with)?;
            }
            _ => return Err("KS_TYPE".into()),
        }
        if items.len() > MAX_ITEMS {
            return Err(LIMIT.into());
        }
        crate::memory::check()?;
        from = end;
    }
    Ok(match name {
        "find" => Val::Null,
        "replace" => {
            append(&mut out, &text[from..])?;
            Val::Str(out.into())
        }
        _ => {
            if name == "split" {
                items.push(Val::Str(text[from..].into()));
            }
            if items.len() > MAX_ITEMS {
                return Err(LIMIT.into());
            }
            Val::List(Shared::new(items))
        }
    })
}

#[cfg(test)]
mod tests;
