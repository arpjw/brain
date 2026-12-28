use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ulid::Ulid;

use crate::error::{BrainError, Result};

macro_rules! define_ulid_id {
    ($name:ident, $prefix:literal, $doc:literal) => {
        #[doc = $doc]
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn new() -> Self {
                Self(format!("{}_{}", $prefix, Ulid::generate()))
            }

            pub fn parse(raw: impl AsRef<str>) -> Result<Self> {
                let s = raw.as_ref().trim();
                if s.is_empty() || s.len() > 128 {
                    return Err(BrainError::Validation(format!(
                        "invalid {} identifier length",
                        stringify!($name)
                    )));
                }
                if !s
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                {
                    return Err(BrainError::Validation(format!(
                        "invalid characters in {} identifier",
                        stringify!($name)
                    )));
                }
                Ok(Self(s.to_string()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = BrainError;

            fn from_str(s: &str) -> Result<Self> {
                Self::parse(s)
            }
        }
    };
}

define_ulid_id!(
    MemoryId,
    "mem",
    "Stable unique identifier for a memory record."
);
define_ulid_id!(
    SessionId,
    "ses",
    "Stable unique identifier for an agent session."
);
define_ulid_id!(
    CheckpointId,
    "chk",
    "Stable unique identifier for a task checkpoint."
);
define_ulid_id!(
    HandoffId,
    "hnd",
    "Stable unique identifier for a cross-agent handoff."
);
define_ulid_id!(
    EventId,
    "evt",
    "Stable unique identifier for a normalized event."
);
define_ulid_id!(
    ConflictId,
    "cnf",
    "Stable unique identifier for a memory conflict."
);
define_ulid_id!(
    TaskId,
    "tsk",
    "Stable identifier for an engineering or research task."
);
define_ulid_id!(
    RepositoryId,
    "repo",
    "Deterministic identifier for a repository or project."
);
define_ulid_id!(
    WorkspaceId,
    "ws",
    "Stable identifier for a logical workspace."
);
