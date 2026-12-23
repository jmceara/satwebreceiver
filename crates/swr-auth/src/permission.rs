// SPDX-License-Identifier: GPL-3.0-or-later

//! Authorization (task 117): the closed permission catalog, the role → permission table and the
//! single decision function [`authorize`]. Code checks permissions, never role names. The
//! catalog, the table and the route/channel assignment are documented in
//! `docs/security/authorization.md`; changing them is a contract change.

use crate::error::AuthError;
use crate::service::Principal;
use crate::user::Role;

macro_rules! permissions {
    ($($variant:ident => $name:literal, $module:literal;)+) => {
        /// A permission of the closed catalog. Its name is `<area>.<action>`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Permission {
            $(
                #[doc = concat!("`", $name, "` (", $module, ").")]
                $variant,
            )+
        }

        impl Permission {
            /// Every permission, in catalog order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The stable name, as sent to the interface.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            /// The interface module (or sensitive operation group) the permission belongs to.
            #[must_use]
            pub const fn module(self) -> &'static str {
                match self { $(Self::$variant => $module),+ }
            }
        }
    };
}

permissions! {
    DashboardView => "dashboard.view", "Dashboard";
    SdrView => "sdr.view", "SDR";
    SdrControl => "sdr.control", "SDR";
    SpectrumView => "spectrum.view", "Spectrum";
    SpectrumControl => "spectrum.control", "Spectrum";
    AntennaView => "antenna.view", "Antenna";
    AntennaManage => "antenna.manage", "Antenna";
    SatellitesView => "satellites.view", "Satellites";
    SatellitesManage => "satellites.manage", "Satellites";
    PluginsView => "plugins.view", "Plugins";
    PipelinesView => "pipelines.view", "Pipelines";
    PipelinesControl => "pipelines.control", "Pipelines";
    ImagesView => "images.view", "Images";
    ImagesProcess => "images.process", "Images";
    ImagesExport => "images.export", "Images";
    ReceptionsView => "receptions.view", "Reception History";
    MonitorView => "monitor.view", "System Monitor";
    AlertsView => "alerts.view", "Alerts";
    AlertsAcknowledge => "alerts.acknowledge", "Alerts";
    AlertsManage => "alerts.manage", "Alerts";
    LogsView => "logs.view", "Logs";
    LogsSecurity => "logs.security", "Logs";
    ConfigView => "config.view", "Configuration";
    ConfigChange => "config.change", "Configuration";
    SystemRestart => "system.restart", "Configuration";
    StorageManage => "storage.manage", "Storage";
    RetentionRun => "retention.run", "Storage";
    BackupManage => "backup.manage", "Storage";
    AdministrationView => "administration.view", "Administration";
    UsersManage => "users.manage", "Administration";
}

impl Permission {
    /// The permission of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.name() == name)
    }

    const fn bit(self) -> u32 {
        1 << (self as u8)
    }
}

/// A set of permissions; membership is one bit test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PermissionSet(u32);

impl PermissionSet {
    /// No permission.
    pub const EMPTY: Self = Self(0);

    /// Every permission of the catalog.
    #[must_use]
    pub const fn all() -> Self {
        Self::of(Permission::ALL)
    }

    /// The set of the given permissions.
    #[must_use]
    pub const fn of(permissions: &[Permission]) -> Self {
        let mut bits = 0;
        let mut i = 0;
        while i < permissions.len() {
            bits |= permissions[i].bit();
            i += 1;
        }
        Self(bits)
    }

    /// Whether the set holds `permission`.
    #[must_use]
    pub const fn contains(self, permission: Permission) -> bool {
        self.0 & permission.bit() != 0
    }

    /// The permissions of the set, in catalog order.
    pub fn iter(self) -> impl Iterator<Item = Permission> {
        Permission::ALL
            .iter()
            .copied()
            .filter(move |p| self.contains(*p))
    }

    /// The names of the permissions, in catalog order.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        self.iter().map(Permission::name).collect()
    }
}

use Permission as P;

/// What a viewer may do: read dashboards, spectrum, images, history and system status.
const VIEWER: &[Permission] = &[
    P::DashboardView,
    P::SdrView,
    P::SpectrumView,
    P::AntennaView,
    P::SatellitesView,
    P::PluginsView,
    P::PipelinesView,
    P::ImagesView,
    P::ReceptionsView,
    P::MonitorView,
    P::AlertsView,
];

/// What an operator may do beyond a viewer: control reception, process and export images,
/// acknowledge alerts, read the logs (without the `Security` category) and the configuration.
const OPERATOR_EXTRA: &[Permission] = &[
    P::SdrControl,
    P::SpectrumControl,
    P::AntennaManage,
    P::SatellitesManage,
    P::PipelinesControl,
    P::ImagesProcess,
    P::ImagesExport,
    P::AlertsAcknowledge,
    P::LogsView,
    P::ConfigView,
];

const fn union(a: PermissionSet, b: PermissionSet) -> PermissionSet {
    PermissionSet(a.0 | b.0)
}

const VIEWER_SET: PermissionSet = PermissionSet::of(VIEWER);
const OPERATOR_SET: PermissionSet = union(VIEWER_SET, PermissionSet::of(OPERATOR_EXTRA));
const ADMIN_SET: PermissionSet = PermissionSet::all();

impl Role {
    /// The permissions of the role: the one role → permission table.
    #[must_use]
    pub const fn permissions(self) -> PermissionSet {
        match self {
            Self::Viewer => VIEWER_SET,
            Self::Operator => OPERATOR_SET,
            Self::Admin => ADMIN_SET,
        }
    }
}

/// Who asks, as the decision function sees it.
#[derive(Debug, Clone, Copy)]
pub enum Subject<'a> {
    /// Authentication is not active (no enabled administrator yet): local use without sign-in,
    /// on loopback only (`authentication.md#implementation-state`); everything is allowed.
    Unrestricted,
    /// Authentication is active and the request has no valid session.
    Anonymous,
    /// A signed-in user.
    User(&'a Principal),
    /// A verified API token (task 361, ADR-041 decision 4). It holds **no** permission, so
    /// [`authorize`] refuses it everywhere; only the check of a scope
    /// ([`crate::authorize_scope`]) accepts it.
    Token,
}

impl Subject<'_> {
    /// The permissions the subject holds.
    #[must_use]
    pub const fn granted(self) -> PermissionSet {
        match self {
            Self::Unrestricted => PermissionSet::all(),
            Self::Anonymous | Self::Token => PermissionSet::EMPTY,
            Self::User(principal) => principal.role.permissions(),
        }
    }
}

/// The single decision function: whether `subject` may use `permission`.
///
/// # Errors
///
/// [`AuthError::NotAuthenticated`] for an anonymous subject, [`AuthError::Forbidden`] for a user
/// whose role lacks the permission and for an API token, which holds no permission.
pub fn authorize(subject: Subject<'_>, permission: Permission) -> Result<(), AuthError> {
    match subject {
        Subject::Anonymous => Err(AuthError::NotAuthenticated),
        _ if subject.granted().contains(permission) => Ok(()),
        _ => Err(AuthError::Forbidden),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn principal(role: Role) -> Principal {
        Principal {
            session_id: 1,
            user_id: 1,
            name: "someone".to_owned(),
            role,
            must_change_password: false,
        }
    }

    /// The documented table (`docs/security/authorization.md#roles`): the lowest role of each
    /// permission.
    fn lowest_role(permission: Permission) -> Role {
        match permission {
            P::DashboardView
            | P::SdrView
            | P::SpectrumView
            | P::AntennaView
            | P::SatellitesView
            | P::PluginsView
            | P::PipelinesView
            | P::ImagesView
            | P::ReceptionsView
            | P::MonitorView
            | P::AlertsView => Role::Viewer,
            P::SdrControl
            | P::SpectrumControl
            | P::AntennaManage
            | P::SatellitesManage
            | P::PipelinesControl
            | P::ImagesProcess
            | P::ImagesExport
            | P::AlertsAcknowledge
            | P::LogsView
            | P::ConfigView => Role::Operator,
            P::AlertsManage
            | P::LogsSecurity
            | P::ConfigChange
            | P::SystemRestart
            | P::StorageManage
            | P::RetentionRun
            | P::BackupManage
            | P::AdministrationView
            | P::UsersManage => Role::Admin,
        }
    }

    fn rank(role: Role) -> u8 {
        match role {
            Role::Viewer => 0,
            Role::Operator => 1,
            Role::Admin => 2,
        }
    }

    #[test]
    fn the_role_matrix_equals_the_documented_table() {
        for role in Role::ALL {
            let user = principal(role);
            for &permission in Permission::ALL {
                let expected = rank(role) >= rank(lowest_role(permission));
                let decision = authorize(Subject::User(&user), permission);
                assert_eq!(decision.is_ok(), expected, "{role:?} {permission:?}");
                if !expected {
                    assert_eq!(decision, Err(AuthError::Forbidden));
                }
            }
        }
    }

    #[test]
    fn anonymous_is_unauthenticated_and_unrestricted_is_allowed() {
        for &permission in Permission::ALL {
            assert_eq!(
                authorize(Subject::Anonymous, permission),
                Err(AuthError::NotAuthenticated)
            );
            assert_eq!(authorize(Subject::Unrestricted, permission), Ok(()));
        }
    }

    #[test]
    fn a_token_holds_no_permission_and_is_refused_everywhere() {
        assert!(Subject::Token.granted().names().is_empty());
        for &permission in Permission::ALL {
            assert_eq!(
                authorize(Subject::Token, permission),
                Err(AuthError::Forbidden)
            );
        }
    }

    #[test]
    fn names_are_unique_well_formed_and_round_trip() {
        assert!(Permission::ALL.len() <= 32);
        for &permission in Permission::ALL {
            assert_eq!(Permission::from_name(permission.name()), Some(permission));
            let (area, action) = permission.name().split_once('.').unwrap();
            assert!(!area.is_empty() && !action.is_empty());
        }
        let mut names: Vec<_> = Permission::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Permission::ALL.len());
        assert_eq!(Permission::from_name("root.all"), None);
    }

    #[test]
    fn sets_list_their_names_in_catalog_order() {
        let set = PermissionSet::of(&[P::MonitorView, P::DashboardView]);
        assert_eq!(set.names(), vec!["dashboard.view", "monitor.view"]);
        assert_eq!(PermissionSet::all().iter().count(), Permission::ALL.len());
        assert!(PermissionSet::EMPTY.names().is_empty());
    }
}
