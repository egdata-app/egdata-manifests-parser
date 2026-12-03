use napi_derive::napi;
use serde::{Deserialize, Serialize};

use crate::error::ManifestError;
use crate::parser::reader::SliceReader;

/// Build and launch metadata section of a manifest.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[napi(object)]
pub struct ManifestMeta {
    pub data_size: u32,
    pub data_version: u8,
    pub feature_level: i32,
    pub is_file_data: bool,
    pub app_id: u32,
    pub app_name: String,
    pub build_version: String,
    pub launch_exe: String,
    pub launch_command: String,
    pub prereq_ids: Vec<String>,
    pub prereq_name: String,
    pub prereq_path: String,
    pub prereq_args: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uninstall_action_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uninstall_action_args: Option<String>,
}

impl ManifestMeta {
    /// Reads the `ManifestMeta` section, bounding all reads to `data_size`.
    pub fn read(rdr: &mut SliceReader<'_>) -> Result<Self, ManifestError> {
        let data_size = rdr.u32()?;
        if data_size < 5 {
            return Err(ManifestError::Invalid(format!(
                "invalid ManifestMeta data_size: {}",
                data_size
            )));
        }

        let mut sub = rdr.sub_reader((data_size - 4) as usize)?;

        let data_version = sub.u8()?;
        let feature_level = sub.i32()?;
        let is_file_data = sub.bool()?;
        let app_id = sub.u32()?;
        let app_name = sub.fstring()?;
        let build_version = sub.fstring()?;
        let launch_exe = sub.fstring()?;
        let launch_command = sub.fstring()?;
        let prereq_ids = sub.fstring_array()?;
        let prereq_name = sub.fstring()?;
        let prereq_path = sub.fstring()?;
        let prereq_args = sub.fstring()?;

        let build_id = if data_version >= 1 {
            Some(sub.fstring()?)
        } else {
            None
        };

        let (uninstall_action_path, uninstall_action_args) =
            if data_version >= 2 && !sub.is_empty() {
                let path = sub.fstring()?;
                let args = if !sub.is_empty() {
                    Some(sub.fstring()?)
                } else {
                    None
                };
                (Some(path), args)
            } else {
                (None, None)
            };

        Ok(Self {
            data_size,
            data_version,
            feature_level,
            is_file_data,
            app_id,
            app_name,
            build_version,
            launch_exe,
            launch_command,
            prereq_ids,
            prereq_name,
            prereq_path,
            prereq_args,
            build_id,
            uninstall_action_path,
            uninstall_action_args,
        })
    }
}
