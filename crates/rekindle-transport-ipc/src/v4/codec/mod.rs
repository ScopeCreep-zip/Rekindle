//! Layer 2: Codec — encode/decode between wire bytes and domain types.
//!
//! Every byte offset lives here or in `wire/`. No other module
//! reads or writes raw bytes at numeric offsets.

pub mod envelope;
pub mod header;
pub mod aead;
pub mod channel;
pub mod stream;
pub mod datagram;
pub mod audit;
pub mod streaming;

// ── The one codec error and reader ────────────────────────────────
//
// Every frame payload decodes through `decode_exact`: each field is read
// from a `Reader`, which refuses a payload that ends early, and the decode
// is refused when bytes remain after the last field. Every variable-length
// field is written through `write_u32_len` / `write_u16_len`, which refuse
// a field too long for its length prefix instead of panicking.

/// Why a frame payload does not decode or encode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// The payload ended inside `field`: it needs `needed` bytes and
    /// `remaining` are left.
    Truncated { field: &'static str, needed: usize, remaining: usize },
    /// `remaining` bytes follow the last field.
    Trailing { remaining: usize },
    /// A reserved field is not zero.
    ReservedNonZero { field: &'static str },
    /// `field` holds a value outside its domain.
    Invalid { field: &'static str, value: u64 },
    /// A text field is not UTF-8.
    InvalidUtf8 { field: &'static str },
    /// `field` is `len` long, more than its length prefix or its type
    /// carries.
    TooLong { field: &'static str, len: usize },
}

/// The text a refusal or an error carries for whoever is told why: UTF-8,
/// at most [`Detail::MAX`] bytes. Longer text is cut at a character
/// boundary when the detail is made, so a frame carrying one always
/// encodes, and a decoded one is never longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Detail<'a>(&'a str);

impl<'a> Detail<'a> {
    /// The most bytes a detail carries.
    pub const MAX: usize = 1024;

    /// `text`, or as much of its start as a detail carries.
    #[must_use]
    pub fn of(text: &'a str) -> Self {
        let mut end = text.len().min(Self::MAX);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Self(&text[..end])
    }

    #[must_use]
    pub fn as_str(self) -> &'a str {
        self.0
    }

    /// The length prefix: a detail's length fits it by `MAX`.
    fn len_prefix(self) -> [u8; 4] {
        u32::try_from(self.0.len()).expect("a detail is at most Detail::MAX bytes").to_le_bytes()
    }
}

impl std::fmt::Display for Detail<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

/// The bytes of one hash in a [`HashList`].
pub const HASH_LEN: usize = 32;

/// A list of 32-byte hashes as a frame carries it: the hashes end to end.
/// It borrows either way, the frame it was decoded from or the sender's
/// own array, so neither side allocates for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HashList<'a>(&'a [u8]);

impl<'a> HashList<'a> {
    /// The list of `hashes`.
    #[must_use]
    pub fn of(hashes: &'a [[u8; HASH_LEN]]) -> Self {
        Self(hashes.as_flattened())
    }

    /// How many hashes the list holds.
    #[must_use]
    pub fn len(self) -> usize {
        self.0.len() / HASH_LEN
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    /// The hashes, in order.
    pub fn iter(self) -> impl ExactSizeIterator<Item = [u8; HASH_LEN]> + 'a {
        self.0.chunks_exact(HASH_LEN).map(|hash| hash.try_into().expect("chunks of HASH_LEN bytes"))
    }

    /// The list's bytes, as a frame carries them.
    #[must_use]
    pub fn as_bytes(self) -> &'a [u8] {
        self.0
    }
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated { field, needed, remaining } => {
                write!(f, "payload ends inside {field}: needs {needed} bytes, {remaining} left")
            }
            Self::Trailing { remaining } => write!(f, "{remaining} bytes follow the last field"),
            Self::ReservedNonZero { field } => write!(f, "reserved {field} is not zero"),
            Self::Invalid { field, value } => write!(f, "{field} holds an invalid value {value}"),
            Self::InvalidUtf8 { field } => write!(f, "{field} is not UTF-8"),
            Self::TooLong { field, len } => write!(f, "{field} is {len} bytes, too long for its length prefix"),
        }
    }
}

impl std::error::Error for CodecError {}

/// A cursor over a payload, read field by field.
#[derive(Debug)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// The next `n` bytes, as `field`.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer remain.
    pub fn bytes(&mut self, field: &'static str, n: usize) -> Result<&'a [u8], CodecError> {
        if self.rest.len() < n {
            return Err(CodecError::Truncated { field, needed: n, remaining: self.rest.len() });
        }
        let (taken, rest) = self.rest.split_at(n);
        self.rest = rest;
        Ok(taken)
    }

    /// The next `N` bytes as an array.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer remain.
    pub fn array<const N: usize>(&mut self, field: &'static str) -> Result<[u8; N], CodecError> {
        let bytes = self.bytes(field, N)?;
        Ok(bytes.try_into().expect("bytes returned N bytes"))
    }

    /// # Errors
    ///
    /// `Truncated` when no byte remains.
    pub fn u8(&mut self, field: &'static str) -> Result<u8, CodecError> {
        Ok(self.array::<1>(field)?[0])
    }

    /// A little-endian `u16`.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer than 2 bytes remain.
    pub fn u16(&mut self, field: &'static str) -> Result<u16, CodecError> {
        Ok(u16::from_le_bytes(self.array(field)?))
    }

    /// A little-endian `u32`.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer than 4 bytes remain.
    pub fn u32(&mut self, field: &'static str) -> Result<u32, CodecError> {
        Ok(u32::from_le_bytes(self.array(field)?))
    }

    /// A little-endian `u64`.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer than 8 bytes remain.
    pub fn u64(&mut self, field: &'static str) -> Result<u64, CodecError> {
        Ok(u64::from_le_bytes(self.array(field)?))
    }

    /// A clearance byte.
    ///
    /// # Errors
    ///
    /// `Truncated`, or `Invalid` for an unknown clearance.
    pub fn clearance(&mut self, field: &'static str) -> Result<crate::v4::wire::clearance::Clearance, CodecError> {
        let byte = self.u8(field)?;
        crate::v4::wire::clearance::Clearance::try_from(byte)
            .map_err(|_| CodecError::Invalid { field, value: u64::from(byte) })
    }

    /// An AEAD algorithm byte.
    ///
    /// # Errors
    ///
    /// `Truncated`, or `Invalid` for a byte naming no algorithm.
    pub fn aead(&mut self, field: &'static str) -> Result<aead::AeadAlgorithm, CodecError> {
        let byte = self.u8(field)?;
        aead::from_wire_code(byte).ok_or(CodecError::Invalid { field, value: u64::from(byte) })
    }

    /// A `u32` failure code. Every value is one (`wire::failure`): a frame
    /// is not refused for a code this end has no name for.
    ///
    /// # Errors
    ///
    /// `Truncated`.
    pub fn failure_code(&mut self, field: &'static str) -> Result<crate::v4::wire::failure::FailureCode, CodecError> {
        self.u32(field).map(crate::v4::wire::failure::FailureCode::from)
    }

    /// A 16-byte UUID.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer than 16 bytes remain.
    pub fn uuid(&mut self, field: &'static str) -> Result<uuid::Uuid, CodecError> {
        Ok(uuid::Uuid::from_bytes(self.array(field)?))
    }

    /// `n` reserved bytes, which must be zero.
    ///
    /// # Errors
    ///
    /// `Truncated`, or `ReservedNonZero` when any is set.
    pub fn reserved(&mut self, field: &'static str, n: usize) -> Result<(), CodecError> {
        if self.bytes(field, n)?.iter().any(|byte| *byte != 0) {
            return Err(CodecError::ReservedNonZero { field });
        }
        Ok(())
    }

    /// A length read earlier (`len`) as a `usize`, then that many bytes.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer remain.
    pub fn sized(&mut self, field: &'static str, len: u64) -> Result<&'a [u8], CodecError> {
        let len = usize::try_from(len).map_err(|_| CodecError::Invalid { field, value: len })?;
        self.bytes(field, len)
    }

    /// `len` bytes of UTF-8 text.
    ///
    /// # Errors
    ///
    /// `Truncated`, or `InvalidUtf8`.
    pub fn text(&mut self, field: &'static str, len: u64) -> Result<&'a str, CodecError> {
        std::str::from_utf8(self.sized(field, len)?).map_err(|_| CodecError::InvalidUtf8 { field })
    }

    /// `len` bytes of a [`Detail`].
    ///
    /// # Errors
    ///
    /// `TooLong` beyond `Detail::MAX`, `Truncated`, or `InvalidUtf8`.
    pub fn detail(&mut self, field: &'static str, len: u32) -> Result<Detail<'a>, CodecError> {
        let len = u64::from(len);
        if len > Detail::MAX as u64 {
            return Err(CodecError::TooLong { field, len: usize::try_from(len).unwrap_or(usize::MAX) });
        }
        self.text(field, len).map(Detail)
    }

    /// `count` hashes of `field`, left where they lie.
    ///
    /// # Errors
    ///
    /// `Truncated` when fewer remain.
    pub fn hashes(&mut self, field: &'static str, count: u32) -> Result<HashList<'a>, CodecError> {
        self.sized(field, u64::from(count) * HASH_LEN as u64).map(HashList)
    }

    /// A wire `count` of `element_len`-byte elements of `field`, checked to
    /// fit in the bytes left before anything is allocated for them.
    ///
    /// # Errors
    ///
    /// `Truncated` when the elements cannot fit.
    fn count(&mut self, field: &'static str, count: u64, element_len: usize) -> Result<usize, CodecError> {
        let fits = usize::try_from(count)
            .ok()
            .filter(|count| count.checked_mul(element_len).is_some_and(|len| len <= self.rest.len()));
        fits.ok_or(CodecError::Truncated {
            field,
            needed: usize::try_from(count).unwrap_or(usize::MAX).saturating_mul(element_len),
            remaining: self.rest.len(),
        })
    }

    /// `count` elements of `field`, each at least `element_len` bytes, read
    /// with `read` once the count is checked to fit.
    ///
    /// # Errors
    ///
    /// `Truncated` when the count cannot fit, or what `read` returns.
    pub fn repeated<T>(
        &mut self,
        field: &'static str,
        count: u64,
        element_len: usize,
        mut read: impl FnMut(&mut Self) -> Result<T, CodecError>,
    ) -> Result<Vec<T>, CodecError> {
        let count = self.count(field, count, element_len)?;
        let mut elements = Vec::with_capacity(count);
        for _ in 0..count {
            elements.push(read(self)?);
        }
        Ok(elements)
    }

    /// Every byte not yet read, for a field that runs to the end.
    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.rest)
    }

    /// The bytes not yet read.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.rest.len()
    }
}

/// Decode a whole payload with `read`, refusing bytes left after it.
///
/// # Errors
///
/// What `read` returns, or `Trailing` when bytes remain.
pub fn decode_exact<'a, T>(
    payload: &'a [u8],
    read: impl FnOnce(&mut Reader<'a>) -> Result<T, CodecError>,
) -> Result<T, CodecError> {
    let mut reader = Reader { rest: payload };
    let value = read(&mut reader)?;
    match reader.remaining() {
        0 => Ok(value),
        remaining => Err(CodecError::Trailing { remaining }),
    }
}

/// Append a failure code's wire value.
pub(crate) fn write_failure_code(buf: &mut Vec<u8>, code: crate::v4::wire::failure::FailureCode) {
    buf.extend_from_slice(&u32::from(code).to_le_bytes());
}

/// Append a detail's `u32` length prefix.
pub(crate) fn write_detail_len(buf: &mut Vec<u8>, detail: Detail<'_>) {
    buf.extend_from_slice(&detail.len_prefix());
}

/// Append `len` as a little-endian `u32` length prefix of `field`.
///
/// # Errors
///
/// `TooLong` when `len` exceeds `u32::MAX`.
pub(crate) fn write_u32_len(buf: &mut Vec<u8>, field: &'static str, len: usize) -> Result<(), CodecError> {
    let len = u32::try_from(len).map_err(|_| CodecError::TooLong { field, len })?;
    buf.extend_from_slice(&len.to_le_bytes());
    Ok(())
}

/// Append `len` as a little-endian `u16` length prefix of `field`.
///
/// # Errors
///
/// `TooLong` when `len` exceeds `u16::MAX`.
pub(crate) fn write_u16_len(buf: &mut Vec<u8>, field: &'static str, len: usize) -> Result<(), CodecError> {
    let len = u16::try_from(len).map_err(|_| CodecError::TooLong { field, len })?;
    buf.extend_from_slice(&len.to_le_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_is_read_exactly() {
        let payload = [1, 0, 2, 0, 0, 0, 0xAA];
        let decoded = decode_exact(&payload, |r| Ok((r.u16("a")?, r.u32("b")?, r.u8("c")?)));
        assert_eq!(decoded, Ok((1, 2, 0xAA)));
        assert_eq!(
            decode_exact(&payload, |r| r.u32("a")),
            Err(CodecError::Trailing { remaining: 3 })
        );
        assert_eq!(
            decode_exact(&payload[..3], |r| r.u32("a")),
            Err(CodecError::Truncated { field: "a", needed: 4, remaining: 3 })
        );
    }

    #[test]
    fn reserved_bytes_and_text_are_checked() {
        assert_eq!(decode_exact(&[0, 1], |r| r.reserved("pad", 2)), Err(CodecError::ReservedNonZero { field: "pad" }));
        assert_eq!(decode_exact(&[0xFF], |r| r.text("name", 1)), Err(CodecError::InvalidUtf8 { field: "name" }));
        assert_eq!(decode_exact(b"ok", |r| r.text("name", 2)), Ok("ok"));
    }

    #[test]
    fn a_detail_is_cut_at_a_character_boundary_and_a_longer_one_is_refused() {
        assert_eq!(Detail::of("why").as_str(), "why");
        // A two-byte character straddling the bound is left out whole.
        let long = format!("{}é", "a".repeat(Detail::MAX - 1));
        assert_eq!(Detail::of(&long).as_str(), &long[..Detail::MAX - 1]);

        let within = "b".repeat(Detail::MAX);
        let len = u32::try_from(within.len()).unwrap();
        assert_eq!(decode_exact(within.as_bytes(), |r| r.detail("detail", len)).map(Detail::as_str), Ok(within.as_str()));
        assert_eq!(
            decode_exact(long.as_bytes(), |r| r.detail("detail", len + 1)),
            Err(CodecError::TooLong { field: "detail", len: Detail::MAX + 1 })
        );
    }

    #[test]
    fn an_oversize_length_is_refused_not_panicked() {
        let mut buf = Vec::new();
        assert_eq!(
            write_u16_len(&mut buf, "topic", usize::from(u16::MAX) + 1),
            Err(CodecError::TooLong { field: "topic", len: usize::from(u16::MAX) + 1 })
        );
        assert_eq!(buf, [0u8; 0]);
    }
}
