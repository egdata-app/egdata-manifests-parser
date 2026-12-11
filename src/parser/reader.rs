//! Zero-copy, bounds-checked slice reader for Unreal Engine binary manifests.

use uuid::Uuid;

use crate::error::ManifestError;

/// Maximum byte length allowed for a single UE `FString` (16 MiB).
pub const MAX_FSTRING_BYTES: usize = 16 * 1024 * 1024;

/// Zero-copy cursor over `&[u8]` with overflow-checked bounds and UE primitive helpers.
#[derive(Debug, Clone)]
pub struct SliceReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    /// Creates a new `SliceReader` starting at offset `0`.
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Returns the current byte offset within this slice.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Returns the total length of the underlying slice.
    pub fn len(&self) -> usize {
        self.data.len()
    }

    /// Returns the number of unread bytes remaining.
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// Returns `true` when no unread bytes remain.
    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    /// Borrows `len` bytes and advances the cursor, or returns `UnexpectedEof`.
    pub fn read_slice(&mut self, len: usize) -> Result<&'a [u8], ManifestError> {
        let end = self.pos.checked_add(len).ok_or_else(|| {
            ManifestError::Invalid(format!(
                "read length overflow at offset {} (len={})",
                self.pos, len
            ))
        })?;
        if end > self.data.len() {
            return Err(ManifestError::UnexpectedEof(format!(
                "needed {} bytes at offset {}, only {} remaining",
                len,
                self.pos,
                self.remaining()
            )));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    /// Slices out a bounded sub-section without copying and advances the outer cursor past it.
    pub fn sub_reader(&mut self, len: usize) -> Result<SliceReader<'a>, ManifestError> {
        let slice = self.read_slice(len)?;
        Ok(SliceReader::new(slice))
    }

    /// Skips `len` bytes forward.
    pub fn skip(&mut self, len: usize) -> Result<(), ManifestError> {
        self.read_slice(len)?;
        Ok(())
    }

    /// Reads an unsigned 8-bit integer.
    pub fn u8(&mut self) -> Result<u8, ManifestError> {
        Ok(self.read_slice(1)?[0])
    }

    /// Reads a boolean encoded as a non-zero byte.
    pub fn bool(&mut self) -> Result<bool, ManifestError> {
        Ok(self.u8()? != 0)
    }

    /// Reads a little-endian signed 32-bit integer.
    pub fn i32(&mut self) -> Result<i32, ManifestError> {
        let b: [u8; 4] = self
            .read_slice(4)?
            .try_into()
            .expect("read_slice(4) returns 4 bytes");
        Ok(i32::from_le_bytes(b))
    }

    /// Reads a little-endian unsigned 32-bit integer.
    pub fn u32(&mut self) -> Result<u32, ManifestError> {
        let b: [u8; 4] = self
            .read_slice(4)?
            .try_into()
            .expect("read_slice(4) returns 4 bytes");
        Ok(u32::from_le_bytes(b))
    }

    /// Reads a little-endian signed 64-bit integer.
    pub fn i64(&mut self) -> Result<i64, ManifestError> {
        let b: [u8; 8] = self
            .read_slice(8)?
            .try_into()
            .expect("read_slice(8) returns 8 bytes");
        Ok(i64::from_le_bytes(b))
    }

    /// Reads a little-endian unsigned 64-bit integer.
    pub fn u64(&mut self) -> Result<u64, ManifestError> {
        let b: [u8; 8] = self
            .read_slice(8)?
            .try_into()
            .expect("read_slice(8) returns 8 bytes");
        Ok(u64::from_le_bytes(b))
    }

    /// Reads a UE `FGuid` (4 little-endian `u32` words) and converts to standard big-endian UUID bytes.
    pub fn fguid_bytes(&mut self) -> Result<[u8; 16], ManifestError> {
        let raw = self.read_slice(16)?;
        let a = u32::from_le_bytes(raw[0..4].try_into().expect("4 bytes"));
        let b = u32::from_le_bytes(raw[4..8].try_into().expect("4 bytes"));
        let c = u32::from_le_bytes(raw[8..12].try_into().expect("4 bytes"));
        let d = u32::from_le_bytes(raw[12..16].try_into().expect("4 bytes"));

        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&a.to_be_bytes());
        out[4..8].copy_from_slice(&b.to_be_bytes());
        out[8..12].copy_from_slice(&c.to_be_bytes());
        out[12..16].copy_from_slice(&d.to_be_bytes());
        Ok(out)
    }

    /// Reads a UE `FGuid` formatted as a lowercase hyphenated UUID string.
    pub fn fguid_string(&mut self) -> Result<String, ManifestError> {
        Ok(Uuid::from_bytes(self.fguid_bytes()?).to_string())
    }

    /// Reads a 20-byte SHA-1 digest as lowercase hex.
    pub fn sha1_hex(&mut self) -> Result<String, ManifestError> {
        Ok(hex::encode(self.read_slice(20)?))
    }

    /// Reads a 16-byte MD5 digest as lowercase hex.
    pub fn md5_hex(&mut self) -> Result<String, ManifestError> {
        Ok(hex::encode(self.read_slice(16)?))
    }

    /// Reads a 32-byte SHA-256 digest as lowercase hex.
    pub fn sha256_hex(&mut self) -> Result<String, ManifestError> {
        Ok(hex::encode(self.read_slice(32)?))
    }

    /// Reads an Unreal `FString` (signed `i32` length; negative = UTF-16 LE code units).
    pub fn fstring(&mut self) -> Result<String, ManifestError> {
        let len = self.i32()?;
        if len == 0 {
            return Ok(String::new());
        }

        if len < 0 {
            let chars = len.unsigned_abs() as usize;
            let byte_len = chars.checked_mul(2).ok_or_else(|| {
                ManifestError::Invalid("wide FString length overflow".to_string())
            })?;
            if byte_len > MAX_FSTRING_BYTES {
                return Err(ManifestError::Invalid(format!(
                    "FString length ({} bytes) exceeds max allowed ({} bytes)",
                    byte_len, MAX_FSTRING_BYTES
                )));
            }
            if byte_len > self.remaining() {
                return Err(ManifestError::UnexpectedEof(format!(
                    "wide FString requires {} bytes, only {} remaining",
                    byte_len,
                    self.remaining()
                )));
            }

            let bytes = self.read_slice(byte_len)?;
            let mut units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| u16::from_le_bytes(pair))
                .collect();
            while units.last() == Some(&0) {
                units.pop();
            }
            Ok(String::from_utf16_lossy(&units))
        } else {
            let byte_len = len as usize;
            if byte_len > MAX_FSTRING_BYTES {
                return Err(ManifestError::Invalid(format!(
                    "FString length ({} bytes) exceeds max allowed ({} bytes)",
                    byte_len, MAX_FSTRING_BYTES
                )));
            }
            if byte_len > self.remaining() {
                return Err(ManifestError::UnexpectedEof(format!(
                    "FString requires {} bytes, only {} remaining",
                    byte_len,
                    self.remaining()
                )));
            }

            let mut bytes = self.read_slice(byte_len)?;
            while bytes.last() == Some(&0) {
                bytes = &bytes[..bytes.len() - 1];
            }
            Ok(String::from_utf8_lossy(bytes).into_owned())
        }
    }

    /// Reads a `TArray<FString>` with pre-allocation bounds checked against remaining bytes.
    pub fn fstring_array(&mut self) -> Result<Vec<String>, ManifestError> {
        let count = self.u32()? as usize;
        // Each FString header is at least 4 bytes (an i32 length).
        let min_bytes = count
            .checked_mul(4)
            .ok_or_else(|| ManifestError::Invalid("FString array count overflow".to_string()))?;
        if min_bytes > self.remaining() {
            return Err(ManifestError::Invalid(format!(
                "FString array count ({}) exceeds remaining {} bytes",
                count,
                self.remaining()
            )));
        }

        let mut strings = Vec::with_capacity(count);
        for _ in 0..count {
            strings.push(self.fstring()?);
        }
        Ok(strings)
    }
}
