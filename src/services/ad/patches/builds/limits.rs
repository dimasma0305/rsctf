use super::Failure;
use serde::Deserialize;

pub(super) const MIB: u64 = 1024 * 1024;
/// Persistence/export ceiling, independent of an installation's smaller admission limits.
pub(crate) const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * MIB;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Snapshotter {
    Overlayfs,
    Native,
}

impl Snapshotter {
    pub fn name(self) -> &'static str {
        match self {
            Self::Overlayfs => "overlayfs",
            Self::Native => "native",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Limits {
    pub snapshotter: Snapshotter,
    #[serde(rename = "baseArchiveMiB")]
    pub base_archive_mib: u64,
    #[serde(rename = "outputArchiveMiB")]
    pub output_archive_mib: u64,
    #[serde(rename = "expandedLayersMiB")]
    pub expanded_layers_mib: u64,
    #[serde(rename = "workStorageMiB")]
    pub work_storage_mib: u64,
    #[serde(rename = "memoryMiB")]
    pub memory_mib: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            snapshotter: Snapshotter::Overlayfs,
            base_archive_mib: 2048,
            output_archive_mib: 2048,
            expanded_layers_mib: 4096,
            work_storage_mib: 8192,
            memory_mib: 10240,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Resources {
    pub work: u64,
    pub memory: u64,
}

impl Limits {
    pub fn from_env() -> Result<Self, Failure> {
        let limits = match std::env::var("RSCTF_AD_PATCH_BUILD_LIMITS") {
            Ok(value) => serde_json::from_str(&value).map_err(|_| Failure::Configuration)?,
            Err(std::env::VarError::NotPresent) => Self::default(),
            Err(_) => return Err(Failure::Configuration),
        };
        limits.validate()?;
        Ok(limits)
    }

    pub fn validate(&self) -> Result<(), Failure> {
        if !(1..=MAX_ARCHIVE_BYTES / MIB).contains(&self.base_archive_mib)
            || !(1..=MAX_ARCHIVE_BYTES / MIB).contains(&self.output_archive_mib)
            || !(1..=8192).contains(&self.expanded_layers_mib)
            || !(512..=32768).contains(&self.work_storage_mib)
            || !(1024..=65536).contains(&self.memory_mib)
            || self.memory_mib < self.work_storage_mib + 512
        {
            return Err(Failure::Configuration);
        }
        Ok(())
    }

    pub fn resources(
        &self,
        base_archive: u64,
        expanded: u64,
        source: u64,
    ) -> Result<Resources, Failure> {
        self.validate()?;
        // This is an admission floor, not a prediction of compiler scratch space
        // or intermediate snapshots. An archive cannot bound those requirements.
        let minimum = base_archive
            .checked_add(expanded.checked_mul(2).ok_or(Failure::Capacity)?)
            .and_then(|n| n.checked_add(self.output_archive_mib * MIB))
            .and_then(|n| n.checked_add(source))
            .and_then(|n| n.checked_add(256 * MIB))
            .ok_or(Failure::Capacity)?
            .max(1536 * MIB);
        if minimum > self.work_storage_mib * MIB {
            return Err(Failure::Capacity);
        }
        // Honor the operator's actual budgets. A tmpfs size is a ceiling, not
        // preallocated RAM; the separate cgroup also accounts for BuildKit and
        // compiler memory, with swap disabled by the runner.
        Ok(Resources {
            work: self.work_storage_mib * MIB,
            memory: self.memory_mib * MIB,
        })
    }
}
