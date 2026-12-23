// SPDX-License-Identifier: GPL-3.0-or-later

//! The API tokens of the service (task 361), time controlled by the injected clock.

use super::*;
use crate::api_token::{
    ApiPrincipal, ApiToken, CreatedToken, MAX_TOKENS_PER_USER, MAX_TOKENS_TOTAL, NewToken, Scope,
    ScopeSet, TokenEnd, TokenEvent, TokenState, authorize_scope,
};

const DAY: Duration = Duration::from_hours(24);
const ALMOST_TWO_DAYS: Duration = Duration::from_secs(2 * 86_400 - 1);

fn request(name: &str, scopes: &[&str], days: Option<u32>) -> NewToken {
    NewToken {
        name: name.to_owned(),
        scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
        expires_in_days: days,
    }
}

impl Station {
    fn try_create(&self, owner: i64, request: NewToken) -> Result<CreatedToken, AuthError> {
        self.rt
            .block_on(self.auth.create_api_token(owner, pw(PASSWORD), request))
    }

    fn create(&self, owner: i64, scopes: &[&str], days: Option<u32>) -> CreatedToken {
        self.try_create(owner, request("reader", scopes, days))
            .unwrap()
    }

    fn verify(&self, token: &ApiToken) -> Result<ApiPrincipal, AuthError> {
        self.verify_with(&self.auth, token.expose())
    }

    fn verify_with(&self, auth: &Authenticator, text: &str) -> Result<ApiPrincipal, AuthError> {
        self.rt.block_on(auth.verify_api_token(text, "192.0.2.50"))
    }
}

fn events(auth: &Authenticator) -> swr_core::Subscription<TokenEvent> {
    auth.token_events().subscribe(64)
}

fn taken(subscription: &swr_core::Subscription<TokenEvent>) -> Vec<TokenEvent> {
    std::iter::from_fn(|| subscription.try_recv())
        .map(|delivery| delivery.event)
        .collect()
}

fn invalid(result: Result<ApiPrincipal, AuthError>) {
    assert_eq!(result.err(), Some(AuthError::TokenInvalid));
}

#[test]
fn a_token_is_created_once_verified_listed_expired_and_purged() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let seen = events(&s.auth);
    let created = s.create(admin.id, &["status:read", "products:read"], Some(2));
    assert!(created.token.expose().starts_with("swrt_"));
    assert_eq!(created.info.prefix, created.token.visible());
    assert_eq!(created.info.state, TokenState::Active);
    assert_eq!(created.info.owner_name, "admin");
    assert_eq!(created.info.expires_at, clock.wall() + 2 * DAY);

    let principal = s.verify(&created.token).unwrap();
    assert_eq!(principal.user_id, admin.id);
    assert_eq!(principal.token_id, created.info.id);
    assert_eq!(
        principal.scopes,
        ScopeSet::of(&[Scope::StatusRead, Scope::ProductsRead])
    );
    assert_eq!(principal.role, Role::Admin);
    assert_eq!(authorize_scope(&principal, Scope::StatusRead), Ok(()));
    assert_eq!(
        authorize_scope(&principal, Scope::AlertsRead),
        Err(AuthError::ScopeMissing {
            scope: "alerts:read"
        })
    );

    // The list shows the last use and its address, never the token.
    let list = s.rt.block_on(s.auth.list_api_tokens(None)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].last_used_address.as_deref(), Some("192.0.2.50"));
    assert!(list[0].last_used_at.is_some());
    assert!(!format!("{list:?}").contains(created.token.expose()));
    assert!(!format!("{list:?}").contains(&created.token.hash()));

    // Boundary: one second before the expiry, then at it; monotonic time decides.
    clock.advance(ALMOST_TWO_DAYS);
    assert!(s.verify(&created.token).is_ok());
    clock.advance(Duration::from_secs(1));
    invalid(s.verify(&created.token));
    invalid(s.verify(&created.token));
    let list = s.rt.block_on(s.auth.list_api_tokens(None)).unwrap();
    assert_eq!(list[0].state, TokenState::Expired);

    let log = taken(&seen);
    assert!(matches!(log[0], TokenEvent::Created { .. }));
    assert!(matches!(log[1], TokenEvent::FirstUsed { .. }));
    assert_eq!(
        log.iter()
            .filter(|e| matches!(e, TokenEvent::Expired { .. }))
            .count(),
        1,
        "the expiry is reported once"
    );

    // Purge: kept 30 days after the expiry, then removed (store and memory).
    clock.advance(KEEP_ENDED_MINUS_ONE);
    let kept = s.rt.block_on(s.auth.purge_api_tokens()).unwrap();
    assert_eq!(kept.removed, 0);
    clock.advance(Duration::from_secs(2));
    let gone = s.rt.block_on(s.auth.purge_api_tokens()).unwrap();
    assert_eq!(gone.removed, 1);
    assert!(
        s.rt.block_on(s.auth.list_api_tokens(None))
            .unwrap()
            .is_empty()
    );
    invalid(s.verify(&created.token));
}

const KEEP_ENDED_MINUS_ONE: Duration = Duration::from_secs(30 * 86_400 - 1);

#[test]
fn input_is_checked_and_the_owner_password_is_asked_again() {
    let (s, _clock) = timed_station();
    let admin = s.admin("admin");
    let problem = |result: Result<CreatedToken, AuthError>| match result.unwrap_err() {
        AuthError::InvalidRequest { fields } => fields,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        problem(s.try_create(admin.id, request("", &["status:read"], None))),
        [("name", "auth.invalid_name")]
    );
    assert_eq!(
        problem(s.try_create(admin.id, request(&"x".repeat(65), &["status:read"], None))),
        [("name", "auth.invalid_name")]
    );
    assert_eq!(
        problem(s.try_create(admin.id, request("bad\nname", &["status:read"], None))),
        [("name", "auth.invalid_name")]
    );
    assert_eq!(
        problem(s.try_create(admin.id, request("a", &[], None))),
        [("scopes", "auth.invalid_scope")]
    );
    assert_eq!(
        problem(s.try_create(admin.id, request("a", &["status:read", "all"], None))),
        [("scopes", "auth.invalid_scope")],
        "an unknown scope is refused, not ignored"
    );
    for days in [0, 366] {
        assert_eq!(
            problem(s.try_create(admin.id, request("a", &["status:read"], Some(days)))),
            [("expiresInDays", "auth.invalid_expiry")]
        );
    }
    assert!(
        s.try_create(admin.id, request("a", &["status:read"], Some(365)))
            .is_ok()
    );
    assert!(
        s.try_create(
            admin.id,
            request(&"x".repeat(64), &["status:read"], Some(1))
        )
        .is_ok()
    );
    let default = s.create(admin.id, &["status:read"], None);
    assert_eq!(
        default
            .info
            .expires_at
            .duration_since(default.info.created_at)
            .unwrap(),
        90 * DAY
    );
    // The password again: wrong, empty, over-long.
    let with = |password: &str| {
        s.rt.block_on(s.auth.create_api_token(
            admin.id,
            pw(password),
            request("a", &["status:read"], None),
        ))
    };
    assert_eq!(
        with("not the password").err(),
        Some(AuthError::CurrentPasswordIncorrect)
    );
    assert!(matches!(
        with("").err(),
        Some(AuthError::InvalidRequest { .. })
    ));
    assert!(matches!(
        with(&"p".repeat(500)).err(),
        Some(AuthError::InvalidRequest { .. })
    ));
    assert_eq!(
        s.try_create(admin.id + 100, request("a", &["status:read"], None))
            .err(),
        Some(AuthError::UserNotFound)
    );
}

#[test]
fn the_limits_are_ten_for_each_user_and_fifty_in_all() {
    let (s, _clock) = timed_station();
    let first = s.admin("admin0");
    let mut tokens = Vec::new();
    for _ in 0..MAX_TOKENS_PER_USER {
        tokens.push(s.create(first.id, &["status:read"], None));
    }
    assert_eq!(
        s.try_create(first.id, request("one more", &["status:read"], None))
            .err(),
        Some(AuthError::TokenLimit)
    );
    // A revoked token frees a place.
    s.rt.block_on(s.auth.revoke_api_token(tokens[0].info.id))
        .unwrap();
    tokens.push(s.create(first.id, &["status:read"], None));
    let mut count = MAX_TOKENS_PER_USER;
    for n in 1..5 {
        let owner = s.admin(&format!("admin{n}"));
        for _ in 0..MAX_TOKENS_PER_USER {
            s.create(owner.id, &["status:read"], None);
            count += 1;
        }
    }
    assert_eq!(count, MAX_TOKENS_TOTAL);
    let sixth = s.admin("admin5");
    assert_eq!(
        s.try_create(sixth.id, request("one more", &["status:read"], None))
            .err(),
        Some(AuthError::TokenLimit),
        "the station is full"
    );
    for token in &tokens[1..] {
        assert!(
            s.verify(&token.token).is_ok(),
            "the refusals revoked nothing"
        );
    }
}

#[test]
fn permissions_are_the_scopes_and_the_present_role_of_the_owner() {
    let (s, _clock) = timed_station();
    s.admin("admin");
    let owner = s.user("operator1", Role::Operator);
    let created = s.create(
        owner.id,
        &["products:read", "products:download", "alerts:read"],
        None,
    );
    let principal = s.verify(&created.token).unwrap();
    assert_eq!(authorize_scope(&principal, Scope::ProductsDownload), Ok(()));
    assert_eq!(
        principal.permissions().names(),
        ["images.view", "images.export", "alerts.view"]
    );
    // Demoted: the next request has less, with no new token and no revocation.
    s.rt.block_on(s.auth.set_role(owner.id, Role::Viewer))
        .unwrap();
    let principal = s.verify(&created.token).unwrap();
    assert_eq!(principal.role, Role::Viewer);
    assert_eq!(
        authorize_scope(&principal, Scope::ProductsDownload),
        Err(AuthError::ScopeMissing {
            scope: "products:download"
        })
    );
    assert_eq!(authorize_scope(&principal, Scope::ProductsRead), Ok(()));
    for permission in principal.permissions().iter() {
        assert!(Role::Viewer.permissions().contains(permission));
    }
    // Promoted again: what the token was given comes back, nothing more.
    s.rt.block_on(s.auth.set_role(owner.id, Role::Admin))
        .unwrap();
    let principal = s.verify(&created.token).unwrap();
    assert_eq!(authorize_scope(&principal, Scope::ProductsDownload), Ok(()));
    assert_eq!(
        authorize_scope(&principal, Scope::StatusRead),
        Err(AuthError::ScopeMissing {
            scope: "status:read"
        })
    );
    // A token is not a user: `authorize` refuses it for every permission.
    for &permission in crate::Permission::ALL {
        assert_eq!(
            crate::authorize(crate::Subject::Token, permission),
            Err(AuthError::Forbidden)
        );
    }
}

#[test]
fn disabling_removing_or_resetting_the_owner_revokes_at_once_and_for_good() {
    let (s, _clock) = timed_station();
    s.admin("admin");
    let seen = events(&s.auth);

    let disabled = s.user("disabled1", Role::Operator);
    let token = s.create(disabled.id, &["status:read"], None);
    assert!(s.verify(&token.token).is_ok());
    s.rt.block_on(s.auth.set_enabled(disabled.id, false))
        .unwrap();
    invalid(s.verify(&token.token));
    s.rt.block_on(s.auth.set_enabled(disabled.id, true))
        .unwrap();
    invalid(s.verify(&token.token));
    let list =
        s.rt.block_on(s.auth.list_api_tokens(Some(disabled.id)))
            .unwrap();
    assert_eq!(list[0].state, TokenState::Revoked(TokenEnd::UserDisabled));
    assert_eq!(
        s.try_create(disabled.id, request("x", &["status:read"], None))
            .map(|t| t.info.state)
            .unwrap(),
        TokenState::Active,
        "an enabled user creates a new one"
    );

    let removed = s.user("removed1", Role::Operator);
    let token = s.create(removed.id, &["status:read"], None);
    s.rt.block_on(s.auth.delete_user(removed.id)).unwrap();
    invalid(s.verify(&token.token));
    assert!(
        s.rt.block_on(s.auth.list_api_tokens(Some(removed.id)))
            .unwrap()
            .is_empty()
    );

    let reset = s.user("reset1", Role::Operator);
    let token = s.create(reset.id, &["status:read"], None);
    s.rt.block_on(s.auth.reset_password(reset.id, pw("another long password")))
        .unwrap();
    invalid(s.verify(&token.token));
    let list =
        s.rt.block_on(s.auth.list_api_tokens(Some(reset.id)))
            .unwrap();
    assert_eq!(list[0].state, TokenState::Revoked(TokenEnd::PasswordReset));

    let causes: Vec<TokenEnd> = taken(&seen)
        .into_iter()
        .filter_map(|e| match e {
            TokenEvent::Revoked { cause, name, .. } => {
                assert!(!name.is_empty());
                Some(cause)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        causes,
        [
            TokenEnd::UserDisabled,
            TokenEnd::UserDeleted,
            TokenEnd::PasswordReset
        ]
    );
}

#[test]
fn an_administrator_revokes_one_token_or_all_of_a_user() {
    let (s, _clock) = timed_station();
    let admin = s.admin("admin");
    let seen = events(&s.auth);
    let one = s.create(admin.id, &["status:read"], None);
    let two = s.create(admin.id, &["status:read"], None);
    let three = s.create(admin.id, &["status:read"], None);
    let info = s.rt.block_on(s.auth.revoke_api_token(one.info.id)).unwrap();
    assert_eq!(info.state, TokenState::Revoked(TokenEnd::Revoked));
    invalid(s.verify(&one.token));
    assert_eq!(
        s.rt.block_on(s.auth.revoke_api_token(one.info.id)).err(),
        Some(AuthError::TokenNotFound),
        "not twice"
    );
    assert_eq!(
        s.rt.block_on(s.auth.revoke_api_token(9_999)).err(),
        Some(AuthError::TokenNotFound)
    );
    assert_eq!(
        s.rt.block_on(
            s.auth
                .revoke_api_tokens_of(admin.id, TokenEnd::PasswordChanged)
        )
        .unwrap(),
        2
    );
    invalid(s.verify(&two.token));
    invalid(s.verify(&three.token));
    assert_eq!(
        s.rt.block_on(s.auth.revoke_api_tokens_of(admin.id, TokenEnd::Revoked))
            .unwrap(),
        0
    );
    let revoked = taken(&seen)
        .into_iter()
        .filter(|e| matches!(e, TokenEvent::Revoked { .. }))
        .count();
    assert_eq!(revoked, 3, "each revocation is reported once");
}

#[test]
fn malformed_truncated_and_unknown_tokens_are_the_same_refusal_and_never_read_the_store() {
    let (s, _clock) = timed_station();
    let admin = s.admin("admin");
    let good = s.create(admin.id, &["status:read"], None);
    assert!(s.verify(&good.token).is_ok(), "loads the store once");
    let text = good.token.expose().to_owned();
    let unknown = ApiToken::generate().unwrap();
    let bad: Vec<String> = vec![
        String::new(),
        "swrt_".into(),
        text[..text.len() - 1].to_owned(),
        format!("{text}0"),
        text.to_uppercase(),
        text.replacen("swrt_", "swrs_", 1),
        text[5..].to_owned(),
        format!(" {text}"),
        unknown.expose().to_owned(),
    ];
    // Shut the store down: only a token in memory can still be verified.
    let _ = s.database.shutdown(Duration::from_secs(5));
    for text in &bad {
        invalid(s.verify_with(&s.auth, text));
    }
    assert!(
        s.verify(&good.token).is_ok(),
        "known tokens need no store read"
    );
}

#[test]
fn the_token_is_in_no_table_log_event_or_debug_output() {
    let (s, _clock) = timed_station();
    let admin = s.admin("admin");
    let seen = events(&s.auth);
    let created = s.create(admin.id, &["status:read"], None);
    s.verify(&created.token).unwrap();
    s.rt.block_on(s.auth.revoke_api_token(created.info.id))
        .unwrap();
    let text = created.token.expose().to_owned();
    let digits = &text[5..];
    for shown in [
        format!("{created:?}"),
        format!("{:?}", created.token),
        format!("{:?}", s.auth),
        format!("{:?}", taken(&seen)),
        format!("{:?}", s.rt.block_on(s.auth.list_api_tokens(None)).unwrap()),
        format!("{:?}", AuthError::TokenInvalid),
    ] {
        assert!(!shown.contains(&text) && !shown.contains(digits), "{shown}");
    }
    // The store file keeps the hash, not the token, not even its digits.
    let mut bytes = Vec::new();
    for entry in std::fs::read_dir(s.dir.path()).unwrap() {
        bytes.extend(std::fs::read(entry.unwrap().path()).unwrap());
    }
    let contains = |needle: &str| {
        bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
    };
    assert!(!contains(&text) && !contains(digits));
    assert!(contains(&created.token.hash()));
}

#[test]
fn a_restart_keeps_the_tokens_and_their_ages() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let created = s.create(admin.id, &["status:read"], Some(3));
    clock.advance(DAY);
    let restarted = s.restarted(&clock);
    assert!(s.verify_with(&restarted, created.token.expose()).is_ok());
    clock.advance(ALMOST_TWO_DAYS);
    assert!(s.verify_with(&restarted, created.token.expose()).is_ok());
    clock.advance(Duration::from_secs(1));
    invalid(s.verify_with(&restarted, created.token.expose()));
    // A revocation by the first service is seen by one that starts afterwards.
    let other = s.create(admin.id, &["status:read"], Some(30));
    s.rt.block_on(s.auth.revoke_api_token(other.info.id))
        .unwrap();
    let again = s.restarted(&clock);
    invalid(s.verify_with(&again, other.token.expose()));
    let _ = restarted.shutdown(Duration::from_secs(5));
    let _ = again.shutdown(Duration::from_secs(5));
}

#[test]
fn the_wall_clock_moved_within_a_run_changes_nothing() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let created = s.create(admin.id, &["status:read"], Some(1));
    clock.jump_wall(true, 10 * DAY);
    assert!(s.verify(&created.token).is_ok(), "forward: not expired");
    clock.jump_wall(false, 30 * DAY);
    assert!(s.verify(&created.token).is_ok(), "backward: still valid");
    clock.advance(DAY);
    invalid(s.verify(&created.token));
    clock.jump_wall(false, 100 * DAY);
    invalid(s.verify(&created.token));
}

#[test]
fn a_clock_behind_the_stored_times_refuses_without_writing_and_recovers() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let created = s.create(admin.id, &["status:read"], Some(30));
    let list_before = s.rt.block_on(s.auth.list_api_tokens(None)).unwrap();

    // Behind by more than the tolerance: a service that starts now refuses the token.
    clock.jump_wall(false, Duration::from_secs(600));
    let restarted = s.restarted(&clock);
    invalid(s.verify_with(&restarted, created.token.expose()));
    invalid(s.verify_with(&restarted, created.token.expose()));
    assert_eq!(
        s.rt.block_on(restarted.create_api_token(
            admin.id,
            pw(PASSWORD),
            request("late", &["status:read"], None)
        ))
        .err(),
        Some(AuthError::ClockNotReliable)
    );
    let purged = s.rt.block_on(restarted.purge_api_tokens()).unwrap();
    assert_eq!(purged.removed, 0);
    let list = s.rt.block_on(s.auth.list_api_tokens(None)).unwrap();
    assert_eq!(list, list_before, "the refusals wrote nothing");
    assert_eq!(list[0].state, TokenState::Active, "and revoked nothing");

    // A small step back is a correction of the clock, not a fault.
    clock.jump_wall(true, Duration::from_secs(600));
    clock.jump_wall(false, Duration::from_secs(60));
    let small = s.restarted(&clock);
    assert!(s.verify_with(&small, created.token.expose()).is_ok());

    // The clock is right again: the same service takes the token back, no new token needed.
    clock.jump_wall(true, Duration::from_secs(60));
    assert!(s.verify_with(&restarted, created.token.expose()).is_ok());

    // Far ahead at the start: expired for that service, and back again when the clock is right.
    clock.jump_wall(true, 60 * DAY);
    let ahead = s.restarted(&clock);
    invalid(s.verify_with(&ahead, created.token.expose()));
    clock.jump_wall(false, 60 * DAY);
    assert!(s.verify_with(&ahead, created.token.expose()).is_ok());
    for auth in [restarted, small, ahead] {
        let _ = auth.shutdown(Duration::from_secs(5));
    }
}

#[test]
fn the_last_use_is_written_once_a_minute_and_a_new_address_is_reported_once_an_hour() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let created = s.create(admin.id, &["status:read"], None);
    let seen = events(&s.auth);
    let use_from = |address: &str| {
        s.rt.block_on(s.auth.verify_api_token(created.token.expose(), address))
            .unwrap()
    };
    let stored = || {
        let info = s.rt.block_on(s.auth.list_api_tokens(None)).unwrap();
        (
            info[0].last_used_at.unwrap(),
            info[0].last_used_address.clone().unwrap(),
        )
    };
    use_from("192.0.2.1");
    let (first_at, address) = stored();
    assert_eq!(address, "192.0.2.1");
    clock.advance(Duration::from_secs(59));
    use_from("192.0.2.1");
    assert_eq!(stored().0, first_at, "not written within a minute");
    clock.advance(Duration::from_secs(1));
    use_from("192.0.2.1");
    assert_eq!(stored().0, first_at + Duration::from_secs(60));
    // Another address within the hour of the first use is not reported; one after it is, once.
    use_from("192.0.2.9");
    clock.advance(Duration::from_hours(1));
    use_from("192.0.2.2");
    use_from("192.0.2.3");
    use_from("192.0.2.2");
    clock.advance(Duration::from_secs(60));
    use_from("192.0.2.2");
    assert_eq!(stored().1, "192.0.2.2");
    clock.advance(Duration::from_hours(1));
    use_from("192.0.2.4");
    let kinds: Vec<&str> = taken(&seen)
        .iter()
        .map(|e| match e {
            TokenEvent::FirstUsed { .. } => "first",
            TokenEvent::NewAddress { .. } => "address",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["first", "address", "address"]);
    // A restart reads the last use: not a first use again.
    let restarted = s.restarted(&clock);
    let seen = events(&restarted);
    s.rt.block_on(restarted.verify_api_token(created.token.expose(), "192.0.2.4"))
        .unwrap();
    assert!(taken(&seen).is_empty());
    let _ = restarted.shutdown(Duration::from_secs(5));
}

#[test]
fn a_token_and_a_session_of_one_user_end_independently() {
    let (s, _clock) = timed_station();
    let admin = s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    let created = s.create(admin.id, &["status:read"], None);
    // A token and a session of the same user live side by side and end independently.
    s.rt.block_on(s.auth.revoke_api_token(created.info.id))
        .unwrap();
    assert!(is_valid(&s.check(&signed.token)));
    invalid(s.verify(&created.token));
}

#[test]
fn the_standing_of_an_open_token_follows_revocation_role_and_expiry() {
    let (s, clock) = timed_station();
    let admin = s.admin("admin");
    let owner = s.user("owner", Role::Operator);
    let created = s.create(owner.id, &["status:read"], Some(2));
    let other = s.create(admin.id, &["status:read"], None);
    let id = created.info.id;
    assert!(s.auth.api_token_standing(i64::MAX).is_none());
    s.verify(&created.token).unwrap();
    let seen = events(&s.auth);
    let standing = s.auth.api_token_standing(id).unwrap();
    assert_eq!((standing.token_id, standing.role), (id, Role::Operator));
    // Asking records nothing: no use, no event.
    assert!(taken(&seen).is_empty());

    s.rt.block_on(s.auth.set_role(owner.id, Role::Viewer))
        .unwrap();
    assert_eq!(s.auth.api_token_standing(id).unwrap().role, Role::Viewer);

    clock.advance(ALMOST_TWO_DAYS);
    assert!(s.auth.api_token_standing(id).is_some());
    clock.advance(Duration::from_secs(1));
    assert!(s.auth.api_token_standing(id).is_none());

    s.verify(&other.token).unwrap();
    s.rt.block_on(s.auth.revoke_api_token(other.info.id))
        .unwrap();
    assert!(s.auth.api_token_standing(other.info.id).is_none());
}
