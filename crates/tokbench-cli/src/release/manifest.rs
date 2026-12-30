use crate::error::{CliError, CliResult};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactEntry {
    pub problem: String,
    pub tier: String,
    pub kernel_name: String,
    pub source_path: String,
    pub artifact: String,
    pub sha256: String,
    #[serde(default)]
    pub champion: bool,
    #[serde(default)]
    pub ed25519_sig: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseManifest {
    pub target: String,
    pub spec_version: String,
    #[serde(default)]
    pub pubkey_hex: Option<String>,
    pub artifacts: Vec<ArtifactEntry>,
}

impl ReleaseManifest {
    pub fn load(path: &Path) -> CliResult<Self> {
        let raw = fs::read_to_string(path)
            .map_err(|e| CliError::new(format!("read manifest {}: {e}", path.display())))?;
        serde_json::from_str(&raw)
            .map_err(|e| CliError::new(format!("parse manifest {}: {e}", path.display())))
    }

    pub fn save(&self, path: &Path) -> CliResult<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| CliError::new(format!("serialize manifest: {e}")))?;
        fs::write(path, json)
            .map_err(|e| CliError::new(format!("write manifest {}: {e}", path.display())))
    }

    pub fn champions_for(&self, problem: &str) -> Vec<(String, String)> {
        self.artifacts
            .iter()
            .filter(|a| a.problem == problem && a.champion)
            .map(|a| (a.tier.clone(), a.kernel_name.clone()))
            .collect()
    }

    pub fn select_artifact(&self, problem: &str, tier: &str) -> Option<&ArtifactEntry> {
        self.artifacts
            .iter()
            .find(|a| a.problem == problem && a.tier == tier && a.champion)
            .or_else(|| {
                self.artifacts
                    .iter()
                    .rev()
                    .find(|a| a.problem == problem && a.tier == tier)
            })
            .or_else(|| {
                self.artifacts
                    .iter()
                    .find(|a| a.problem == problem && a.tier == "baseline")
            })
    }
}
