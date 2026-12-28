//! Regular expressions that take time linear in the text, for every pattern.
//!
//! `matches` and a `pattern:` rule follow all the ways through a pattern at
//! once. Finding matches reads the text backwards first, to know from which
//! places a match can still end. The way forward then never tries in vain.
use crate::{
    gc::Shared,
    values::{MAX_BYTES, MAX_ITEMS, SECRET, Val},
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

type Checked<T> = Result<T, &'static str>;

/// What is wrong, and where in `pattern/flags`. The words are in `regex.tsv`,
/// in this order. A built program never says them.
#[derive(Debug)]
pub struct Fault {
    pub start: usize,
    /// Where the first of two parts ends: a range, a count, a second repeat.
    pub middle: usize,
    pub end: usize,
    pub say: Say,
}

#[derive(Clone, Copy, Debug)]
pub enum Say {
    Ahead,
    AheadNot,
    Atomic,
    Back,
    Backslash,
    Behind,
    Brace,
    BraceOrCount,
    Class,
    CloseClass,
    CloseGroup,
    Code,
    Control,
    CountOrder,
    CountStart,
    Depth,
    Empty,
    End,
    Escape,
    Flag,
    FlagTwice,
    FlagsInside,
    Global,
    Groups,
    InClass,
    Length,
    Name,
    NameTwice,
    Open,
    Places,
    Posix,
    Possessive,
    Property,
    RangeEnd,
    RangeOrder,
    RepeatPlace,
    RepeatTwice,
    Start,
    Times,
    Unclosed,
    Unrepeated,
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

/// What a part of a pattern takes from the text.
#[derive(Clone, Copy, PartialEq)]
enum Size {
    Characters,
    /// It can match no character at all.
    Nothing,
    /// A place, such as `^`.
    Place,
}

/// Writes the places of a pattern while it reads it. Until `link` a place
/// says how far to go, so that a part can be copied.
struct Parser<'a> {
    source: &'a str,
    at: usize,
    lines: bool,
    dot: bool,
    spaced: bool,
    /// The pattern has too many places, which are not written any more.
    full: bool,
    middle: usize,
    fault: Option<Fault>,
    re: Regex,
}

impl Parser<'_> {
    fn fail_at<T>(&mut self, start: usize, end: usize, say: Say) -> Option<T> {
        self.fault = Some(Fault {
            start,
            middle: self.middle,
            end,
            say,
        });
        None
    }
    /// What was read since `start` is wrong.
    fn fail<T>(&mut self, start: usize, say: Say) -> Option<T> {
        self.fail_at(start, self.at, say)
    }
    fn rest(&self) -> &str {
        self.source.get(self.at..).unwrap_or_default()
    }
    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }
    fn skip(&mut self, bytes: usize) {
        self.at += bytes;
    }
    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.skip(c.len_utf8());
        Some(c)
    }
    fn eat(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        if found {
            self.skip(text.len());
        }
        found
    }
    /// Skips what the flag `x` leaves out.
    fn space(&mut self) {
        while self.spaced {
            let count = match self.peek() {
                Some('#') => {
                    let rest = self.rest();
                    rest.find('\n').unwrap_or(rest.len())
                }
                // The same characters that `escape` writes with a backslash.
                Some(' ' | '\t' | '\n' | '\r') => 1,
                _ => return,
            };
            self.skip(count);
        }
    }

    fn put(&mut self, op: Op) {
        self.put_at(self.re.ops.len(), op);
    }
    fn put_at(&mut self, at: usize, op: Op) {
        // One place stays free for the end.
        if self.re.ops.len() < MAX_OPS - 1 {
            self.re.ops.insert(at, op);
        } else {
            self.full = true;
        }
    }
    /// Sets the place `at` to a jump, or to a choice between the next place
    /// and another one. Both lead to where the next place is written.
    fn aim(&mut self, at: usize, choice: Option<bool>) {
        let end = self.re.ops.len().wrapping_sub(at) as u16;
        if let Some(op) = self.re.ops.get_mut(at) {
            *op = match choice {
                None => Op::Jump(end),
                Some(lazy) => split(1, end, lazy),
            };
        }
    }
    /// A match can leave out the names from number `first` on.
    fn maybe(&mut self, first: usize) {
        for name in self.re.names.iter_mut().skip(first) {
            name.2 = false;
        }
    }

    /// Parts with `|` between them. Answers whether one can match nothing.
    fn choice(&mut self, depth: usize) -> Option<bool> {
        let names = self.re.names.len();
        let mut from = self.re.ops.len();
        let mut empty = self.sequence(depth)?;
        let mut ends = vec![];
        while self.eat("|") {
            // The way past this part comes before it.
            self.put_at(from, Op::Done);
            ends.push(self.re.ops.len());
            self.put(Op::Done);
            self.aim(from, Some(false));
            from = self.re.ops.len();
            empty |= self.sequence(depth)?;
        }
        if !ends.is_empty() {
            self.maybe(names);
        }
        for end in ends {
            self.aim(end, None);
        }
        Some(empty)
    }

    fn sequence(&mut self, depth: usize) -> Option<bool> {
        let mut empty = true;
        loop {
            self.space();
            if matches!(self.peek(), None | Some('|' | ')')) {
                return Some(empty);
            }
            let start = self.at;
            let (from, names, full) = (self.re.ops.len(), self.re.names.len(), self.full);
            let size = self.atom(depth)?;
            let Some((least, most, lazy)) = self.count(size, start)? else {
                empty &= size != Size::Characters;
                continue;
            };
            let nothing = size != Size::Characters;
            empty &= nothing || least == 0;
            if least == 0 {
                self.maybe(names);
            }
            if most == Some(0) {
                self.full = full;
            }
            self.repeat(from, least, most, lazy, nothing);
        }
    }

    fn atom(&mut self, depth: usize) -> Option<Size> {
        let start = self.at;
        let c = self.next()?;
        let mut set = Set::default();
        let look = match c {
            '(' => return self.group(start, depth),
            '[' => return self.class(start),
            '^' if self.lines => Look::LineStart,
            '^' => Look::Start,
            '$' if self.lines => Look::LineEnd,
            '$' => Look::End,
            '\\' if self.eat("b") => Look::Word,
            '\\' if self.eat("B") => Look::NoWord,
            '*' | '+' | '?' => return self.fail(start, Say::Unrepeated),
            '{' => return self.fail(start, Say::Brace),
            _ => {
                let c = match c {
                    '.' => {
                        set.add('\0', char::MAX);
                        if !self.dot {
                            set.bits &= !(1 << u32::from(b'\n'));
                        }
                        None
                    }
                    '\\' => self.escape(start, &mut set)?,
                    c => Some(c),
                };
                if let Some(c) = c {
                    set.letter(c, self.re.fold);
                }
                return self.set(set, false);
            }
        };
        self.put(Op::Look(look));
        Some(Size::Place)
    }

    fn set(&mut self, mut set: Set, not: bool) -> Option<Size> {
        set.finish(self.re.fold, not);
        self.put(Op::Set(self.re.sets.len() as u16));
        self.re.sets.push(set);
        Some(Size::Characters)
    }

    /// Adds a class to `set`, or answers the one character it stands for.
    fn escape(&mut self, start: usize, set: &mut Set) -> Option<Option<char>> {
        let Some(c) = self.next() else {
            return self.fail(start, Say::Backslash);
        };
        let say = match c {
            'd' | 'D' | 'w' | 'W' | 's' | 'S' => {
                set.class(c);
                return Some(None);
            }
            'n' => return Some(Some('\n')),
            't' => return Some(Some('\t')),
            'r' => return Some(Some('\r')),
            'u' => return self.code(start).map(Some),
            'p' | 'P' => {
                let name = self.braces();
                if let Some(index) = PROPERTIES.iter().position(|p| *p == name) {
                    set.property(index, c == 'P');
                    return Some(None);
                }
                Say::Property
            }
            c if c.is_ascii_punctuation() || c == ' ' => return Some(Some(c)),
            '1'..='9' | 'k' => Say::Back,
            'A' => Say::Start,
            'z' | 'Z' => Say::End,
            '0' | 'x' | 'f' | 'v' | 'a' | 'e' | 'c' => Say::Control,
            'b' | 'B' => Say::InClass,
            _ => Say::Escape,
        };
        self.fail(start, say)
    }

    /// The text of a `{...}` that follows, or none.
    fn braces(&mut self) -> String {
        let rest = self.rest().strip_prefix('{');
        let Some((text, _)) = rest.and_then(|rest| rest.split_once('}')) else {
            return String::new();
        };
        let text = text.to_owned();
        self.skip(text.len() + 2);
        text
    }

    fn code(&mut self, start: usize) -> Option<char> {
        let digits = if self.peek() == Some('{') {
            self.braces()
        } else {
            let digits = self.rest().get(..4).unwrap_or_default().to_owned();
            self.skip(digits.len());
            digits
        };
        let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
        let code = u32::from_str_radix(&digits, 16).ok().filter(|_| hex);
        match code.and_then(char::from_u32) {
            None => self.fail(start, Say::Code),
            c => c,
        }
    }

    fn class(&mut self, open: usize) -> Option<Size> {
        let mut set = Set::default();
        let not = self.eat("^");
        if self.eat("]") {
            return self.fail(open, Say::Class);
        }
        while !self.eat("]") {
            let start = self.at;
            let Some(low) = self.member(open, &mut set)? else {
                continue;
            };
            let rest = self.rest();
            if !rest.starts_with('-') || rest.starts_with("-]") || rest.len() == 1 {
                set.letter(low, self.re.fold);
                continue;
            }
            self.middle = self.at;
            self.skip(1);
            match self.member(open, &mut set)? {
                Some(high) if low <= high => set.add(low, high),
                Some(_) => return self.fail(start, Say::RangeOrder),
                None => return self.fail(start, Say::RangeEnd),
            }
        }
        self.set(set, not)
    }

    fn member(&mut self, open: usize, set: &mut Set) -> Option<Option<char>> {
        let start = self.at;
        match self.next() {
            None => self.fail_at(open, open + 1, Say::CloseClass),
            Some('\\') => self.escape(start, set),
            Some('[') if self.eat(":") => self.fail(start, Say::Posix),
            c => Some(c),
        }
    }

    fn group(&mut self, open: usize, depth: usize) -> Option<Size> {
        if depth == MAX_DEPTH {
            return self.fail(open, Say::Depth);
        }
        let mut number = None;
        if !self.eat("?:") {
            let group = self.re.groups + 1;
            if self.eat("?") {
                let name = self.name(open)?;
                self.re.names.push((name, group, true));
            }
            if group > MAX_GROUPS {
                return self.fail(open, Say::Groups);
            }
            self.re.groups = group;
            number = Some(2 * group as u16);
            self.put(Op::Save(2 * group as u16));
        }
        let empty = self.choice(depth + 1)?;
        if !self.eat(")") {
            return self.fail_at(open, open + 1, Say::CloseGroup);
        }
        if let Some(number) = number {
            self.put(Op::Save(number + 1));
        }
        Some(match empty {
            true => Size::Nothing,
            false => Size::Characters,
        })
    }

    /// The name of `(?<name>`, with an answer to every other `(?`.
    fn name(&mut self, open: usize) -> Option<String> {
        if self.eat("<=") || self.eat("<!") {
            return self.fail(open, Say::Behind);
        }
        if !self.eat("<") {
            let say = match self.next() {
                Some('=') => Say::Ahead,
                Some('!') => Say::AheadNot,
                Some('>') => Say::Atomic,
                Some('P') => Say::Open,
                Some('-' | 'a'..='z' | 'A'..='Z') => Say::FlagsInside,
                _ => Say::Open,
            };
            return self.fail(open, say);
        }
        let start = self.at;
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let rest = self.rest();
        let name = rest.split(|c| !word(c)).next().unwrap_or_default();
        let name = name.to_owned();
        self.skip(name.len());
        let end = self.at;
        if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || !self.eat(">") {
            return self.fail(start, Say::Name);
        }
        if self.re.names.iter().any(|(other, ..)| *other == name) {
            return self.fail_at(start, end, Say::NameTwice);
        }
        Some(name)
    }

    fn number(&mut self, open: usize) -> Option<Option<usize>> {
        let mut number = None;
        while let Some(digit) = self.peek().and_then(|c| c.to_digit(10)) {
            self.skip(1);
            let more = number.unwrap_or(0) * 10 + digit as usize;
            // Any larger one is as wrong, and cannot overflow.
            number = Some(more.min(MAX_COUNT + 1));
        }
        match number {
            Some(n) if n > MAX_COUNT => self.fail(open, Say::Times),
            number => Some(number),
        }
    }

    /// How often what was read since `first` repeats, and whether it takes as
    /// few as it can.
    fn count(&mut self, size: Size, first: usize) -> Option<Option<Count>> {
        self.space();
        let start = self.at;
        let (least, most) = match self.next() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let least = self.number(start)?;
                self.middle = self.at;
                let comma = self.eat(",");
                let most = if comma { self.number(start)? } else { least };
                if !self.eat("}") || least.is_none() && most.is_none() {
                    return self.fail_at(start, start + 1, Say::BraceOrCount);
                }
                let Some(least) = least else {
                    return self.fail(start, Say::CountStart);
                };
                if most.is_some_and(|most| least > most) {
                    return self.fail(start, Say::CountOrder);
                }
                (least, most)
            }
            _ => {
                self.at = start;
                return Some(None);
            }
        };
        if size == Size::Place {
            return self.fail(first, Say::RepeatPlace);
        }
        let lazy = self.eat("?");
        self.middle = self.at;
        self.space();
        let next = self.at;
        if !lazy && self.eat("+") {
            return self.fail(next, Say::Possessive);
        }
        if matches!(self.peek(), Some('*' | '+' | '?' | '{')) {
            self.skip(1);
            return self.fail(first, Say::RepeatTwice);
        }
        Some(Some((least, most, lazy)))
    }

    /// Repeats the places from number `from` on.
    fn repeat(
        &mut self,
        from: usize,
        least: usize,
        most: Option<usize>,
        lazy: bool,
        nothing: bool,
    ) {
        let body = self.re.ops.split_off(from.min(self.re.ops.len()));
        let copies = match most {
            None => least.saturating_sub(1),
            _ => least,
        };
        // Many copies of nothing are nothing.
        if copies > 0 && body.is_empty() {
            return;
        }
        let mut open = vec![];
        for turn in 0..most.unwrap_or(copies + 1) {
            if self.full {
                return;
            }
            let (more, at) = (turn >= copies, self.re.ops.len());
            if more && (least == 0 || most.is_some()) {
                open.push(at);
                self.put(Op::Done);
            }
            let start = self.re.ops.len();
            body.iter().for_each(|op| self.put(*op));
            if more && most.is_none() {
                let end = self.re.ops.len();
                // The order of the ways is only right when a body that can
                // match nothing runs before the choice.
                self.put(if least > 0 || nothing {
                    split(start.wrapping_sub(end) as u16, 1, lazy)
                } else {
                    Op::Jump(at.wrapping_sub(end) as u16)
                });
            }
        }
        for at in open {
            self.aim(at, Some(lazy));
        }
    }
}

/// The least, the most, and whether as few as possible are taken.
type Count = (usize, Option<usize>, bool);

fn split(first: u16, other: u16, lazy: bool) -> Op {
    match lazy {
        true => Op::Split(other, first),
        false => Op::Split(first, other),
    }
}

impl Regex {
    pub fn new(pattern: &str, flags: &str) -> Result<Self, Fault> {
        let flag = |c: char| flags.bytes().any(|flag| char::from(flag) == c);
        let mut parser = Parser {
            source: pattern,
            at: 0,
            lines: flag('m'),
            dot: flag('s'),
            spaced: flag('x'),
            full: false,
            middle: 0,
            fault: None,
            re: Regex {
                pattern: slashed(pattern),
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
        match parser.whole(flags) {
            Some(()) => {
                parser.re.link();
                Ok(parser.re)
            }
            None => Err(parser.fault.unwrap_or(Fault {
                start: 0,
                middle: 0,
                end: pattern.len(),
                say: Say::Places,
            })),
        }
    }
}

impl Parser<'_> {
    fn whole(&mut self, flags: &str) -> Option<()> {
        for (i, c) in flags.char_indices() {
            let say = match c {
                'i' | 'm' | 's' | 'x' if !flags.chars().take(i).any(|other| other == c) => continue,
                'i' | 'm' | 's' | 'x' => Say::FlagTwice,
                'g' => Say::Global,
                _ => Say::Flag,
            };
            let start = self.source.len() + 1 + i;
            return self.fail_at(start, start + c.len_utf8(), say);
        }
        if self.source.is_empty() {
            return self.fail(0, Say::Empty);
        }
        if self.re.pattern.len() > MAX_PATTERN {
            return self.fail_at(0, self.source.len(), Say::Length);
        }
        self.choice(0)?;
        let at = self.at;
        if self.next().is_some() {
            return self.fail(at, Say::Unclosed);
        }
        self.re.ops.push(Op::Done);
        (!self.full).then_some(())
    }
}

impl Regex {
    /// Where each place goes on, and from where it is reached.
    fn link(&mut self) {
        let count = self.ops.len();
        self.after = vec![0; count.div_ceil(64)];
        let mut ways: Vec<(u16, u16)> = vec![];
        for (at, op) in self.ops.iter_mut().enumerate() {
            let at = at as u16;
            match op {
                Op::Set(_) => mark(&mut self.after, at + 1),
                Op::Split(a, b) => {
                    (*a, *b) = (a.wrapping_add(at), b.wrapping_add(at));
                    ways.extend([(*a, at), (*b, at)]);
                }
                Op::Jump(a) => {
                    *a = a.wrapping_add(at);
                    ways.push((*a, at));
                }
                Op::Save(_) | Op::Look(_) => ways.push((at + 1, at)),
                Op::Done => {}
            }
        }
        // Sorted by where they lead: each place knows where its ways start.
        self.from = vec![0; count + 1];
        for (to, _) in &ways {
            self.from[usize::from(*to)] += 1;
        }
        let mut sum = 0;
        for from in &mut self.from {
            sum += std::mem::replace(from, sum);
        }
        let mut free = self.from.clone();
        self.into = vec![0; ways.len()];
        for (to, at) in ways {
            let slot = &mut free[usize::from(to)];
            self.into[usize::from(*slot)] = at;
            *slot += 1;
        }
    }

    /// `/pattern/flags`, which `read` takes back.
    pub fn text(&self) -> String {
        format!("/{}/{}", self.pattern, self.flags)
    }

    fn op(&self, at: u16) -> Op {
        self.ops[usize::from(at)]
    }

    /// Whether a set has the character. The work of asking is added.
    fn fits(&self, set: u16, c: char, work: &mut Work) -> bool {
        let set = &self.sets[usize::from(set)];
        if !c.is_ascii() {
            work.add(set.cost);
        }
        set.has(c, self.fold)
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
                if again(&mut seen, at, turn) {
                    continue;
                }
                work.add(1);
                match self.op(at) {
                    Op::Set(set) => {
                        if here.is_some_and(|c| self.fits(set, c, &mut work)) {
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
            work.add(1);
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

/// Adds the steps of a `check:` of a type, which the run pays for as it pays
/// for matching. One instruction that checks many values stops here.
pub fn cost(steps: usize) -> Result<(), &'static str> {
    let spent = SPENT.get().saturating_add(steps.saturating_mul(STEP));
    SPENT.set(spent);
    if spent / STEP > crate::room::left() {
        return Err("KS_STEP_LIMIT");
    }
    Ok(())
}

/// Sets what is owed, and gives what was.
pub(crate) fn owe(spent: usize) -> usize {
    SPENT.replace(spent)
}

struct Work(usize);

impl Work {
    fn add(&mut self, more: usize) {
        self.0 = self.0.saturating_add(more);
    }
    fn check(&self) -> Checked<()> {
        if self.0 > MAX_WORK {
            return Err(crate::memory::marked("The pattern took too much work"));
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
    row[usize::from(at / 64)] >> (at % 64) & 1 == 1
}

/// Whether a place was seen in this turn before.
fn again(seen: &mut [usize], at: u16, turn: usize) -> bool {
    std::mem::replace(&mut seen[usize::from(at)], turn) == turn
}

fn mark(row: &mut [u64], at: u16) {
    row[usize::from(at / 64)] |= 1 << (at % 64);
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
        // The end of the text comes before all blocks.
        let last = &mut search.kept[blocks * words..];
        re.row(
            &[],
            None,
            text.chars().next_back(),
            last,
            &mut vec![],
            &mut search.work,
        );
        for block in ((first / BLOCK).min(blocks - 1)..blocks).rev() {
            search.load(block)?;
            let row = search.kept.iter_mut().skip(block * words);
            row.zip(&search.rows)
                .take(words)
                .for_each(|(to, from)| *to = *from);
        }
        Ok(search)
    }

    fn load(&mut self, block: usize) -> Checked<()> {
        let words = self.re.after.len();
        let start = self.starts[block];
        self.block = block;
        let (left, rest) = self.text.split_at(start);
        self.chars.clear();
        self.chars.extend(rest.chars().take(BLOCK));
        self.rows.clear();
        self.rows.resize((self.chars.len() + 1) * words, 0);
        let mut rows = self.rows.chunks_exact_mut(words).rev();
        let mut next = rows.next().unwrap_or_default();
        let kept = self.kept.iter().skip((block + 1) * words);
        next.iter_mut().zip(kept).for_each(|(to, from)| *to = *from);
        let mut stack = vec![];
        let mut chars = self.chars.iter().rev().copied().peekable();
        for row in rows {
            let here = chars.next();
            let before = chars.peek().copied().or_else(|| left.chars().next_back());
            self.re
                .row(next, here, before, row, &mut stack, &mut self.work);
            next = row;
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
            if !bit(&self.rows[row..], at) || again(&mut self.seen, at, self.turn) {
                continue;
            }
            self.work.add(1);
            match self.re.op(at) {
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

    /// The match that `next` moved behind.
    fn value(&self) -> Val {
        // One copy for both maps.
        fn map(items: &mut dyn Iterator<Item = (&str, Val)>) -> Val {
            Val::Map(Shared::new(crate::values::entries(
                items.map(|(k, v)| (k.to_owned(), v)),
            )))
        }
        let group = |n: usize| self.part(self.spans.get(2 * n..2 * n + 2).unwrap_or_default());
        let groups = self.re.names.iter();
        let groups = map(&mut groups.map(|(name, n, _)| (name.as_str(), group(*n))));
        let captures = (0..=self.re.groups).map(group).collect();
        let items = [
            ("text", group(0)),
            ("start", Val::Int(self.start as i64)),
            ("end", Val::Int(self.end().0 as i64)),
            ("groups", groups),
            ("captures", Val::List(Shared::new(captures))),
        ];
        map(&mut items.into_iter())
    }

    fn part(&self, span: &[usize]) -> Val {
        match *span {
            [start, end] if end != NONE => Val::Str(self.text[start..end].into()),
            _ => Val::Null,
        }
    }

    /// The character where the match ended, and whether it is empty. An empty
    /// match has moved one character further.
    fn end(&self) -> (usize, bool) {
        match self.spans[0] == self.spans[1] {
            true => (self.start, true),
            false => (self.at, false),
        }
    }
}

impl Regex {
    /// The places a match can still end from, before `here`.
    fn row(
        &self,
        next: &[u64],
        here: Option<char>,
        before: Option<char>,
        row: &mut [u64],
        stack: &mut Vec<u16>,
        work: &mut Work,
    ) {
        let last = self.ops.len() as u16 - 1;
        mark(row, last);
        stack.push(last);
        work.add(1);
        if let Some(c) = here {
            // The copies of a repeat share one set.
            let mut known = (u16::MAX, false);
            // The place before the 64 of this word.
            let mut first = u16::MAX;
            for (next, after) in next.iter().zip(&self.after) {
                let mut bits = next & after;
                while bits != 0 {
                    let at = first.wrapping_add(bits.trailing_zeros() as u16);
                    bits &= bits - 1;
                    if let Op::Set(set) = self.op(at) {
                        if known.0 != set {
                            known = (set, self.fits(set, c, work));
                        }
                        if known.1 {
                            mark(row, at);
                            stack.push(at);
                        }
                    }
                }
                first = first.wrapping_add(64);
            }
        }
        while let Some(at) = stack.pop() {
            work.add(1);
            let at = usize::from(at);
            for &from in &self.into[self.from[at].into()..self.from[at + 1].into()] {
                if bit(row, from) {
                    continue;
                }
                if let Op::Look(look) = self.op(from)
                    && !look.holds(before, here)
                {
                    continue;
                }
                mark(row, from);
                stack.push(from);
            }
        }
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
        let (end, empty) = search.end();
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
                crate::values::covered()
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
