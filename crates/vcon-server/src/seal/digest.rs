// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors
//! SHA-384, and fixed-length bytes written in JSON as lower-case hex.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A SHA-384 computed piece by piece.
pub struct Sha384(aws_lc_rs::digest::Context);

impl Sha384 {
    /// The length of the hash, in bytes.
    pub const LEN: usize = 48;

    /// A hash of nothing yet.
    #[must_use]
    pub fn new() -> Sha384 {
        Sha384(aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA384))
    }

    /// Adds `bytes`.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// The hash of everything added.
    #[must_use]
    pub fn finish(self) -> Hex<48> {
        let mut out = [0; Sha384::LEN];
        out.copy_from_slice(self.0.finish().as_ref());
        Hex(out)
    }

    /// The hash of `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Hex<48> {
        let mut hash = Sha384::new();
        hash.update(bytes);
        hash.finish()
    }
}

impl Default for Sha384 {
    fn default() -> Sha384 {
        Sha384::new()
    }
}

impl fmt::Debug for Sha384 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sha384")
    }
}

/// Public bytes of a fixed length: an id or a hash. In text and JSON they
/// are lower-case hex, and no other spelling is read.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hex<const N: usize>(pub [u8; N]);

impl<const N: usize> Hex<N> {
    /// The bytes `text` spells, or None.
    #[must_use]
    pub fn parse(text: &str) -> Option<Hex<N>> {
        crate::ids::unhex(text).map(Hex)
    }
}

impl<const N: usize> fmt::Display for Hex<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl<const N: usize> fmt::Debug for Hex<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl<const N: usize> Serialize for Hex<N> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de, const N: usize> Deserialize<'de> for Hex<N> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Hex<N>, D::Error> {
        let text = String::deserialize(from)?;
        Hex::parse(&text).ok_or_else(|| {
            serde::de::Error::custom(format_args!("not {} lower-case hex digits", 2 * N))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FIPS 180-4's example "abc".
    #[test]
    fn sha384_of_abc_is_the_published_one() {
        assert_eq!(
            Sha384::of(b"abc").to_string(),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7",
            "NIST's example value"
        );
    }

    #[test]
    fn a_hash_of_pieces_is_the_hash_of_the_whole() {
        let mut hash = Sha384::new();
        hash.update(b"a");
        hash.update(b"");
        hash.update(b"bc");
        assert_eq!(hash.finish(), Sha384::of(b"abc"), "the pieces do not show");
    }

    #[test]
    fn hex_is_read_only_as_it_is_written() {
        assert_eq!(Hex::parse("00ff"), Some(Hex([0u8, 255])), "lower case");
        for bad in ["00FF", "00f", "00ff0", "", "0x0f", "00f ", "+0ff"] {
            assert_eq!(Hex::<2>::parse(bad), None, "{bad:?} is refused");
        }
    }
}
