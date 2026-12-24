// SPDX-License-Identifier: GPL-3.0-or-later

//! The signal chain of a reception (task 413): `GET /api/v1/pipelines/{name}/chain` and the
//! channel `pipelines.chain`.
//!
//! Per stage of the chain: what entered, what was used, what was lost and what was dropped on
//! purpose, in the unit the stage receives, with a fixed `reason` for every count. The numbers
//! are derived by the composition root from counters the stages already keep
//! ([`swr_pipeline::derive_chain`]); a number no counter provides is `null`, a stage without
//! counters is `notImplemented`. The channel is state-like (`Latest`), at most one message per
//! second, published only while a client is subscribed; it carries every instance.
//! `docs/modules/swr-api.md#signal-chain`.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::{ChannelEvent, ShutdownSignal};
use swr_pipeline::{Chain, ChainReason, ChainStage};

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;
use crate::ws::CHAIN_CHANNEL;

/// Path of the chain of one instance.
pub const PIPELINE_CHAIN_PATH: &str = "/api/v1/pipelines/{name}/chain";

/// Shortest interval between two messages of the channel.
pub const CHAIN_INTERVAL: Duration = Duration::from_secs(1);

/// The chain of one pipeline instance.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceChain {
    /// The instance name.
    pub instance: String,
    /// Its chain.
    pub chain: Chain,
}

/// What the endpoint and the channel read. The composition root implements it over the metrics
/// of the running pipelines and the layouts of the protocols.
pub trait ChainSource: Send + Sync {
    /// The chain of every instance that has a layout, sorted by name.
    fn chains(&self) -> Vec<InstanceChain>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    reason: &'static str,
    count: u64,
}

fn reasons(list: &[ChainReason]) -> Vec<ReasonBody> {
    list.iter()
        .map(|r| ReasonBody {
            reason: r.reason,
            count: r.count,
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProducedBody {
    count: u64,
    unit: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StageBody {
    stage: &'static str,
    state: &'static str,
    unit: &'static str,
    #[serde(rename = "in")]
    input: Option<u64>,
    out: Option<u64>,
    out_derived: bool,
    lost: Option<Vec<ReasonBody>>,
    dropped: Option<Vec<ReasonBody>>,
    pending: Option<u64>,
    produced: Option<ProducedBody>,
    events: Vec<ReasonBody>,
}

fn stage_body(stage: &ChainStage) -> StageBody {
    StageBody {
        stage: stage.stage.id(),
        state: stage.state.id(),
        unit: stage.unit,
        input: stage.input,
        out: stage.output,
        out_derived: stage.out_derived,
        lost: stage.lost.as_deref().map(reasons),
        dropped: stage.dropped.as_deref().map(reasons),
        pending: stage.pending,
        produced: stage.produced.as_ref().map(|p| ProducedBody {
            count: p.count,
            unit: p.unit,
        }),
        events: reasons(&stage.events),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChainBody {
    instance: String,
    pipeline: String,
    run: Option<u64>,
    running: bool,
    stages: Vec<StageBody>,
}

fn chain_body(item: &InstanceChain) -> ChainBody {
    ChainBody {
        instance: item.instance.clone(),
        pipeline: item.chain.pipeline.clone(),
        run: item.chain.run,
        running: item.chain.running,
        stages: item.chain.stages.iter().map(stage_body).collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    instances: Vec<ChainBody>,
}

/// `GET /api/v1/pipelines/{name}/chain`: the chain of the instance. `404` for an unknown
/// instance, `501` when the instance's protocol has no chain layout (or without the source).
pub(crate) async fn get(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    let manager = context
        .pipelines()
        .cloned()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    manager
        .view(&name)
        .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
    let item = context
        .chain()
        .and_then(|source| source.chains().into_iter().find(|c| c.instance == name))
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    Ok(json_response(StatusCode::OK, &chain_body(&item)))
}

/// The JSON data of one channel message.
#[must_use]
pub fn encode_chains(chains: &[InstanceChain]) -> String {
    let body = ListBody {
        instances: chains.iter().map(chain_body).collect(),
    };
    // Plain data always serializes.
    serde_json::to_string(&body).unwrap_or_default()
}

/// Publishes `pipelines.chain` until `shutdown` triggers; does nothing without a source. Nothing
/// is read while no client is subscribed, and an unchanged chain is not sent again.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(source): Option<Arc<dyn ChainSource>> = context.chain().cloned() else {
        return;
    };
    let mut last = String::new();
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(CHAIN_INTERVAL) => {}
        }
        if context.hub().subscribers(CHAIN_CHANNEL) == 0 {
            last.clear();
            continue;
        }
        let data = encode_chains(&source.chains());
        if data == last {
            continue;
        }
        last.clone_from(&data);
        context
            .event_bus()
            .publish(ChannelEvent::new(CHAIN_CHANNEL, SystemTime::now(), data));
    }
}

#[cfg(test)]
mod tests {
    use swr_pipeline::{ChainStageId, ChainState};

    use super::*;

    fn stage() -> ChainStage {
        ChainStage {
            stage: ChainStageId::Packets,
            state: ChainState::Counting,
            unit: "packets",
            input: Some(10),
            output: Some(8),
            out_derived: false,
            lost: Some(vec![ChainReason {
                reason: "sequence_gap",
                count: 2,
            }]),
            dropped: None,
            pending: Some(0),
            produced: None,
            events: Vec::new(),
        }
    }

    #[test]
    fn a_message_names_the_counts_and_keeps_the_missing_as_null() {
        let item = InstanceChain {
            instance: "goes".to_owned(),
            chain: Chain {
                pipeline: "p".to_owned(),
                run: Some(2),
                running: true,
                stages: vec![stage()],
            },
        };
        let value: serde_json::Value = serde_json::from_str(&encode_chains(&[item])).unwrap();
        let s = &value["instances"][0]["stages"][0];
        assert_eq!(s["stage"], "packets");
        assert_eq!(s["in"], 10);
        assert_eq!(s["out"], 8);
        assert_eq!(s["lost"][0]["reason"], "sequence_gap");
        assert_eq!(s["dropped"], serde_json::Value::Null);
        assert_eq!(value["instances"][0]["run"], 2);
    }
}
