// SPDX-License-Identifier: GPL-3.0-or-later

//! One logging macro per category. The first argument is the level (`error`, `warn`, `info`,
//! `debug`, `trace`); the rest is the usual `tracing` message and fields:
//!
//! ```ignore
//! swr_logging::sdr!(info, device = "airspy", "device opened");
//! ```
//!
//! An event logged without these macros has no category and is recorded as `System`.

/// Logs an event in an explicit category (used by the per-category macros).
#[macro_export]
macro_rules! log_event {
    ($category:expr, error, $($arg:tt)+) => {
        $crate::__tracing::event!($crate::__tracing::Level::ERROR, category = $crate::Category::name($category), $($arg)+)
    };
    ($category:expr, warn, $($arg:tt)+) => {
        $crate::__tracing::event!($crate::__tracing::Level::WARN, category = $crate::Category::name($category), $($arg)+)
    };
    ($category:expr, info, $($arg:tt)+) => {
        $crate::__tracing::event!($crate::__tracing::Level::INFO, category = $crate::Category::name($category), $($arg)+)
    };
    ($category:expr, debug, $($arg:tt)+) => {
        $crate::__tracing::event!($crate::__tracing::Level::DEBUG, category = $crate::Category::name($category), $($arg)+)
    };
    ($category:expr, trace, $($arg:tt)+) => {
        $crate::__tracing::event!($crate::__tracing::Level::TRACE, category = $crate::Category::name($category), $($arg)+)
    };
}

/// Logs an event in the `System` category.
#[macro_export]
macro_rules! system {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::System, $level, $($arg)+)
    };
}

/// Logs an event in the `SDR` category.
#[macro_export]
macro_rules! sdr {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Sdr, $level, $($arg)+)
    };
}

/// Logs an event in the `Acquisition` category.
#[macro_export]
macro_rules! acquisition {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Acquisition, $level, $($arg)+)
    };
}

/// Logs an event in the `Processing` category.
#[macro_export]
macro_rules! processing {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Processing, $level, $($arg)+)
    };
}

/// Logs an event in the `Decoder` category.
#[macro_export]
macro_rules! decoder {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Decoder, $level, $($arg)+)
    };
}

/// Logs an event in the `Satellite` category.
#[macro_export]
macro_rules! satellite {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Satellite, $level, $($arg)+)
    };
}

/// Logs an event in the `Pipeline` category.
#[macro_export]
macro_rules! pipeline {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Pipeline, $level, $($arg)+)
    };
}

/// Logs an event in the `Storage` category.
#[macro_export]
macro_rules! storage {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Storage, $level, $($arg)+)
    };
}

/// Logs an event in the `Image` category.
#[macro_export]
macro_rules! image {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Image, $level, $($arg)+)
    };
}

/// Logs an event in the `Network` category.
#[macro_export]
macro_rules! network {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Network, $level, $($arg)+)
    };
}

/// Logs an event in the `Security` category.
#[macro_export]
macro_rules! security {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Security, $level, $($arg)+)
    };
}

/// Logs an event in the `Frontend` category.
#[macro_export]
macro_rules! frontend {
    ($level:ident, $($arg:tt)+) => {
        $crate::log_event!($crate::Category::Frontend, $level, $($arg)+)
    };
}
