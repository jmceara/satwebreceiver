// SPDX-License-Identifier: GPL-3.0-or-later

//! The registry of internal plugins (task 164): explicit registration at the composition root,
//! validation of the metadata at startup, lookup by identifier and by protocol, listing and the
//! state of each plugin (`docs/modules/swr-plugin.md#registry`).
//!
//! There is no directory scan and no dynamic library loading: a plugin is registered by a call in
//! the code. A plugin that fails validation is kept in the list with the state `Error` and its
//! reasons, so the operator sees why it cannot be used.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::metadata::{PlatformTarget, Plugin, PluginInfo, PluginIssue, check_metadata};
use crate::pipeline::PipelineDescriptor;

/// The validator of pipeline definitions, injected by the composition root (`swr-pipeline`'s
/// `validate`; this crate depends on `swr-core` only). It answers a safe reason when a definition
/// is refused.
pub type PipelineCheck = Box<dyn Fn(&PipelineDescriptor) -> Result<(), String> + Send + Sync>;

/// Tells whether a pipeline definition is running, read when a state is asked for (the
/// composition root reads the Pipeline Engine).
pub trait PipelineActivity: Send + Sync {
    /// Whether a pipeline built from the definition `pipeline` runs.
    fn is_running(&self, pipeline: &str) -> bool;
}

/// No pipeline ever runs (tests, or before the engine exists).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoActivity;

impl PipelineActivity for NoActivity {
    fn is_running(&self, _pipeline: &str) -> bool {
        false
    }
}

/// The state of a plugin: only these four standard states apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluginState {
    /// Valid and ready.
    Available,
    /// One of its pipelines runs.
    Running,
    /// Refused at registration, or a dependency is missing; the reasons say why.
    Error,
    /// Valid, but not for this platform.
    Unsupported,
}

impl PluginState {
    /// Stable name (`available`, `running`, `error`, `unsupported`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Running => "running",
            Self::Error => "error",
            Self::Unsupported => "unsupported",
        }
    }
}

/// One registered plugin, valid or not.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginEntry {
    position: usize,
    declared_id: Option<String>,
    declared_name: Option<String>,
    info: Option<PluginInfo>,
    issues: Vec<PluginIssue>,
}

impl PluginEntry {
    /// Order of registration, from 0.
    #[must_use]
    pub fn position(&self) -> usize {
        self.position
    }

    /// The identifier the plugin declares, even when the plugin is refused; `None` when missing.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.declared_id.as_deref()
    }

    /// The name the plugin declares, even when the plugin is refused; `None` when missing.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.declared_name.as_deref()
    }

    /// The validated metadata; `None` when the metadata itself was refused.
    #[must_use]
    pub fn info(&self) -> Option<&PluginInfo> {
        self.info.as_ref()
    }

    /// Why the plugin cannot be used; empty for a usable plugin.
    #[must_use]
    pub fn issues(&self) -> &[PluginIssue] {
        &self.issues
    }

    /// Whether it may be used (state `Available` or `Running`).
    #[must_use]
    pub fn is_usable(&self) -> bool {
        self.info.is_some() && self.issues.is_empty()
    }

    fn base_state(&self) -> PluginState {
        if self.is_usable() {
            PluginState::Available
        } else if self.info.is_some() && self.issues.iter().all(PluginIssue::is_unsupported) {
            PluginState::Unsupported
        } else {
            PluginState::Error
        }
    }
}

/// Collects the plugins at the composition root; [`RegistryBuilder::build`] resolves the
/// dependencies and gives the registry.
pub struct RegistryBuilder {
    check: PipelineCheck,
    platform: Option<PlatformTarget>,
    entries: Vec<PluginEntry>,
}

impl std::fmt::Debug for RegistryBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegistryBuilder")
            .field("platform", &self.platform)
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

impl RegistryBuilder {
    /// No plugin; pipelines checked by `check`; plugins with a platform constraint compared with
    /// `platform` ([`PlatformTarget::current`]).
    #[must_use]
    pub fn new(check: PipelineCheck, platform: Option<PlatformTarget>) -> Self {
        Self {
            check,
            platform,
            entries: Vec::new(),
        }
    }

    /// Registers `plugin`: validates its metadata and keeps it, valid or not.
    ///
    /// # Errors
    ///
    /// The reasons when the plugin cannot be used; it is still listed, with the state `Error` (or
    /// `Unsupported` when only the platform does not match).
    pub fn register(&mut self, plugin: &dyn Plugin) -> Result<(), Vec<PluginIssue>> {
        let metadata = plugin.metadata();
        let declared_id = metadata.id.clone();
        let declared_name = metadata.name.clone();
        let (info, mut issues) = match check_metadata(metadata) {
            Ok(info) => (Some(info), Vec::new()),
            Err(issues) => (None, issues),
        };
        if declared_id.as_deref().is_some_and(|id| {
            self.entries
                .iter()
                .any(|e| e.declared_id.as_deref() == Some(id))
        }) {
            issues.push(PluginIssue::DuplicateIdentifier);
        }
        if let Some(info) = &info {
            self.pipeline_issues(info, &mut issues);
            if let Some(constraint) = self.platform_issue(info) {
                issues.push(constraint);
            }
        }
        let result = if issues.is_empty() {
            Ok(())
        } else {
            Err(issues.clone())
        };
        self.entries.push(PluginEntry {
            position: self.entries.len(),
            declared_id,
            declared_name,
            info,
            issues,
        });
        result
    }

    fn pipeline_issues(&self, info: &PluginInfo, issues: &mut Vec<PluginIssue>) {
        let taken = |pipeline: &str| {
            self.entries
                .iter()
                .filter_map(|e| e.info.as_ref())
                .any(|other| other.available_pipelines.iter().any(|p| p.id == pipeline))
        };
        for (index, pipeline) in info.available_pipelines.iter().enumerate() {
            if let Err(reason) = (self.check)(pipeline) {
                issues.push(PluginIssue::InvalidPipeline {
                    pipeline: pipeline.id.clone(),
                    reason,
                });
            }
            let repeated = info.available_pipelines[..index]
                .iter()
                .any(|p| p.id == pipeline.id);
            if repeated || taken(&pipeline.id) {
                issues.push(PluginIssue::DuplicatePipeline {
                    pipeline: pipeline.id.clone(),
                });
            }
        }
    }

    fn platform_issue(&self, info: &PluginInfo) -> Option<PluginIssue> {
        let platforms = &info.hardware_requirements.platforms;
        let runs_here =
            platforms.is_empty() || self.platform.is_some_and(|p| platforms.contains(&p));
        (!runs_here).then_some(PluginIssue::UnsupportedPlatform {
            current: self.platform,
        })
    }

    /// The registry, with `activity` telling which pipelines run. A plugin whose dependency is
    /// absent, unusable or older than required becomes `Error`, repeatedly until nothing changes
    /// (a plugin depending on a refused plugin is refused too).
    #[must_use]
    pub fn build(mut self, activity: Arc<dyn PipelineActivity>) -> PluginRegistry {
        loop {
            let usable: BTreeMap<String, crate::pipeline::Version> = self
                .entries
                .iter()
                .filter(|e| e.is_usable())
                .filter_map(|e| e.info.as_ref().map(|i| (i.id.clone(), i.version)))
                .collect();
            let mut changed = false;
            for entry in self.entries.iter_mut().filter(|e| e.is_usable()) {
                let Some(info) = &entry.info else { continue };
                let missing: Vec<PluginIssue> = info
                    .dependencies
                    .iter()
                    .filter(|d| usable.get(&d.plugin).is_none_or(|v| *v < d.min_version))
                    .map(|d| PluginIssue::MissingDependency {
                        plugin: d.plugin.clone(),
                        min_version: d.min_version,
                    })
                    .collect();
                if !missing.is_empty() {
                    entry.issues.extend(missing);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        PluginRegistry {
            entries: self.entries,
            activity,
        }
    }
}

/// The plugins of the application, fixed at startup. Read-only; cheap to share in an `Arc`.
pub struct PluginRegistry {
    entries: Vec<PluginEntry>,
    activity: Arc<dyn PipelineActivity>,
}

impl std::fmt::Debug for PluginRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginRegistry")
            .field("entries", &self.entries)
            .finish_non_exhaustive()
    }
}

impl PluginRegistry {
    /// A registry with no plugin.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            entries: Vec::new(),
            activity: Arc::new(NoActivity),
        }
    }

    /// Every registered plugin, valid or not, in registration order.
    #[must_use]
    pub fn entries(&self) -> &[PluginEntry] {
        &self.entries
    }

    /// Number of registered plugins.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no plugin is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The plugin registered first with the identifier `id` (a later duplicate is listed with the
    /// state `Error`, never returned here).
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&PluginEntry> {
        self.entries.iter().find(|e| e.id() == Some(id))
    }

    /// The usable plugins (state `Available` or `Running`) for the protocol `protocol`.
    #[must_use]
    pub fn by_protocol(&self, protocol: &str) -> Vec<&PluginEntry> {
        self.entries
            .iter()
            .filter(|e| e.is_usable())
            .filter(|e| e.info.as_ref().is_some_and(|i| i.protocol == protocol))
            .collect()
    }

    /// The state of `entry` now: `Running` when one of its pipelines runs.
    #[must_use]
    pub fn state(&self, entry: &PluginEntry) -> PluginState {
        match entry.base_state() {
            PluginState::Available
                if entry.info.as_ref().is_some_and(|i| {
                    i.available_pipelines
                        .iter()
                        .any(|p| self.activity.is_running(&p.id))
                }) =>
            {
                PluginState::Running
            }
            state => state,
        }
    }
}
