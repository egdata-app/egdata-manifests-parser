use napi_derive::napi;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;
use crate::types::flags::{STORED_COMPRESSED, STORED_ENCRYPTED};

const MANIFEST_MAGIC: u32 = 0x44BEC00C;
const MIN_HEADER_SIZE: u32 = 37;

/// Fixed binary manifest file header.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct ManifestHeader {
    pub header_size: u32,
    pub data_size_uncompressed: u32,
    pub data_size_compressed: u32,
    pub sha1_hash: String,
    pub stored_as: u8,
    pub version: u32,
    pub is_compressed: bool,
    pub is_encrypted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption_secret_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption_auth_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_header_hex: Option<String>,
}

impl ManifestHeader {
    /// Reads and validates the binary manifest header from `rdr`.
    pub fn read(rdr: &mut SliceReader<'_>) -> Result<Self, ManifestError> {
        let total_len = rdr.len();
        let magic = rdr.u32()?;
        if magic != MANIFEST_MAGIC {
            return Err(ManifestError::Invalid(
                "invalid manifest magic number".to_string(),
            ));
        }

        let header_size = rdr.u32()?;
        if header_size < MIN_HEADER_SIZE || (header_size as usize) > total_len {
            return Err(ManifestError::Invalid(format!(
                "invalid header size: {} (file length: {})",
                header_size, total_len
            )));
        }

        let data_size_uncompressed = rdr.u32()?;
        let data_size_compressed = rdr.u32()?;
        let sha1_hash = rdr.sha1_hex()?;
        let stored_as = rdr.u8()?;

        let version = if header_size >= 41 { rdr.u32()? } else { 0 };

        let mut encryption_secret_id = None;
        let mut encryption_auth_tag = None;
        let mut extra_header_hex = None;

        if header_size > 41 {
            let extra = rdr.read_slice((header_size - 41) as usize)?;
            extra_header_hex = Some(hex::encode(extra));
            if version >= 22 && extra.len() >= 32 {
                let mut er = SliceReader::new(extra);
                let secret_bytes = er.fguid_bytes()?;
                if secret_bytes != [0u8; 16] {
                    encryption_secret_id = Some(Uuid::from_bytes(secret_bytes).to_string());
                }
                let auth_tag = er.read_slice(16)?;
                if auth_tag != [0u8; 16] {
                    encryption_auth_tag = Some(hex::encode(auth_tag));
                }
            }
        }

        Ok(Self {
            header_size,
            data_size_uncompressed,
            data_size_compressed,
            sha1_hash,
            stored_as,
            version,
            is_compressed: (stored_as & STORED_COMPRESSED) != 0,
            is_encrypted: (stored_as & STORED_ENCRYPTED) != 0,
            encryption_secret_id,
            encryption_auth_tag,
            extra_header_hex,
        })
    }
}
