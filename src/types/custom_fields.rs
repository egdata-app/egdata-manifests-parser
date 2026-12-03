use std::collections::HashMap;

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;

/// Parser for the binary manifest `CustomFields` key-value section.
pub struct CustomFields;

impl CustomFields {
    /// Reads the `CustomFields` table from `rdr`.
    pub fn read(rdr: &mut SliceReader<'_>) -> Result<HashMap<String, String>, ManifestError> {
        let data_size = rdr.u32()?;
        if data_size < 9 {
            return Err(ManifestError::Invalid(format!(
                "invalid CustomFields data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;
        let _data_version = sub.u8()?;
        let count = sub.u32()? as usize;

        // Each key-value pair requires at least two 4-byte FString length prefixes.
        let min_bytes = count
            .checked_mul(8)
            .ok_or_else(|| ManifestError::Invalid("custom fields count overflow".to_string()))?;
        if min_bytes > sub.remaining() {
            return Err(ManifestError::Invalid(format!(
                "custom fields count ({}) exceeds remaining {} bytes",
                count,
                sub.remaining()
            )));
        }

        let mut keys = Vec::with_capacity(count);
        for _ in 0..count {
            keys.push(sub.fstring()?);
        }

        let mut fields = HashMap::with_capacity(count);
        for key in keys {
            let val = sub.fstring()?;
            fields.insert(key, val);
        }

        Ok(fields)
    }
}
