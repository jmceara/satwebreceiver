// SPDX-License-Identifier: GPL-3.0-or-later

//! The product catalog resource (task 218): per satellite, the product kinds and channels the
//! station can receive, as the plugins describe them, with the number of indexed products and the
//! latest product time of each. Satellites and transmissions come from the Satellite Manager, the
//! descriptions from the catalogs of the plugins, the counts from the product index.

use std::collections::BTreeMap;
use std::time::SystemTime;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_image::catalog::{Catalog, Channel, ProductKind};
use swr_storage::StorageError;
use swr_storage::index::{self, ProductCount};

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the product catalog.
pub const CATALOG_PATH: &str = "/api/v1/catalog";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct KindBody<'a> {
    id: &'a str,
    /// Whether the catalog of a plugin describes it; when false only `id`, `count` and `latest`
    /// are known.
    described: bool,
    #[serde(flatten)]
    details: Option<DetailsKind<'a>>,
    count: u64,
    latest: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailsKind<'a> {
    name: &'a swr_image::catalog::LocalizedText,
    description: &'a swr_image::catalog::LocalizedText,
    virtual_channels: &'a [u16],
    nominal_repeat_minutes: Option<u32>,
    source: &'a str,
    verified_on: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChannelBody<'a> {
    id: &'a str,
    described: bool,
    #[serde(flatten)]
    details: Option<DetailsChannel<'a>>,
    count: u64,
    latest: Option<String>,
    carried_by_active_transmission: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailsChannel<'a> {
    instrument: &'a str,
    number: u32,
    wavelength_micrometers: f64,
    category: &'a str,
    short_name: &'a swr_image::catalog::LocalizedText,
    shows: &'a swr_image::catalog::LocalizedText,
    uses: &'a swr_image::catalog::LocalizedText,
    transmissions: &'a [String],
    source: &'a str,
    verified_on: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody<'a> {
    id: &'a str,
    name: &'a str,
    /// The id of the transmission taken as active: the first one of the profile.
    active_transmission: Option<&'a str>,
    product_kinds: Vec<KindBody<'a>>,
    channels: Vec<ChannelBody<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Body<'a> {
    satellites: Vec<SatelliteBody<'a>>,
}

#[derive(Default, Clone, Copy)]
struct Tally {
    count: u64,
    latest: Option<SystemTime>,
}

impl Tally {
    fn add(&mut self, count: u64, latest: Option<SystemTime>) {
        self.count += count;
        self.latest = self.latest.max(latest);
    }
    fn latest(&self) -> Option<String> {
        self.latest.map(format_time)
    }
}

/// The counts of one satellite: by product type and by channel.
#[derive(Default)]
struct Counts {
    kinds: BTreeMap<String, Tally>,
    channels: BTreeMap<String, Tally>,
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn tally(rows: &[ProductCount], satellite: &str) -> Counts {
    let mut counts = Counts::default();
    for row in rows
        .iter()
        .filter(|r| r.satellite.as_deref().is_some_and(|s| same(s, satellite)))
    {
        if let Some(kind) = &row.product_type {
            counts
                .kinds
                .entry(kind.clone())
                .or_default()
                .add(row.count, row.latest);
        }
        if let Some(channel) = &row.channel {
            counts
                .channels
                .entry(channel.clone())
                .or_default()
                .add(row.count, row.latest);
        }
    }
    counts
}

fn kind_body(kind: &ProductKind, tally: Tally) -> KindBody<'_> {
    KindBody {
        id: &kind.id,
        described: true,
        details: Some(DetailsKind {
            name: &kind.name,
            description: &kind.description,
            virtual_channels: &kind.virtual_channels,
            nominal_repeat_minutes: kind.nominal_repeat_minutes,
            source: &kind.source,
            verified_on: &kind.verified_on,
        }),
        count: tally.count,
        latest: tally.latest(),
    }
}

fn channel_body<'a>(channel: &'a Channel, tally: Tally, active: Option<&str>) -> ChannelBody<'a> {
    ChannelBody {
        id: &channel.id,
        described: true,
        details: Some(DetailsChannel {
            instrument: &channel.instrument,
            number: channel.number,
            wavelength_micrometers: channel.wavelength_micrometers,
            category: &channel.category,
            short_name: &channel.short_name,
            shows: &channel.shows,
            uses: &channel.uses,
            transmissions: &channel.transmissions,
            source: &channel.source,
            verified_on: &channel.verified_on,
        }),
        count: tally.count,
        latest: tally.latest(),
        carried_by_active_transmission: active
            .is_some_and(|a| channel.transmissions.iter().any(|t| t == a)),
    }
}

/// The entries of one satellite from the catalogs of its plugins and its counts. Values seen in the
/// index and absent from every catalog follow, undescribed, in the order of their ids.
fn satellite<'a>(
    id: &'a str,
    name: &'a str,
    active: Option<&'a str>,
    catalogs: &[&'a Catalog],
    counts: &'a Counts,
) -> SatelliteBody<'a> {
    let mut product_kinds = Vec::new();
    let mut channels = Vec::new();
    let mut seen_kinds = std::collections::BTreeSet::new();
    let mut seen_channels = std::collections::BTreeSet::new();
    for catalog in catalogs {
        for kind in &catalog.product_kinds {
            if seen_kinds.insert(kind.id.as_str()) {
                let tally = counts.kinds.get(&kind.id).copied().unwrap_or_default();
                product_kinds.push(kind_body(kind, tally));
            }
        }
        for channel in &catalog.channels {
            if seen_channels.insert(channel.id.as_str()) {
                let tally = counts
                    .channels
                    .get(&channel.id)
                    .copied()
                    .unwrap_or_default();
                channels.push(channel_body(channel, tally, active));
            }
        }
    }
    for (kind, tally) in &counts.kinds {
        if !seen_kinds.contains(kind.as_str()) {
            product_kinds.push(KindBody {
                id: kind,
                described: false,
                details: None,
                count: tally.count,
                latest: tally.latest(),
            });
        }
    }
    for (channel, tally) in &counts.channels {
        if !seen_channels.contains(channel.as_str()) {
            channels.push(ChannelBody {
                id: channel,
                described: false,
                details: None,
                count: tally.count,
                latest: tally.latest(),
                carried_by_active_transmission: false,
            });
        }
    }
    SatelliteBody {
        id,
        name,
        active_transmission: active,
        product_kinds,
        channels,
    }
}

/// `GET /api/v1/catalog`.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let images = context
        .images()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let rows = index::counts(&images.database)
        .await
        .map_err(|e| ApiFailure::from(swr_core::Error::from(StorageError::Database(e))))?;
    let catalogs = context.catalogs();
    let profiles = satellites.catalog().profiles();
    // A satellite of the index with no profile: listed, every value undescribed.
    let mut orphans: Vec<&str> = rows
        .iter()
        .filter_map(|r| r.satellite.as_deref())
        .filter(|s| !profiles.iter().any(|p| same(&p.id, s)))
        .collect();
    orphans.sort_unstable();
    orphans.dedup();
    // The counts outlive the body that borrows their keys.
    let profile_counts: Vec<Counts> = profiles.iter().map(|p| tally(&rows, &p.id)).collect();
    let orphan_counts: Vec<Counts> = orphans.iter().map(|id| tally(&rows, id)).collect();
    let mut body = Vec::new();
    for (profile, counts) in profiles.iter().zip(&profile_counts) {
        let plugins: Vec<&Catalog> = profile
            .transmissions
            .iter()
            .filter_map(|t| catalogs.get(&t.plugin))
            .collect();
        let active = profile.transmissions.first().map(|t| t.id.as_str());
        body.push(satellite(
            &profile.id,
            &profile.name,
            active,
            &plugins,
            counts,
        ));
    }
    for (id, counts) in orphans.iter().zip(&orphan_counts) {
        body.push(satellite(id, id, None, &[], counts));
    }
    Ok(json_response(StatusCode::OK, &Body { satellites: body }))
}
