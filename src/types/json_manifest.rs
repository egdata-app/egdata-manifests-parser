use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use uuid::Uuid;

use crate::error::ManifestError;
use crate::types::chunk::{Chunk, ChunkDataList, ChunkPart};
use crate::types::file::{EFileMetaFlags, FileManifest, FileManifestList};
use crate::types::header::ManifestHeader;
use crate::types::manifest::Manifest;
use crate::types::meta::ManifestMeta;
use crate::types::options::ResolvedParseOptions;

const DEFAULT_CHUNK_WINDOW_SIZE: u32 = 1024 * 1024;

/// JSON representation of an Epic Games manifest file (legacy format).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonManifest {
    #[serde(rename = "ManifestFileVersion")]
    pub manifest_file_version: String,
    #[serde(rename = "bIsFileData", default)]
    pub is_file_data: bool,
    #[serde(rename = "AppID", default)]
    pub app_id: String,
    #[serde(rename = "AppNameString", default)]
    pub app_name_string: String,
    #[serde(rename = "BuildVersionString", default)]
    pub build_version_string: String,
    #[serde(rename = "LaunchExeString", default)]
    pub launch_exe_string: String,
    #[serde(rename = "LaunchCommand", default)]
    pub launch_command: String,
    #[serde(rename = "PrereqIds", default)]
    pub prereq_ids: Vec<String>,
    #[serde(rename = "PrereqName", default)]
    pub prereq_name: String,
    #[serde(rename = "PrereqPath", default)]
    pub prereq_path: String,
    #[serde(rename = "PrereqArgs", default)]
    pub prereq_args: String,
    #[serde(rename = "FileManifestList", default)]
    pub file_manifest_list: Vec<JsonFileManifest>,
    #[serde(rename = "ChunkHashList", default)]
    pub chunk_hash_list: HashMap<String, String>,
    #[serde(rename = "ChunkShaList", default)]
    pub chunk_sha_list: HashMap<String, String>,
    #[serde(rename = "DataGroupList", default)]
    pub data_group_list: HashMap<String, String>,
    #[serde(rename = "ChunkFilesizeList", default)]
    pub chunk_filesize_list: HashMap<String, String>,
    #[serde(rename = "CustomFields", default)]
    pub custom_fields: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonFileManifest {
    #[serde(rename = "Filename")]
    pub filename: String,
    #[serde(rename = "FileHash", default)]
    pub file_hash: String,
    #[serde(rename = "SymlinkTarget", default)]
    pub symlink_target: String,
    #[serde(rename = "bIsUnixExecutable", default)]
    pub is_unix_executable: bool,
    #[serde(rename = "bIsReadOnly", default)]
    pub is_read_only: bool,
    #[serde(rename = "bIsCompressed", default)]
    pub is_compressed: bool,
    #[serde(rename = "InstallTags", default)]
    pub install_tags: Vec<String>,
    #[serde(rename = "FileChunkParts", default)]
    pub file_chunk_parts: Vec<JsonFileChunkPart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonFileChunkPart {
    #[serde(rename = "Guid")]
    pub guid: String,
    #[serde(rename = "Offset")]
    pub offset: String,
    #[serde(rename = "Size")]
    pub size: String,
}

/// Decodes Epic's 3-ASCII-digit-per-byte little-endian blob encoding (`FBlobToByteArray`).
fn decode_blob_bytes(s: &str, expected_bytes: usize) -> Result<Vec<u8>, ManifestError> {
    if !s.is_ascii() {
        return Err(ManifestError::Invalid(format!(
            "non-ASCII blob string: '{}'",
            s
        )));
    }
    let expected_len = expected_bytes * 3;
    if s.len() != expected_len {
        return Err(ManifestError::Invalid(format!(
            "expected {}-char blob string ({} bytes), got {} chars",
            expected_len,
            expected_bytes,
            s.len()
        )));
    }

    let mut out = Vec::with_capacity(expected_bytes);
    for chunk in s.as_bytes().as_chunks::<3>().0 {
        let part = std::str::from_utf8(chunk)
            .map_err(|e| ManifestError::Invalid(format!("invalid UTF-8 in blob: {}", e)))?;
        let val = part.parse::<u8>().map_err(|e| {
            ManifestError::Invalid(format!("invalid byte '{}' in blob '{}': {}", part, s, e))
        })?;
        out.push(val);
    }
    Ok(out)
}

fn decode_blob_u8(s: &str) -> Result<u8, ManifestError> {
    if s.is_empty() {
        return Ok(0);
    }
    let bytes = decode_blob_bytes(s, 1)?;
    Ok(bytes[0])
}

fn decode_blob_u32(s: &str) -> Result<u32, ManifestError> {
    if s.is_empty() {
        return Ok(0);
    }
    // Epic normally writes 12 chars (4 bytes LE), though some fields may be 24 chars (8 bytes LE).
    if s.len() == 24 {
        let val = decode_blob_u64(s)?;
        return u32::try_from(val)
            .map_err(|_| ManifestError::Invalid(format!("blob u64 value {} overflows u32", val)));
    }
    let bytes = decode_blob_bytes(s, 4)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn decode_blob_u64(s: &str) -> Result<u64, ManifestError> {
    if s.is_empty() {
        return Ok(0);
    }
    if s.len() == 12 {
        return Ok(decode_blob_u32(s)? as u64);
    }
    let bytes = decode_blob_bytes(s, 8)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

fn decode_blob_sha1(s: &str) -> Result<String, ManifestError> {
    if s.is_empty() {
        return Ok(String::new());
    }
    let bytes = decode_blob_bytes(s, 20)?;
    Ok(hex::encode(bytes))
}

fn normalize_guid_map(
    map: &HashMap<String, String>,
) -> Result<HashMap<Uuid, String>, ManifestError> {
    let mut out = HashMap::with_capacity(map.len());
    for (k, v) in map {
        let uuid = Uuid::from_str(k)
            .map_err(|e| ManifestError::Invalid(format!("invalid chunk GUID '{}': {}", k, e)))?;
        out.insert(uuid, v.clone());
    }
    Ok(out)
}

impl JsonManifest {
    /// Parses a JSON manifest from a UTF-8 string.
    pub fn parse(json_str: &str) -> Result<Self, ManifestError> {
        serde_json::from_str(json_str)
            .map_err(|e| ManifestError::Invalid(format!("JSON parsing error: {}", e)))
    }

    /// Converts this `JsonManifest` into the unified `Manifest` representation.
    pub fn to_manifest(
        self,
        raw_bytes: &[u8],
        options: &ResolvedParseOptions,
    ) -> Result<Manifest, ManifestError> {
        let version = decode_blob_u32(&self.manifest_file_version)?;
        let app_id = decode_blob_u32(&self.app_id)?;
        let raw_len_u32 = u32::try_from(raw_bytes.len()).unwrap_or(u32::MAX);
        let sha1_hash = hex::encode(Sha1::digest(raw_bytes));

        let header = ManifestHeader {
            header_size: 0,
            data_size_uncompressed: raw_len_u32,
            data_size_compressed: raw_len_u32,
            sha1_hash,
            stored_as: 0,
            version,
            is_compressed: false,
            is_encrypted: false,
            encryption_secret_id: None,
            encryption_auth_tag: None,
            extra_header_hex: None,
        };

        let meta = ManifestMeta {
            data_size: 0,
            data_version: 0,
            feature_level: version as i32,
            is_file_data: self.is_file_data,
            app_id,
            app_name: self.app_name_string,
            build_version: self.build_version_string,
            launch_exe: self.launch_exe_string,
            launch_command: self.launch_command,
            prereq_ids: self.prereq_ids,
            prereq_name: self.prereq_name,
            prereq_path: self.prereq_path,
            prereq_args: self.prereq_args,
            build_id: None,
            uninstall_action_path: None,
            uninstall_action_args: None,
        };

        let chunk_hashes = normalize_guid_map(&self.chunk_hash_list)?;
        let chunk_shas = normalize_guid_map(&self.chunk_sha_list)?;
        let chunk_groups = normalize_guid_map(&self.data_group_list)?;
        let chunk_filesizes = normalize_guid_map(&self.chunk_filesize_list)?;

        // Collect unique chunks in deterministic order (first-seen across files, then any extras sorted).
        let mut chunk_order: Vec<Uuid> = Vec::new();
        let mut uuid_to_idx: HashMap<Uuid, u32> = HashMap::new();
        let mut max_end_per_chunk: Vec<u32> = Vec::new();

        // Pre-decode file parts while discovering chunk order and window sizes.
        let mut decoded_files = Vec::with_capacity(self.file_manifest_list.len());
        for jf in self.file_manifest_list {
            let mut decoded_parts = Vec::with_capacity(jf.file_chunk_parts.len());
            let mut file_size: i64 = 0;

            for jp in jf.file_chunk_parts {
                let uuid = Uuid::from_str(&jp.guid).map_err(|e| {
                    ManifestError::Invalid(format!("invalid chunk part GUID '{}': {}", jp.guid, e))
                })?;
                let offset = decode_blob_u32(&jp.offset)?;
                let size = decode_blob_u32(&jp.size)?;
                file_size = file_size
                    .checked_add(size as i64)
                    .ok_or_else(|| ManifestError::Invalid("file size overflow".to_string()))?;

                let end = offset.saturating_add(size);
                let idx = match uuid_to_idx.get(&uuid) {
                    Some(&existing) => {
                        let slot = &mut max_end_per_chunk[existing as usize];
                        if end > *slot {
                            *slot = end;
                        }
                        existing
                    }
                    None => {
                        let new_idx = chunk_order.len() as u32;
                        uuid_to_idx.insert(uuid, new_idx);
                        chunk_order.push(uuid);
                        max_end_per_chunk.push(end);
                        new_idx
                    }
                };

                decoded_parts.push((idx, uuid, offset, size));
            }

            let mut flags: u8 = 0;
            if jf.is_read_only {
                flags |= EFileMetaFlags::ReadOnly as u8;
            }
            if jf.is_compressed {
                flags |= EFileMetaFlags::Compressed as u8;
            }
            if jf.is_unix_executable {
                flags |= EFileMetaFlags::UnixExecutable as u8;
            }

            let sha_hash = decode_blob_sha1(&jf.file_hash)?;
            decoded_files.push((
                jf.filename,
                jf.symlink_target,
                sha_hash,
                flags,
                jf.is_read_only,
                jf.is_compressed,
                jf.is_unix_executable,
                jf.install_tags,
                file_size,
                decoded_parts,
            ));
        }

        // Append any extra chunks declared in ChunkHashList that weren't referenced by any file.
        if uuid_to_idx.len() < chunk_hashes.len() {
            let mut extras: BTreeMap<Uuid, ()> = BTreeMap::new();
            for &uuid in chunk_hashes.keys() {
                if !uuid_to_idx.contains_key(&uuid) {
                    extras.insert(uuid, ());
                }
            }
            for (uuid, _) in extras {
                let new_idx = chunk_order.len() as u32;
                uuid_to_idx.insert(uuid, new_idx);
                chunk_order.push(uuid);
                max_end_per_chunk.push(DEFAULT_CHUNK_WINDOW_SIZE);
            }
        }

        let mut chunks = Vec::with_capacity(chunk_order.len());
        let mut download_size: i64 = 0;
        for (i, uuid) in chunk_order.iter().enumerate() {
            let guid_str = uuid.to_string();
            let hash = match chunk_hashes.get(uuid) {
                Some(blob) => {
                    let v = decode_blob_u64(blob)?;
                    hex::encode(v.to_be_bytes())
                }
                None => String::new(),
            };
            let sha_hash = chunk_shas
                .get(uuid)
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let group = match chunk_groups.get(uuid) {
                Some(blob) => decode_blob_u8(blob)?,
                None => 0,
            };
            let window_size = max_end_per_chunk[i].max(DEFAULT_CHUNK_WINDOW_SIZE);
            let file_size = match chunk_filesizes.get(uuid) {
                Some(blob) => {
                    let v = decode_blob_u64(blob)?;
                    i64::try_from(v).map_err(|_| {
                        ManifestError::Invalid(format!("chunk file_size overflows i64: {}", v))
                    })?
                }
                None => window_size as i64,
            };
            download_size = download_size
                .checked_add(file_size)
                .ok_or_else(|| ManifestError::Invalid("download_size overflow".to_string()))?;

            chunks.push(Chunk {
                guid: guid_str,
                hash,
                sha_hash,
                group,
                window_size,
                file_size,
                encryption_secret_id: None,
                data_size_compressed: None,
                aes_auth_tag: None,
            });
        }

        let chunk_lookup = if options.include_chunk_lookup {
            let mut lookup = HashMap::with_capacity(chunks.len());
            for (i, chunk) in chunks.iter().enumerate() {
                lookup.insert(chunk.guid.clone(), i as u32);
            }
            Some(lookup)
        } else {
            None
        };

        let mut files = Vec::with_capacity(decoded_files.len());
        let mut install_size: i64 = 0;
        for (
            filename,
            symlink_target,
            sha_hash,
            file_meta_flags,
            is_read_only,
            is_compressed,
            is_unix_executable,
            install_tags,
            file_size,
            decoded_parts,
        ) in decoded_files
        {
            install_size = install_size
                .checked_add(file_size)
                .ok_or_else(|| ManifestError::Invalid("install_size overflow".to_string()))?;

            let mut chunk_parts = Vec::with_capacity(decoded_parts.len());
            for (idx, uuid, offset, size) in decoded_parts {
                let chunk = if options.include_chunk_in_parts {
                    chunks.get(idx as usize).cloned()
                } else {
                    None
                };
                chunk_parts.push(ChunkPart {
                    data_size: 0,
                    parent_guid: uuid.to_string(),
                    offset,
                    size,
                    chunk_index: idx,
                    chunk,
                });
            }

            files.push(FileManifest {
                filename,
                symlink_target,
                sha_hash,
                file_meta_flags,
                is_read_only,
                is_compressed,
                is_unix_executable,
                install_tags,
                chunk_parts,
                file_size,
                md5_hash: None,
                mime_type: None,
                sha256_hash: None,
            });
        }

        let chunk_list = ChunkDataList {
            data_size: 0,
            data_version: 0,
            count: chunks.len() as u32,
            elements: chunks,
            chunk_lookup,
        };

        let file_list = FileManifestList {
            data_size: 0,
            data_version: 0,
            count: files.len() as u32,
            file_manifest_list: files,
        };

        Ok(Manifest {
            format: "json".to_string(),
            header,
            meta: Some(meta),
            chunk_list: Some(chunk_list),
            file_list: Some(file_list),
            custom_fields: self.custom_fields,
            encrypted_data: None,
            download_size,
            install_size,
            is_manifest_encrypted: false,
            sha1_verified: true,
        })
    }
}

/// Detects JSON manifest input in O(1) without parsing the document twice.
pub fn is_json_manifest(mut data: &[u8]) -> bool {
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        data = &data[3..];
    }
    for &b in data {
        if !b.is_ascii_whitespace() {
            return b == b'{';
        }
    }
    false
}
