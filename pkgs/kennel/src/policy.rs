use crate::Res;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    pub bwrap: String,
    #[serde(default)]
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
    pub mic: Option<String>,
    pub log: Option<String>,
}

#[derive(Deserialize, Clone)]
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

pub fn clean(p: &str) -> PathBuf {
    PathBuf::from(p).components().collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    default: Policy,
    #[serde(default)]
    agents: BTreeMap<String, Policy>,
}

impl Config {
    pub fn load(home: &Path) -> Res<Self> {
        let path = std::env::var_os("KENNEL_CONFIG").map_or_else(
            || {
                std::env::var_os("XDG_CONFIG_HOME")
                    .map_or_else(|| home.join(".config"), PathBuf::from)
                    .join("kennel/config.json")
            },
            PathBuf::from,
        );
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?)
    }

    pub fn pick(&self, cmd: &str) -> &Policy {
        let name = cmd.rsplit('/').next().unwrap_or(cmd);
        self.agents.get(name).unwrap_or(&self.default)
    }
}
