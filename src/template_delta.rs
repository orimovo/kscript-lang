//! A runtime template kept as what differs from another one. Templates that
//! differ only in the size of their program slot share all but a few KiB, and
//! storing both whole takes the developer setup past its download limit.
//! `build.rs` includes this file to write a difference, the compiler to read it.
#![allow(dead_code)]

/// Differences this close are written as one run: a run has eight bytes of its own.
const GAP: usize = 8;

/// The length of `made`, then each run that differs from `base` as its
/// position, its length and its bytes. Numbers are four bytes, little end first.
pub fn encode(base: &[u8], made: &[u8]) -> Vec<u8> {
    let differs = |i: usize| base.get(i) != Some(&made[i]);
    let mut delta = number(made.len()).to_vec();
    let mut at = 0;
    while at < made.len() {
        if !differs(at) {
            at += 1;
            continue;
        }
        let mut end = at + 1;
        let mut next = end;
        while next < made.len() && next - end < GAP {
            if differs(next) {
                end = next + 1;
            }
            next += 1;
        }
        delta.extend(number(at));
        delta.extend(number(end - at));
        delta.extend_from_slice(&made[at..end]);
        at = end;
    }
    delta
}

/// The template that `encode` was given as `made`. Both inputs are parts of
/// the compiler, so a delta that does not fit `base` is a fault in it.
pub fn apply(base: &[u8], delta: &[u8]) -> Vec<u8> {
    let read = |bytes: &[u8]| u32::from_le_bytes(bytes.try_into().unwrap()) as usize;
    let (length, mut runs) = delta.split_at(4);
    let mut made = base.to_vec();
    made.resize(read(length), 0);
    while !runs.is_empty() {
        let (head, rest) = runs.split_at(8);
        let (at, count) = (read(&head[..4]), read(&head[4..]));
        let (bytes, rest) = rest.split_at(count);
        made[at..at + count].copy_from_slice(bytes);
        runs = rest;
    }
    made
}

fn number(n: usize) -> [u8; 4] {
    u32::try_from(n)
        .expect("a template under 4 GiB")
        .to_le_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_is_made_again_from_its_base_and_delta() {
        let base: Vec<u8> = (0..4000u32).map(|n| (n % 251) as u8).collect();
        let mut near = base.clone();
        for at in [0, 1, 9, 2000, 3999] {
            near[at] ^= 0xff;
        }
        let longer = [near.as_slice(), &[7; 300]].concat();
        let shorter = near[..100].to_vec();
        for made in [&base, &near, &longer, &shorter, &Vec::new()] {
            assert_eq!(&apply(&base, &encode(&base, made)), made);
        }
        assert_eq!(encode(&base, &base).len(), 4);
        assert!(encode(&base, &near).len() < 64);
    }
}
