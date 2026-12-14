use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::{BrainError, Result};

/// Top-level `brain` configuration (TOML-backed, zero-config defaults).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct BrainConfig {
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub retrieval: RetrievalConfig,
    #[serde(default)]
    pub privacy: PrivacyConfig,
    #[serde(default)]
    pub embeddings: EmbeddingsConfig,
    #[serde(default)]
    pub daemon: DaemonConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageConfig {
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    #[serde(default = "default_busy_timeout_ms")]
    pub busy_timeout_ms: u32,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            data_dir: None,
            busy_timeout_ms: default_busy_timeout_ms(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetrievalConfig {
    #[serde(default = "default_limit")]
    pub default_limit: usize,
    #[serde(default = "default_context_budget")]
    pub default_context_budget: usize,
}

impl Default for RetrievalConfig {
    fn default() -> Self {
        Self {
            default_limit: default_limit(),
            default_context_budget: default_context_budget(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivacyConfig {
    #[serde(default)]
    pub telemetry: bool,
    #[serde(default)]
    pub allow_network: bool,
    #[serde(default)]
    pub retain_transcripts: bool,
    #[serde(default = "default_true")]
    pub redact_secrets: bool,
}

impl Default for PrivacyConfig {
    fn default() -> Self {
        Self {
            telemetry: false,
            allow_network: false,
            retain_transcripts: false,
            redact_secrets: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EmbeddingsConfig {
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DaemonConfig {
    #[serde(default)]
    pub enabled: bool,
}

fn default_busy_timeout_ms() -> u32 {
    5000
}

fn default_limit() -> usize {
    20
}

fn default_context_budget() -> usize {
    4000
}

fn default_true() -> bool {
    true
}

impl BrainConfig {
    /// Load configuration with precedence:
    /// 1. Explicit CLI overrides (`data_dir_override`)
    /// 2. Environment variables (`BRAIN_DATA_DIR`, `BRAIN_CONFIG`)
    /// 3. Config file (`config_path` or platform config dir `config.toml`)
    /// 4. Platform defaults
    pub fn load(config_path: Option<&Path>, data_dir_override: Option<&Path>) -> Result<Self> {
        let resolved_config_path = config_path
            .map(Path::to_path_buf)
            .or_else(|| std::env::var_os("BRAIN_CONFIG").map(PathBuf::from))
            .or_else(Self::default_config_path);

        let mut cfg = if let Some(path) = resolved_config_path {
            if path.exists() {
                let raw = std::fs::read_to_string(&path)?;
                toml::from_str::<Self>(&raw).map_err(|e| {
                    BrainError::Config(format!("failed to parse {}: {e}", path.display()))
                })?
            } else {
                Self::default()
            }
        } else {
            Self::default()
        };

        if let Some(env_dir) = std::env::var_os("BRAIN_DATA_DIR") {
            if !env_dir.is_empty() {
                cfg.storage.data_dir = Some(PathBuf::from(env_dir));
            }
        }
        if let Some(cli_dir) = data_dir_override {
            cfg.storage.data_dir = Some(cli_dir.to_path_buf());
        }

        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<()> {
        if self.retrieval.default_limit == 0 || self.retrieval.default_limit > 200 {
            return Err(BrainError::Config(
                "retrieval.default_limit must be in 1..=200".into(),
            ));
        }
        if self.retrieval.default_context_budget < 128 {
            return Err(BrainError::Config(
                "retrieval.default_context_budget must be at least 128".into(),
            ));
        }
        if self.storage.busy_timeout_ms == 0 {
            return Err(BrainError::Config(
                "storage.busy_timeout_ms must be > 0".into(),
            ));
        }
        Ok(())
    }

    pub fn resolved_data_dir(&self) -> PathBuf {
        if let Some(dir) = &self.storage.data_dir {
            return dir.clone();
        }
        ProjectDirs::from("ai", "brain", "brain").map_or_else(
            || PathBuf::from(".brain"),
            |dirs| dirs.data_local_dir().to_path_buf(),
        )
    }

    pub fn database_path(&self) -> PathBuf {
        self.resolved_data_dir().join("brain.db")
    }

    pub fn default_config_path() -> Option<PathBuf> {
        ProjectDirs::from("ai", "brain", "brain").map(|dirs| dirs.config_dir().join("config.toml"))
    }
}
