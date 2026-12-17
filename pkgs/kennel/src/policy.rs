use crate::Res;
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    pub bwrap: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub pass_env: Vec<String>,
    #[serde(default)]
    pub ro: Vec<Bind>,
    #[serde(default)]
    pub rw: Vec<Bind>,
    #[serde(default)]
    pub copy: Vec<String>,
    #[serde(default = "tmp_size")]
    pub tmp_size: u64,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub deny: Vec<String>,
    #[serde(default)]
    pub credential_files: Vec<String>,
    #[serde(default)]
    pub credential_hosts: Vec<String>,
    #[serde(default)]
    pub token_paths: Vec<String>,
    #[serde(default)]
    pub mask_keys: Vec<String>,
    #[serde(default)]
    pub secret_env: Vec<String>,
    pub log: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Bind {
    Same(String),
    Map { src: String, dst: String },
}

impl Bind {
    pub fn paths(&self) -> (PathBuf, PathBuf) {
        match self {
            Bind::Same(p) => (clean(p), clean(p)),
            Bind::Map { src, dst } => (clean(src), clean(dst)),
        }
    }
}

fn tmp_size() -> u64 {
    4 << 30
}

pub fn clean(p: &str) -> PathBuf {
    PathBuf::from(p).components().collect()
}

impl Policy {
    pub fn load(path: &str) -> Res<Self> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        Ok(serde_json::from_slice(&bytes).map_err(|e| format!("{path}: {e}"))?)
    }
}
