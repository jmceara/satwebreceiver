// SPDX-License-Identifier: GPL-3.0-or-later

//! The tokens of the external API (task 361, `docs/architecture/decisions/ADR-041-public-api.md`
//! decisions 3 and 4): the token, the closed catalog of scopes, the causes that end a token, the
//! events for the security log and the subject a verified token gives.
//!
//! A token is `swrt_` and 64 lowercase hexadecimal digits (256 bits from the operating system
//! random source). The store keeps only the SHA-256 of the whole text and the first 8 digits, for
//! the list. Its debug output is redacted and it has no `Display`.

use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use crate::error::AuthError;
use crate::permission::{Permission, PermissionSet};
use crate::token::{TOKEN_BYTES, TOKEN_TEXT_LEN, hex};
use crate::user::Role;

/// The text every token starts with: lets a secret scanner and the log redaction find it, and
/// differs from the session cookie.
pub const API_TOKEN_PREFIX: &str = "swrt_";
/// Length of the text of a token.
pub const API_TOKEN_LEN: usize = API_TOKEN_PREFIX.len() + TOKEN_TEXT_LEN;
/// Digits of the random part kept for the list.
pub const VISIBLE_DIGITS: usize = swr_storage::credentials::api_tokens::API_TOKEN_PREFIX_LEN;
/// Live tokens each user may have.
pub const MAX_TOKENS_PER_USER: u32 = 10;
/// Live tokens in all.
pub const MAX_TOKENS_TOTAL: u32 = 50;
/// Shortest expiry, in days.
pub const MIN_EXPIRY_DAYS: u32 = 1;
/// Longest expiry, in days.
pub const MAX_EXPIRY_DAYS: u32 = 365;
/// Expiry when none is given, in days.
pub const DEFAULT_EXPIRY_DAYS: u32 = 90;
/// Longest token name, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// The last use of a token is written to the store at most once per this interval.
pub const LAST_USE_WRITE_INTERVAL: Duration = Duration::from_mins(1);
/// A use from another address is reported at most once per this interval for each token.
pub const ADDRESS_EVENT_INTERVAL: Duration = Duration::from_hours(1);
/// Ended and expired tokens are removed from the store after this long.
pub const KEEP_ENDED: Duration = Duration::from_hours(30 * 24);

/// A token of the external API. Its debug output is redacted; it has no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiToken(String);

impl ApiToken {
    /// A new token from the operating system random source.
    ///
    /// # Errors
    ///
    /// [`AuthError::Failed`] when the random source fails.
    pub fn generate() -> Result<Self, AuthError> {
        let mut bytes = [0u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| AuthError::Failed("random source"))?;
        let token = Self(format!("{API_TOKEN_PREFIX}{}", hex(&bytes)));
        bytes.fill(0);
        Ok(token)
    }

    /// The token of a header value: `swrt_` and exactly 64 lowercase hexadecimal digits, else
    /// `None` (malformed, truncated or of another form).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(API_TOKEN_PREFIX)?;
        (digits.len() == TOKEN_TEXT_LEN
            && digits
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| Self(text.to_owned()))
    }

    /// Whether a header value has the form of a token's start (`swrt_`): what the routes outside
    /// the external API refuse, valid or not.
    #[must_use]
    pub fn looks_like(text: &str) -> bool {
        text.starts_with(API_TOKEN_PREFIX)
    }

    /// The text shown once to its owner.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The SHA-256 of the whole text, in lowercase hexadecimal: what the store keeps.
    #[must_use]
    pub fn hash(&self) -> String {
        hex(&Sha256::digest(self.0.as_bytes()))
    }

    /// The first digits after `swrt_`, kept to recognize the token in a list.
    #[must_use]
    pub fn visible(&self) -> String {
        self.0[API_TOKEN_PREFIX.len()..][..VISIBLE_DIGITS].to_owned()
    }
}

impl std::fmt::Debug for ApiToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(swr_core::REDACTED)
    }
}

macro_rules! scopes {
    ($($variant:ident => $name:literal, $permission:ident;)+) => {
        /// A scope of the closed catalog: what a token may open. Each maps to one permission the
        /// owner's role must also have. No scope includes another and there is no "all".
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Scope {
            $(
                #[doc = concat!("`", $name, "`.")]
                $variant,
            )+
        }

        impl Scope {
            /// Every scope, in catalog order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The stable name, as stored and sent.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            /// The permission the owner's role must have for this scope to open anything.
            #[must_use]
            pub const fn permission(self) -> Permission {
                match self { $(Self::$variant => Permission::$permission),+ }
            }
        }
    };
}

scopes! {
    StatusRead => "status:read", DashboardView;
    SatellitesRead => "satellites:read", SatellitesView;
    ReceptionsRead => "receptions:read", ReceptionsView;
    ProductsRead => "products:read", ImagesView;
    ProductsDownload => "products:download", ImagesExport;
    QualityRead => "quality:read", ReceptionsView;
    AlertsRead => "alerts:read", AlertsView;
}

impl Scope {
    /// The scope of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|scope| scope.name() == name)
    }

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// A set of scopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScopeSet(u8);

impl ScopeSet {
    /// No scope.
    pub const EMPTY: Self = Self(0);

    /// The set of the given scopes.
    #[must_use]
    pub fn of(scopes: &[Scope]) -> Self {
        Self(scopes.iter().fold(0, |bits, scope| bits | scope.bit()))
    }

    /// The set of the given names; `None` when one is not in the catalog (unknown names are
    /// refused, never ignored).
    #[must_use]
    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        names.into_iter().try_fold(Self::EMPTY, |set, name| {
            Scope::from_name(name).map(|scope| Self(set.0 | scope.bit()))
        })
    }

    /// The set of a stored list: scope names separated by commas.
    #[must_use]
    pub fn from_stored(text: &str) -> Option<Self> {
        Self::from_names(text.split(',')).filter(|set| !set.is_empty())
    }

    /// The text that is stored: names in catalog order, separated by commas.
    #[must_use]
    pub fn to_stored(self) -> String {
        self.names().join(",")
    }

    /// Whether the set is empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether the set holds `scope`.
    #[must_use]
    pub const fn contains(self, scope: Scope) -> bool {
        self.0 & scope.bit() != 0
    }

    /// The scopes of the set, in catalog order.
    pub fn iter(self) -> impl Iterator<Item = Scope> {
        Scope::ALL
            .iter()
            .copied()
            .filter(move |scope| self.contains(*scope))
    }

    /// The names of the scopes, in catalog order.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        self.iter().map(Scope::name).collect()
    }
}

/// Why a token ended before its expiry. The names are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TokenEnd {
    /// An administrator revoked it.
    Revoked,
    /// Its owner was disabled.
    UserDisabled,
    /// Its owner was removed.
    UserDeleted,
    /// An administrator reset the password of its owner.
    PasswordReset,
    /// Its owner changed the own password and asked to revoke the tokens.
    PasswordChanged,
}

impl TokenEnd {
    /// Every cause.
    pub const ALL: [Self; 5] = [
        Self::Revoked,
        Self::UserDisabled,
        Self::UserDeleted,
        Self::PasswordReset,
        Self::PasswordChanged,
    ];

    /// The stored and logged name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Revoked => "revoked",
            Self::UserDisabled => "user_disabled",
            Self::UserDeleted => "user_deleted",
            Self::PasswordReset => "password_reset",
            Self::PasswordChanged => "password_changed",
        }
    }

    /// The cause of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.name() == name)
    }
}

/// Where a token stands, as listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenState {
    /// Not revoked and not expired.
    Active,
    /// Past its expiry.
    Expired,
    /// Ended by someone or by a change of its owner.
    Revoked(TokenEnd),
}

/// A token as listed for the administration. Never carries the token, its hash or more of its
/// digits than the visible prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenInfo {
    /// Public identifier, never reused.
    pub id: i64,
    /// The owner.
    pub user_id: i64,
    /// The stored name of the owner.
    pub owner_name: String,
    /// The name given to the token.
    pub name: String,
    /// The first 8 digits after `swrt_`.
    pub prefix: String,
    /// What the token may open.
    pub scopes: ScopeSet,
    /// Creation time.
    pub created_at: SystemTime,
    /// Expiry time.
    pub expires_at: SystemTime,
    /// Last recorded use (at most [`LAST_USE_WRITE_INTERVAL`] behind).
    pub last_used_at: Option<SystemTime>,
    /// Client address of the last recorded use.
    pub last_used_address: Option<String>,
    /// Where the token stands.
    pub state: TokenState,
}

/// A token just created. The only moment its text exists outside the client.
#[derive(Debug)]
pub struct CreatedToken {
    /// The token, shown once.
    pub token: ApiToken,
    /// Its listing.
    pub info: TokenInfo,
}

/// What an administrator gives to create a token.
#[derive(Debug, Clone)]
pub struct NewToken {
    /// The name, 1 to [`MAX_NAME_CHARS`] characters without a control character.
    pub name: String,
    /// The scope names, at least one, all in the catalog.
    pub scopes: Vec<String>,
    /// Days until expiry, [`MIN_EXPIRY_DAYS`] to [`MAX_EXPIRY_DAYS`]; `None` for the default.
    pub expires_in_days: Option<u32>,
}

/// An event of the life of a token, for the `Security` log. It carries the identifier and name
/// of the token and its owner, and never the token, its hash or its digits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenEvent {
    /// A token was created.
    Created {
        /// The token.
        id: i64,
        /// Its owner.
        user_id: i64,
        /// Its name.
        name: String,
        /// Its scopes.
        scopes: ScopeSet,
        /// Its expiry.
        expires_at: SystemTime,
    },
    /// A token was revoked.
    Revoked {
        /// The token.
        id: i64,
        /// Its owner.
        user_id: i64,
        /// Its name.
        name: String,
        /// Why.
        cause: TokenEnd,
    },
    /// A token was found past its expiry, once for each run of the service.
    Expired {
        /// The token.
        id: i64,
        /// Its owner.
        user_id: i64,
        /// Its name.
        name: String,
    },
    /// A token was used for the first time.
    FirstUsed {
        /// The token.
        id: i64,
        /// Its owner.
        user_id: i64,
        /// Its name.
        name: String,
        /// The client address.
        address: String,
    },
    /// A token was used from another address than the last one (at most once an hour for each
    /// token).
    NewAddress {
        /// The token.
        id: i64,
        /// Its owner.
        user_id: i64,
        /// Its name.
        name: String,
        /// The client address.
        address: String,
    },
}

/// A verified token: who it acts for and what it may open. Its permissions are the scopes **and**
/// the present permissions of the owner's role; it never holds more than either.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiPrincipal {
    /// The token.
    pub token_id: i64,
    /// The owner.
    pub user_id: i64,
    /// The name of the token.
    pub name: String,
    /// The scopes of the token.
    pub scopes: ScopeSet,
    /// The present role of the owner.
    pub role: Role,
}

impl ApiPrincipal {
    /// Whether the token has `scope` and the owner's role has the permission behind it.
    #[must_use]
    pub fn allows(&self, scope: Scope) -> bool {
        self.scopes.contains(scope) && self.role.permissions().contains(scope.permission())
    }

    /// The scopes the token can use now: those it has whose permission the owner's role has.
    #[must_use]
    pub fn effective_scopes(&self) -> ScopeSet {
        ScopeSet::of(
            &self
                .scopes
                .iter()
                .filter(|s| self.allows(*s))
                .collect::<Vec<_>>(),
        )
    }

    /// The permissions behind the scopes the token can use now. A subset of the owner's role.
    #[must_use]
    pub fn permissions(&self) -> PermissionSet {
        let permissions: Vec<Permission> = self
            .effective_scopes()
            .iter()
            .map(Scope::permission)
            .collect();
        PermissionSet::of(&permissions)
    }
}

/// Checks a verified token for a scope: the only check a token passes (`authorize` refuses it
/// everywhere).
///
/// # Errors
///
/// [`AuthError::ScopeMissing`] naming the scope when the token lacks it or the owner's role lost
/// the permission behind it.
pub fn authorize_scope(principal: &ApiPrincipal, scope: Scope) -> Result<(), AuthError> {
    if principal.allows(scope) {
        Ok(())
    } else {
        Err(AuthError::ScopeMissing {
            scope: scope.name(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str) -> ApiToken {
        ApiToken::parse(text).unwrap()
    }

    #[test]
    fn tokens_are_random_prefixed_hexadecimal_and_parse_back() {
        let a = ApiToken::generate().unwrap();
        let b = ApiToken::generate().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.expose().len(), API_TOKEN_LEN);
        assert!(a.expose().starts_with("swrt_"));
        assert_eq!(ApiToken::parse(a.expose()), Some(a.clone()));
        assert_eq!(a.visible().len(), VISIBLE_DIGITS);
        assert!(a.expose().contains(&a.visible()));
    }

    #[test]
    fn malformed_truncated_and_foreign_forms_do_not_parse() {
        let good = format!("swrt_{}", "a".repeat(64));
        assert!(ApiToken::parse(&good).is_some());
        for bad in [
            String::new(),
            "swrt_".to_owned(),
            format!("swrt_{}", "a".repeat(63)),
            format!("swrt_{}", "a".repeat(65)),
            format!("swrt_{}", "A".repeat(64)),
            format!("swrt_{}", "g".repeat(64)),
            format!("SWRT_{}", "a".repeat(64)),
            format!(" swrt_{}", "a".repeat(64)),
            format!("swrt_{} ", "a".repeat(64)),
            "a".repeat(64),
            format!("swrs_{}", "a".repeat(64)),
        ] {
            assert!(ApiToken::parse(&bad).is_none(), "{bad:?}");
        }
        assert!(ApiToken::looks_like("swrt_abc"));
        assert!(!ApiToken::looks_like("Basic abc"));
    }

    #[test]
    fn the_store_keeps_a_hash_of_the_whole_text_that_is_not_the_token() {
        let t = token(&format!("swrt_{}", "0".repeat(64)));
        let hash = t.hash();
        assert_eq!(hash.len(), 64);
        assert!(!t.expose().contains(&hash));
        assert_eq!(
            hash,
            hex(&Sha256::digest(
                format!("swrt_{}", "0".repeat(64)).as_bytes()
            ))
        );
        assert_ne!(
            hash,
            crate::token::SessionToken::parse(&"0".repeat(64))
                .unwrap()
                .hash(),
            "the prefix is part of what is hashed"
        );
        assert!(!format!("{t:?}").contains("000"));
    }

    #[test]
    fn scopes_are_a_closed_catalog_that_round_trips() {
        assert_eq!(Scope::ALL.len(), 7);
        let mut names: Vec<_> = Scope::ALL.iter().map(|s| s.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Scope::ALL.len());
        for &scope in Scope::ALL {
            assert_eq!(Scope::from_name(scope.name()), Some(scope));
        }
        for unknown in [
            "",
            "all",
            "status",
            "status:write",
            "STATUS:READ",
            "status:read ",
        ] {
            assert_eq!(Scope::from_name(unknown), None, "{unknown:?}");
            assert!(ScopeSet::from_names(["status:read", unknown]).is_none());
        }
        let set = ScopeSet::from_names(["products:read", "status:read"]).unwrap();
        assert_eq!(set.names(), ["status:read", "products:read"]);
        assert_eq!(ScopeSet::from_stored(&set.to_stored()), Some(set));
        assert_eq!(ScopeSet::from_stored(""), None);
        assert_eq!(ScopeSet::from_stored("status:read,nope"), None);
        assert!(ScopeSet::EMPTY.is_empty() && !set.is_empty());
    }

    #[test]
    fn no_scope_adds_a_permission_and_the_mask_keeps_its_width() {
        assert!(
            Permission::ALL.len() <= 30,
            "ADR-041 decision 4: 30 of 32 bits"
        );
        for &scope in Scope::ALL {
            assert!(Permission::ALL.contains(&scope.permission()));
        }
    }

    #[test]
    fn a_token_never_holds_more_than_its_scopes_nor_than_the_role_of_its_owner() {
        let principal = |role, scopes: &[Scope]| ApiPrincipal {
            token_id: 1,
            user_id: 1,
            name: "t".into(),
            scopes: ScopeSet::of(scopes),
            role,
        };
        let all = ScopeSet::of(Scope::ALL);
        let admin = principal(Role::Admin, Scope::ALL);
        for &scope in Scope::ALL {
            assert_eq!(authorize_scope(&admin, scope), Ok(()));
        }
        assert_eq!(admin.effective_scopes(), all);
        let narrow = principal(Role::Admin, &[Scope::StatusRead]);
        assert_eq!(authorize_scope(&narrow, Scope::StatusRead), Ok(()));
        assert_eq!(
            authorize_scope(&narrow, Scope::ProductsRead),
            Err(AuthError::ScopeMissing {
                scope: "products:read"
            })
        );
        // Demoted: the download needs `images.export`, which a viewer lacks.
        let viewer = principal(Role::Viewer, Scope::ALL);
        assert!(!viewer.allows(Scope::ProductsDownload));
        assert!(viewer.allows(Scope::ProductsRead));
        assert_eq!(
            authorize_scope(&viewer, Scope::ProductsDownload),
            Err(AuthError::ScopeMissing {
                scope: "products:download"
            })
        );
        for role in Role::ALL {
            let p = principal(role, Scope::ALL);
            for permission in p.permissions().iter() {
                assert!(role.permissions().contains(permission), "{role:?}");
            }
        }
        assert!(
            principal(Role::Viewer, &[])
                .permissions()
                .names()
                .is_empty()
        );
    }

    #[test]
    fn end_causes_round_trip_and_fit_the_store() {
        for cause in TokenEnd::ALL {
            assert_eq!(TokenEnd::from_name(cause.name()), Some(cause));
            assert!(cause.name().len() <= swr_storage::credentials::MAX_CAUSE_BYTES);
        }
        assert_eq!(TokenEnd::from_name("other"), None);
    }
}
