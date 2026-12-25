// SPDX-License-Identifier: GPL-3.0-or-later

//! Process exit codes: a stable contract for service managers and tests.

/// Exit status of the process. The numeric values are defined here and nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    /// Clean stop, `--version` or `--help`.
    Success,
    /// Unexpected fatal error.
    Fatal,
    /// Usage error: unknown or malformed command-line argument.
    Usage,
    /// Invalid or unreadable configuration.
    Config,
    /// A service or the data directory failed during startup.
    Startup,
    /// Shutdown was forced: second signal or timeout.
    ShutdownForced,
    /// The configuration or a database was written by a newer version of the application.
    NewerData,
}

impl ExitStatus {
    /// Every status, for tests.
    #[cfg(test)]
    pub const ALL: [Self; 7] = [
        Self::Success,
        Self::Fatal,
        Self::Usage,
        Self::Config,
        Self::Startup,
        Self::ShutdownForced,
        Self::NewerData,
    ];

    /// The process exit code.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::Success => 0,
            Self::Fatal => 1,
            Self::Usage => 2,
            Self::Config => 3,
            Self::Startup => 4,
            Self::ShutdownForced => 5,
            Self::NewerData => 6,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_success_is_zero() {
        let mut codes: Vec<u8> = ExitStatus::ALL.iter().map(|s| s.code()).collect();
        assert_eq!(ExitStatus::Success.code(), 0);
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), ExitStatus::ALL.len());
    }
}
