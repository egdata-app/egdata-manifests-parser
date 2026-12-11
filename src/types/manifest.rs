use std::collections::HashMap;

use napi_derive::napi;
use serde::{Deserialize, Serialize};

use crate::types::{
    chunk::ChunkDataList, encrypted_data::EncryptedData, file::FileManifestList,
    header::ManifestHeader, meta::ManifestMeta,
};

/// Whole parsed Epic Games manifest, JSON-serializable.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct Manifest {
    pub format: String,
    pub header: ManifestHeader,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<ManifestMeta>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chunk_list: Option<ChunkDataList>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_list: Option<FileManifestList>,
    pub custom_fields: HashMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encrypted_data: Option<EncryptedData>,
    pub download_size: i64,
    pub install_size: i64,
    pub is_manifest_encrypted: bool,
    pub sha1_verified: bool,
}

/// Lightweight manifest summary without full chunk/file arrays across NAPI.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct ManifestSummary {
    pub format: String,
    pub header: ManifestHeader,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<ManifestMeta>,
    pub custom_fields: HashMap<String, String>,
    pub chunk_count: u32,
    pub file_count: u32,
    pub download_size: i64,
    pub install_size: i64,
    pub install_tags: Vec<String>,
    pub is_compressed: bool,
    pub is_encrypted: bool,
    pub is_manifest_encrypted: bool,
    pub sha1_verified: bool,
}
