use napi_derive::napi;
use serde::{Deserialize, Serialize};

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;
use crate::types::flags::{STORED_COMPRESSED, STORED_ENCRYPTED};

/// Cipher header inside an `FEncryptedData` payload (`FCipherHeader`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct CipherHeader {
    pub header_size: u32,
    pub version: i32,
    pub data_stored_as: u8,
    pub is_compressed: bool,
    pub is_encrypted: bool,
    pub data_size_uncompressed: u32,
    pub data_size_compressed: u32,
    pub initialization_vector: String,
}

/// Encrypted manifest metadata block (`FEncryptedData`, FeatureLevel >= 24).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct EncryptedData {
    pub data_size: u32,
    pub data_version: u8,
    pub payload_size: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cipher_header: Option<CipherHeader>,
    pub ciphertext_size: u32,
}

impl EncryptedData {
    /// Reads `FEncryptedData` and parses its embedded `FCipherHeader` and ciphertext bounds.
    pub fn read(rdr: &mut SliceReader<'_>) -> Result<Self, ManifestError> {
        let data_size = rdr.u32()?;
        if data_size < 5 {
            return Err(ManifestError::Invalid(format!(
                "invalid EncryptedData data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;
        let data_version = sub.u8()?;
        let payload_size = sub.u32()?;
        let payload_bytes = sub.read_slice(payload_size as usize)?;

        let (cipher_header, ciphertext_size) = if !payload_bytes.is_empty() {
            let mut dr = SliceReader::new(payload_bytes);
            let header_size = dr.u32()?;
            if header_size < 4 || (header_size as usize) > dr.len() {
                return Err(ManifestError::Invalid(format!(
                    "invalid CipherHeader size: {} (payload length: {})",
                    header_size,
                    dr.len()
                )));
            }

            let mut ch = dr.sub_reader((header_size - 4) as usize)?;
            let version = ch.i32()?;
            let data_stored_as = ch.u8()?;
            let data_size_uncompressed = ch.u32()?;
            let data_size_compressed = ch.u32()?;
            let iv_len = ch.u32()? as usize;
            let iv_bytes = ch.read_slice(iv_len)?;

            let ciphertext_size = dr.u32()?;
            let _ciphertext = dr.read_slice(ciphertext_size as usize)?;

            (
                Some(CipherHeader {
                    header_size,
                    version,
                    data_stored_as,
                    is_compressed: (data_stored_as & STORED_COMPRESSED) != 0,
                    is_encrypted: (data_stored_as & STORED_ENCRYPTED) != 0,
                    data_size_uncompressed,
                    data_size_compressed,
                    initialization_vector: hex::encode(iv_bytes),
                }),
                ciphertext_size,
            )
        } else {
            (None, 0)
        };

        Ok(Self {
            data_size,
            data_version,
            payload_size,
            cipher_header,
            ciphertext_size,
        })
    }
}
