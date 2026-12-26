// SPDX-License-Identifier: GPL-3.0-or-later

//! The sweep of the interface preferences at start (task 407, ADR-044 decision 4): the credential
//! database and the metadata database are separate, so a row of a user that was deleted while the
//! row could not be removed stays until this pass takes it out. A row whose user has the same
//! identifier but another creation time is the row of a deleted user and goes too.

use swr_auth::Authenticator;
use swr_storage::db::Database;

/// Removes, in the background, every row without a user.
pub fn spawn(runtime: &tokio::runtime::Handle, auth: Authenticator, database: Database) {
    runtime.spawn(async move {
        let users = match auth.list_users().await {
            Ok(users) => users,
            Err(error) => {
                swr_logging::system!(
                    warn,
                    code = error.code(),
                    "the interface preferences were not swept: the users could not be read"
                );
                return;
            }
        };
        let users = users
            .iter()
            .map(|user| (user.id, user.created_at))
            .collect();
        match swr_storage::ui_preferences::sweep(&database, users).await {
            Ok(0) => {}
            Ok(removed) => swr_logging::system!(
                info,
                removed = removed,
                "interface preferences of removed users deleted"
            ),
            Err(error) => swr_logging::system!(
                warn,
                code = error.code(),
                "the interface preferences were not swept"
            ),
        }
    });
}
