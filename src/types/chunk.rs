use std::collections::HashMap;

use napi_derive::napi;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;

/// Minimum serialized size per chunk entry in `ChunkDataList` (16 + 8 + 20 + 1 + 4 + 8 = 57 bytes).
const MIN_CHUNK_ENTRY_BYTES: usize = 57;

/// Minimum serialized size of a `ChunkPart` (4 + 16 + 4 + 4 = 28 bytes).
pub const MIN_CHUNK_PART_BYTES: usize = 28;

/// Metadata for a single content chunk in the manifest.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct Chunk {
    pub guid: String,
    pub hash: String,
    pub sha_hash: String,
    pub group: u8,
    pub window_size: u32,
    pub file_size: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption_secret_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_size_compressed: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aes_auth_tag: Option<String>,
}

impl Chunk {
    /// Returns `true` if this chunk GUID is a BuildPatchServices synthetic `PaddingChunk`
    /// (`00000001-0000-0000-0000-0000000000XX`).
    pub fn is_padding_chunk(&self) -> bool {
        self.guid
            .strip_prefix("00000001-0000-0000-0000-0000000000")
            .is_some_and(|suffix| {
                suffix.len() == 2 && suffix.bytes().all(|b| b.is_ascii_hexdigit())
            })
    }
}

/// Collection of chunks referenced by files in the manifest.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct ChunkDataList {
    pub data_size: u32,
    pub data_version: u8,
    pub count: u32,
    pub elements: Vec<Chunk>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk_lookup: Option<HashMap<String, u32>>,
}

/// Slice reference into a parent `Chunk` used to assemble a file.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct ChunkPart {
    pub data_size: u32,
    pub parent_guid: String,
    pub offset: u32,
    pub size: u32,
    pub chunk_index: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk: Option<Chunk>,
}

impl ChunkDataList {
    /// Reads `ChunkDataList` and returns both the list and an internal `[u8; 16] -> index` lookup map.
    pub fn read(
        rdr: &mut SliceReader<'_>,
        include_chunk_lookup: bool,
    ) -> Result<(Self, HashMap<[u8; 16], u32>), ManifestError> {
        let data_size = rdr.u32()?;
        if data_size < 9 {
            return Err(ManifestError::Invalid(format!(
                "invalid ChunkDataList data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;
        let data_version = sub.u8()?;
        let count = sub.u32()?;
        let count_usize = count as usize;

        let min_bytes = count_usize
            .checked_mul(MIN_CHUNK_ENTRY_BYTES)
            .ok_or_else(|| ManifestError::Invalid("chunk count overflow".to_string()))?;
        if min_bytes > sub.remaining() {
            return Err(ManifestError::Invalid(format!(
                "chunk count ({}) requires at least {} bytes, only {} remaining",
                count,
                min_bytes,
                sub.remaining()
            )));
        }

        let mut elements = Vec::with_capacity(count_usize);
        let mut guid_map = HashMap::with_capacity(count_usize);

        for i in 0..count {
            let guid_bytes = sub.fguid_bytes()?;
            guid_map.insert(guid_bytes, i);
            elements.push(Chunk {
                guid: Uuid::from_bytes(guid_bytes).to_string(),
                hash: String::new(),
                sha_hash: String::new(),
                group: 0,
                window_size: 0,
                file_size: 0,
                encryption_secret_id: None,
                data_size_compressed: None,
                aes_auth_tag: None,
            });
        }

        for chunk in &mut elements {
            let hash = sub.u64()?;
            chunk.hash = hex::encode(hash.to_be_bytes());
        }

        for chunk in &mut elements {
            chunk.sha_hash = sub.sha1_hex()?;
        }

        for chunk in &mut elements {
            chunk.group = sub.u8()?;
        }

        for chunk in &mut elements {
            chunk.window_size = sub.u32()?;
        }

        for chunk in &mut elements {
            let file_size = sub.u64()?;
            chunk.file_size = i64::try_from(file_size).map_err(|_| {
                ManifestError::Invalid(format!("chunk file_size overflows i64: {}", file_size))
            })?;
        }

        if data_version >= 1
            && count_usize
                .checked_mul(16)
                .is_some_and(|needed| needed <= sub.remaining())
        {
            for chunk in &mut elements {
                let secret = sub.fguid_bytes()?;
                if secret != [0u8; 16] {
                    chunk.encryption_secret_id = Some(Uuid::from_bytes(secret).to_string());
                }
            }
        }

        if data_version >= 2
            && count_usize
                .checked_mul(4)
                .is_some_and(|needed| needed <= sub.remaining())
        {
            for chunk in &mut elements {
                chunk.data_size_compressed = Some(sub.u32()?);
            }
        }

        if data_version >= 3
            && count_usize
                .checked_mul(16)
                .is_some_and(|needed| needed <= sub.remaining())
        {
            for chunk in &mut elements {
                let tag = sub.read_slice(16)?;
                if tag != [0u8; 16] {
                    chunk.aes_auth_tag = Some(hex::encode(tag));
                }
            }
        }

        let chunk_lookup = if include_chunk_lookup {
            let mut lookup = HashMap::with_capacity(count_usize);
            for (i, chunk) in elements.iter().enumerate() {
                lookup.insert(chunk.guid.clone(), i as u32);
            }
            Some(lookup)
        } else {
            None
        };

        Ok((
            Self {
                data_size,
                data_version,
                count,
                elements,
                chunk_lookup,
            },
            guid_map,
        ))
    }
}

impl ChunkPart {
    /// Reads a single `ChunkPart` and resolves its parent chunk index in `guid_map`.
    pub fn read(
        rdr: &mut SliceReader<'_>,
        guid_map: &HashMap<[u8; 16], u32>,
        chunks: &[Chunk],
        include_chunk: bool,
    ) -> Result<Self, ManifestError> {
        let data_size = rdr.u32()?;
        if (data_size as usize) < MIN_CHUNK_PART_BYTES {
            return Err(ManifestError::Invalid(format!(
                "invalid ChunkPart data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;
        let guid_bytes = sub.fguid_bytes()?;
        let &chunk_index = guid_map.get(&guid_bytes).ok_or_else(|| {
            ManifestError::Invalid(format!(
                "parent GUID {} not found in chunk lookup",
                Uuid::from_bytes(guid_bytes)
            ))
        })?;

        let offset = sub.u32()?;
        let size = sub.u32()?;

        let parent_chunk = &chunks[chunk_index as usize];
        let parent_guid = parent_chunk.guid.clone();
        let chunk = if include_chunk {
            Some(parent_chunk.clone())
        } else {
            None
        };

        Ok(Self {
            data_size,
            parent_guid,
            offset,
            size,
            chunk_index,
            chunk,
        })
    }
}
