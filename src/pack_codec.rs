// Compact storage for the runtime sources that standalone builds compile.
// `build.rs` includes this file to encode them. The compiler decodes them.
// Format: three length bytes, 512 nibbles of literal/length code lengths,
// 256 nibbles of distance code lengths, then a bit stream. Codes are
// canonical and MSB first. Symbols below 256 are literal bytes. Symbol
// `256 + n` copies `n + 4` bytes from a distance whose high byte follows as
// a second symbol and whose low byte follows as eight raw bits.
#![allow(dead_code)]

const MIN_MATCH: usize = 4;
const HEADER: usize = 3 + 256 + 128;

/// Remove whole-line comments, blank lines, the blanks around each line and the
/// tests at the end. No source that is packed has a text that goes over a line
/// without a backslash.
pub fn strip(source: &str) -> String {
    let code = match source.rsplit_once("\n#[cfg(test)]\nmod tests {") {
        Some((code, _)) => code,
        None => source,
    };
    let mut out = String::with_capacity(code.len());
    for line in code.lines() {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with("//") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// Largest output `decode` accepts. The header holds three length bytes.
const MAX_OUTPUT: usize = 1 << 22;

/// Decode a stream. Corrupt, truncated or oversized input returns an error:
/// the output never exceeds the declared length, the declared length never
/// exceeds `MAX_OUTPUT`, and every read is bounds checked.
pub fn decode(packed: &[u8]) -> Result<Vec<u8>, &'static str> {
    if packed.len() < HEADER {
        return Err("truncated header");
    }
    let total = usize::from(packed[0]) | usize::from(packed[1]) << 8 | usize::from(packed[2]) << 16;
    if total > MAX_OUTPUT {
        return Err("declared length too large");
    }
    let lengths = |from: usize, count: usize| -> Vec<u8> {
        (from..from + count)
            .map(|i| (packed[3 + i / 2] >> (4 * (i % 2))) & 15)
            .collect()
    };
    let literals = Table::new(&lengths(0, 512));
    let distances = Table::new(&lengths(512, 256));
    let mut bits = Bits {
        data: &packed[HEADER..],
        at: 0,
    };
    // Grow with the real output: a lying header cannot reserve memory.
    let mut out = Vec::with_capacity(total.min(packed.len().saturating_mul(8)));
    while out.len() < total {
        let symbol = literals.read(&mut bits)?;
        if symbol < 256 {
            out.push(symbol as u8);
        } else {
            let high = distances.read(&mut bits)?;
            let distance = high << 8 | bits.take(8)?;
            let length = symbol - 256 + MIN_MATCH;
            if distance == 0 || distance > out.len() || length > total - out.len() {
                return Err("invalid copy");
            }
            let start = out.len() - distance;
            for i in 0..length {
                out.push(out[start + i]);
            }
        }
    }
    Ok(out)
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<usize, &'static str> {
        let byte = self.data.get(self.at / 8).ok_or("truncated stream")?;
        self.at += 1;
        Ok(usize::from(byte >> ((self.at - 1) % 8)) & 1)
    }

    fn take(&mut self, count: usize) -> Result<usize, &'static str> {
        (0..count).try_fold(0, |value, _| Ok(value << 1 | self.bit()?))
    }
}

struct Table {
    counts: [usize; 16],
    symbols: Vec<usize>,
}

impl Table {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0; 16];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        counts[0] = 0;
        // Shortest code first, then by symbol, without a sort.
        let mut symbols = Vec::with_capacity(lengths.len());
        for length in 1..16 {
            symbols.extend((0..lengths.len()).filter(|&s| usize::from(lengths[s]) == length));
        }
        Self { counts, symbols }
    }

    fn read(&self, bits: &mut Bits) -> Result<usize, &'static str> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for length in 1..16 {
            code |= bits.bit()?;
            let count = self.counts[length];
            if code < first + count {
                return self
                    .symbols
                    .get(index + code - first)
                    .copied()
                    .ok_or("invalid code");
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid code")
    }
}

// Encoder, used only by build.rs.
enum Token {
    Literal(u8),
    Copy { length: usize, distance: usize },
}

// For each place the copies to choose from. Each is longer than the one before
// it, and comes from as near as it can.
fn copies(bytes: &[u8]) -> Vec<Vec<(usize, usize)>> {
    let mut chains: std::collections::HashMap<&[u8], Vec<usize>> = Default::default();
    let mut copies = vec![vec![]; bytes.len()];
    for (i, key) in bytes.windows(MIN_MATCH).enumerate() {
        let chain = chains.entry(key).or_default();
        let mut best = MIN_MATCH - 1;
        for &p in chain.iter().rev().take(1024) {
            if i - p > 65535 || best == 255 + MIN_MATCH {
                break;
            }
            if bytes.get(i + best) != Some(&bytes[p + best]) {
                continue;
            }
            let length = bytes[p..]
                .iter()
                .zip(&bytes[i..])
                .take(255 + MIN_MATCH)
                .take_while(|(a, b)| a == b)
                .count();
            if length > best {
                best = length;
                copies[i].push((length, i - p));
            }
        }
        chain.push(i);
    }
    copies
}

// The way through the text that takes the fewest bits. What a symbol costs is
// a guess at first, then what the round before gave it.
fn parse(bytes: &[u8]) -> Vec<Token> {
    let copies = copies(bytes);
    let (mut literals, mut distances) = (vec![8; 512], vec![5; 256]);
    let mut tokens = Vec::new();
    for _ in 0..4 {
        let price = |lengths: &[u8], symbol: usize| match lengths[symbol] {
            0 => 15,
            bits => usize::from(bits),
        };
        let mut bits = vec![0; bytes.len() + 1];
        let mut steps = vec![(1, 0); bytes.len()];
        for i in (0..bytes.len()).rev() {
            bits[i] = price(&literals, usize::from(bytes[i])) + bits[i + 1];
            let mut length = MIN_MATCH;
            for &(longest, distance) in &copies[i] {
                let from = price(&distances, distance >> 8) + 8;
                while length <= longest {
                    let symbol = 256 + length - MIN_MATCH;
                    let sum = price(&literals, symbol) + from + bits[i + length];
                    if sum < bits[i] {
                        bits[i] = sum;
                        steps[i] = (length, distance);
                    }
                    length += 1;
                }
            }
        }
        tokens.clear();
        let mut i = 0;
        while i < bytes.len() {
            let (length, distance) = steps[i];
            tokens.push(match distance {
                0 => Token::Literal(bytes[i]),
                _ => Token::Copy { length, distance },
            });
            i += length;
        }
        (literals, distances) = token_lengths(&tokens);
    }
    tokens
}

// The code lengths of the literals and copies, and of the distances.
fn token_lengths(tokens: &[Token]) -> (Vec<u8>, Vec<u8>) {
    let mut literals = vec![0; 512];
    let mut distances = vec![0; 256];
    for token in tokens {
        match *token {
            Token::Literal(byte) => literals[usize::from(byte)] += 1,
            Token::Copy { length, distance } => {
                literals[256 + length - MIN_MATCH] += 1;
                distances[distance >> 8] += 1;
            }
        }
    }
    (code_lengths(&literals), code_lengths(&distances))
}

// Code lengths of at most 15 bits. A flatter distribution is retried
// until the longest code fits.
fn code_lengths(frequencies: &[usize]) -> Vec<u8> {
    let mut scaled = frequencies.to_vec();
    loop {
        let mut nodes: Vec<(usize, Vec<usize>)> = (0..scaled.len())
            .filter(|&s| scaled[s] > 0)
            .map(|s| (scaled[s], vec![s]))
            .collect();
        let mut lengths = vec![0u8; scaled.len()];
        if nodes.len() == 1 {
            lengths[nodes[0].1[0]] = 1;
            return lengths;
        }
        while nodes.len() > 1 {
            nodes.sort_by_key(|(weight, symbols)| (std::cmp::Reverse(*weight), symbols[0]));
            let (a, mut symbols) = nodes.pop().unwrap();
            let (b, other) = nodes.pop().unwrap();
            symbols.extend(other);
            for &s in &symbols {
                lengths[s] += 1;
            }
            nodes.push((a + b, symbols));
        }
        if lengths.iter().all(|&l| l <= 15) {
            return lengths;
        }
        for weight in &mut scaled {
            if *weight > 0 {
                *weight = (*weight).div_ceil(2);
            }
        }
    }
}

fn codes(lengths: &[u8]) -> Vec<(usize, u8)> {
    let mut order: Vec<usize> = (0..lengths.len()).filter(|&s| lengths[s] > 0).collect();
    order.sort_by_key(|&s| (lengths[s], s));
    let mut codes = vec![(0, 0); lengths.len()];
    let (mut code, mut previous) = (0usize, 0u8);
    for s in order {
        code <<= lengths[s] - previous;
        previous = lengths[s];
        codes[s] = (code, lengths[s]);
        code += 1;
    }
    codes
}

pub fn encode(bytes: &[u8]) -> Vec<u8> {
    // Fail the build, not the shipped compiler, when the sources outgrow the format.
    assert!(
        bytes.len() <= MAX_OUTPUT,
        "runtime sources exceed the pack limit"
    );
    let tokens = parse(bytes);
    let (literal_lengths, distance_lengths) = token_lengths(&tokens);
    let (literal_codes, distance_codes) = (codes(&literal_lengths), codes(&distance_lengths));
    let mut out = vec![
        bytes.len() as u8,
        (bytes.len() >> 8) as u8,
        (bytes.len() >> 16) as u8,
    ];
    out.resize(HEADER, 0);
    for (i, &length) in literal_lengths.iter().chain(&distance_lengths).enumerate() {
        out[3 + i / 2] |= length << (4 * (i % 2));
    }
    let mut at = 0;
    let mut put = |out: &mut Vec<u8>, value: usize, count: u8| {
        for shift in (0..count).rev() {
            if at % 8 == 0 {
                out.push(0);
            }
            *out.last_mut().unwrap() |= (((value >> shift) & 1) as u8) << (at % 8);
            at += 1;
        }
    };
    for token in tokens {
        match token {
            Token::Literal(byte) => {
                let (code, length) = literal_codes[usize::from(byte)];
                put(&mut out, code, length);
            }
            Token::Copy { length, distance } => {
                let (code, bits) = literal_codes[256 + length - MIN_MATCH];
                put(&mut out, code, bits);
                let (code, bits) = distance_codes[distance >> 8];
                put(&mut out, code, bits);
                put(&mut out, distance & 255, 8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<u8> {
        let mut text = Vec::new();
        for i in 0..400 {
            text.extend(format!("fn f{i}() -> u8 {{ {} }}\n", i % 7).bytes());
        }
        text.extend(std::iter::repeat_n(b'a', 1000));
        text.push(0);
        text.extend(b"unique tail \xe2\x9c\x93");
        text
    }

    #[test]
    fn round_trips_text_with_long_and_overlapping_copies() {
        let text = sample();
        let packed = encode(&text);
        assert_eq!(decode(&packed).unwrap(), text);
        assert!(packed.len() < text.len() / 2);
    }

    #[test]
    fn round_trips_every_embedded_source_alone_and_together() {
        let files = [
            include_str!("values.rs"),
            include_str!("domain.rs"),
            include_str!("version.rs"),
            include_str!("email.rs"),
            include_str!("gc.rs"),
            include_str!("refinement.rs"),
            include_str!("runtime.rs"),
        ];
        for file in files {
            for text in [file.as_bytes().to_vec(), strip(file).into_bytes()] {
                assert_eq!(decode(&encode(&text)).unwrap(), text);
            }
        }
        let joined = files.map(strip).join("\0").into_bytes();
        assert_eq!(decode(&encode(&joined)).unwrap(), joined);
    }

    #[test]
    fn round_trips_degenerate_inputs() {
        for text in [
            &b""[..],
            b"a",
            b"aaaa",
            &[0u8; 5000],
            &(0..=255).collect::<Vec<u8>>(),
        ] {
            assert_eq!(decode(&encode(text)).unwrap(), text);
        }
    }

    // Deterministic xorshift so a failure reproduces.
    fn next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    #[test]
    fn corrupt_input_returns_a_result_and_stays_bounded() {
        let text = sample();
        let valid = encode(&text);
        let mut state = 0x9e37_79b9_7f4a_7c15;
        for round in 0..20_000 {
            let mut input = valid.clone();
            match round % 4 {
                0 => input.truncate(next(&mut state) as usize % (input.len() + 1)),
                1 => {
                    for _ in 0..1 + next(&mut state) % 8 {
                        let at = next(&mut state) as usize % input.len();
                        input[at] ^= 1 << (next(&mut state) % 8);
                    }
                }
                2 => {
                    // A lying length with an otherwise valid stream.
                    input[2] = next(&mut state) as u8;
                    input[1] = next(&mut state) as u8;
                }
                _ => {
                    input = (0..next(&mut state) as usize % 2048)
                        .map(|_| next(&mut state) as u8)
                        .collect();
                }
            }
            if let Ok(out) = decode(&input) {
                let declared = input
                    .get(..3)
                    .map(|h| usize::from(h[0]) | usize::from(h[1]) << 8 | usize::from(h[2]) << 16);
                assert_eq!(Some(out.len()), declared);
            }
        }
    }

    #[test]
    fn rejects_oversized_declared_length_and_bad_copies() {
        assert!(decode(&[]).is_err());
        let mut huge = encode(b"abcabcabc");
        huge[2] = 0xff;
        assert_eq!(decode(&huge), Err("declared length too large"));
        // Every symbol length zero: no code can be read.
        let mut empty = vec![0; HEADER];
        empty[0] = 1;
        assert!(decode(&empty).is_err());
    }

    #[test]
    fn strip_keeps_code_and_drops_comments_and_tests() {
        assert_eq!(
            strip("// a\nfn f() {  \n\n    // b\n    x // c\n}\n\n#[cfg(test)]\nmod tests {\n}\n"),
            "fn f() {\nx // c\n}\n"
        );
    }
}
