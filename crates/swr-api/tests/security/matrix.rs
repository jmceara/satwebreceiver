// SPDX-License-Identifier: GPL-3.0-or-later

//! The endpoint matrix, derived from the route registry so that a new route is covered without a
//! change here: every route against every kind of caller — no session, a malformed cookie, a
//! well-formed cookie the server never issued, a session that was signed out (replay), a session
//! of a disabled user, and each role.

use axum::http::{Method, StatusCode};
use swr_api::{
    AUTH_SIGN_OUT_EVERYWHERE_PATH, AUTH_SIGN_OUT_PATH, Access, SESSIONS_PATH, api_routes,
};
use swr_auth::Role;

use crate::common::{PASSWORD, Station, call, concrete};

/// Routes whose success would end the sessions the other callers of the matrix use.
fn ends_sessions(method: &str, path: &str) -> bool {
    path == AUTH_SIGN_OUT_PATH
        || path == AUTH_SIGN_OUT_EVERYWHERE_PATH
        || (path == SESSIONS_PATH && method == "DELETE")
}

fn body_for(method: &Method) -> Option<String> {
    (method != Method::GET && method != Method::DELETE).then(|| "{}".to_owned())
}

fn is_refusal(status: StatusCode, text: &str) -> bool {
    status == StatusCode::UNAUTHORIZED
        || (status == StatusCode::FORBIDDEN && text.contains("\"auth.forbidden\""))
}

/// A 5xx the server did not mean: only "not implemented" and "unavailable" are answers.
fn is_crash(status: StatusCode) -> bool {
    status.is_server_error()
        && status != StatusCode::NOT_IMPLEMENTED
        && status != StatusCode::SERVICE_UNAVAILABLE
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_refuses_every_kind_of_caller_without_a_valid_session() {
    let s = Station::start().await;
    // A session that is signed out, then replayed.
    let replayed = s.cookie("viewer").await;
    let out = call(
        &s.app,
        Method::POST,
        AUTH_SIGN_OUT_PATH,
        None,
        Some(&replayed),
    )
    .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    // The session of a user who is then disabled.
    let leaver = s
        .auth
        .create_user(
            "leaver",
            Role::Operator,
            swr_auth::Password::new(PASSWORD.into()),
        )
        .await
        .unwrap();
    let disabled = s.cookie("leaver").await;
    s.auth.set_enabled(leaver.id, false).await.unwrap();

    let forged = format!("swr_session={}", "A".repeat(43));
    let callers = [
        (
            "malformed cookie",
            "swr_session=%%%not a token%%%".to_owned(),
        ),
        ("empty cookie", "swr_session=".to_owned()),
        ("forged token", forged),
        ("replayed after sign-out", replayed),
        ("disabled user", disabled),
    ];
    let routes = api_routes();
    let mut checked = 0;
    for decl in routes.table().entries() {
        if matches!(decl.access, Access::Public(_)) {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let path = concrete(decl.path);
        let anonymous = call(&s.app, method.clone(), &path, body_for(&method), None).await;
        assert_eq!(
            anonymous.status,
            StatusCode::UNAUTHORIZED,
            "no session: {} {}",
            decl.method,
            decl.path
        );
        for (kind, cookie) in &callers {
            let reply = call(
                &s.app,
                method.clone(),
                &path,
                body_for(&method),
                Some(cookie),
            )
            .await;
            assert_eq!(
                reply.status,
                StatusCode::UNAUTHORIZED,
                "{kind}: {} {}",
                decl.method,
                decl.path
            );
            let value = cookie.split_once('=').map_or("", |(_, v)| v);
            assert!(
                !reply.text().contains("swr_session")
                    && (value.is_empty() || !reply.text().contains(value)),
                "the refusal echoes the cookie: {} {}",
                decl.method,
                decl.path
            );
        }
        checked += 1;
    }
    assert!(checked > 100, "the registry has {checked} protected routes");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_route_enforces_its_permission_for_every_role_and_never_crashes() {
    let s = Station::start().await;
    let subjects = [
        (Role::Viewer, s.viewer.clone()),
        (Role::Operator, s.operator.clone()),
        (Role::Admin, s.admin.clone()),
    ];
    let routes = api_routes();
    for decl in routes.table().entries() {
        if ends_sessions(decl.method, decl.path) {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let path = concrete(decl.path);
        for (role, cookie) in &subjects {
            let reply = call(
                &s.app,
                method.clone(),
                &path,
                body_for(&method),
                Some(cookie),
            )
            .await;
            let allowed = match decl.access {
                Access::Public(_) | Access::Authenticated => true,
                Access::Permission(permission) => role.permissions().contains(permission),
            };
            let label = format!("{role:?} {} {}", decl.method, decl.path);
            if allowed {
                assert!(
                    !is_refusal(reply.status, &reply.text()),
                    "{label} refused: {}",
                    reply.text()
                );
            } else {
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{label}");
                assert!(reply.text().contains("auth.forbidden"), "{label}");
            }
            assert!(
                !is_crash(reply.status),
                "{label} answered {}: {}",
                reply.status,
                reply.text()
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn public_routes_answer_anonymous_callers_without_crashing() {
    let s = Station::start().await;
    let routes = api_routes();
    for decl in routes.table().entries() {
        if !matches!(decl.access, Access::Public(_)) || ends_sessions(decl.method, decl.path) {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let reply = call(
            &s.app,
            method.clone(),
            &concrete(decl.path),
            body_for(&method),
            None,
        )
        .await;
        assert!(
            !is_crash(reply.status),
            "{} {} answered {}",
            decl.method,
            decl.path,
            reply.status
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn path_tricks_do_not_reach_a_protected_resource() {
    let s = Station::start().await;
    for path in [
        "/api/v1/config/",
        "/api/v1//config",
        "/api/v1/./config",
        "/api/v1/public/../config",
        "/api/v1/public/%2e%2e/config",
        "/api/v1/%63onfig",
        "/API/V1/CONFIG",
        "/api/v1/config;x=1",
        "/api/v1/config%00",
        "/api/v1/config%2f..%2fusers",
    ] {
        let reply = call(&s.app, Method::GET, path, None, None).await;
        assert_ne!(reply.status, StatusCode::OK, "{path} answered with data");
        assert!(
            !reply.text().contains("\"general\""),
            "{path}: {}",
            reply.text()
        );
    }
}
