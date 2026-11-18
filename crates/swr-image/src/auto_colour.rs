// SPDX-License-Identifier: GPL-3.0-or-later

//! Easy mode of the colour images (task 252): the station makes the Goestools-like **false colour**
//! image (channels 02 and 13 of one scan through the 2-D table of task 105) and the **enhanced
//! infrared** images (channels 07, 08, 09, 13, 14 and 15, each through its Goestools gradient) by
//! itself, as the originals arrive, with no channel, recipe or gradient chosen by the operator.
//!
//! * **Trigger.** An event, not polling: the runner subscribes to the events of the index
//!   ([`IndexEvent::Indexed`] and [`IndexEvent::Updated`], the latter because an image that
//!   completes is an update of its row) and looks at the product only when a switch is on. Only a
//!   complete original counts: a derived version, an incomplete image and a product with no
//!   channel, satellite or region never trigger anything.
//! * **False colour.** The scan of the arriving image is matched with the rules of task 104
//!   ([`ImageIndex::resolve_recipe`]); when both channels are there the recipe is stored with
//!   [`ImageIndex::compose_save`]. When one is missing the scan **waits** (a table of at most
//!   [`MAX_WAITING`] scans, each with its deadline); the arrival of the other channel is another
//!   event and finds the pair. A scan whose channel does not come within the wait is **given up**,
//!   with the reason, never half made. The same sources give the same version, so a repeated event
//!   ends in "already stored".
//! * **Infrared.** One channel is enough: the gradient of the channel is stored with
//!   [`ImageIndex::enhance_save`]. A channel with no image data function (no calibration) fails
//!   with the reason of the operation, counted as failed; nothing is invented.
//! * **Never in the way.** The work goes through the bounded low-priority enhancement queue of
//!   task 096: a full queue **drops the job and counts it** ([`ColourStatus::dropped`]). The runner
//!   has a thread of its own and a bounded subscription, so reception, storage and the interface
//!   never wait for it, and the images are made one at a time.
//! * **Products.** Each result is a derived version of product type *Enhanced*, linked to its
//!   sources, listed in the gallery. The false colour is a **visual enhancement, not a calibrated
//!   measurement**, and the originals are never changed.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use swr_core::{
    EventBus, StopToken, Subscription, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec,
};
use swr_image_proc::compose::{
    MismatchReason, Recipe, Role, SCAN_TOLERANCE_SECONDS, same_channel,
};
use swr_storage::index::{IndexedProduct, Media, ReceptionStatus};

use crate::enhance::compose::{CompositionError, Resolution, Sources};
use crate::enhance::{EnhanceError, KIND};
use crate::{ImageIndex, IndexEvent};

/// Scans waiting for their second channel, at most; one more is dropped and counted.
pub const MAX_WAITING: usize = 16;
/// Index events the runner may have queued before the bus drops (and counts) the next ones.
const EVENT_QUEUE: usize = 64;
/// How often the runner looks at the deadlines of the waiting scans.
const POLL: Duration = Duration::from_millis(250);
/// The most the thread waits for at stop.
const JOIN_DEADLINE: Duration = Duration::from_secs(5);
/// The identifier of the built-in example recipe the false colour is made with.
pub const FALSE_COLOUR_EXAMPLE: &str = "false-colour-fc";
/// The channels of a false colour, in the order the recipe uses them.
pub const FALSE_COLOUR_CHANNELS: [&str; 2] = ["2", "13"];
/// The channels that have an enhanced infrared image, each with its Goestools gradient.
pub const INFRARED_GRADIENTS: [(&str, &str); 6] = [
    ("7", "goestools-ch07"),
    ("8", "goestools-wv"),
    ("9", "goestools-wv"),
    ("13", "goestools-ir"),
    ("14", "goestools-ir"),
    ("15", "goestools-ir"),
];
/// The regions of the HRIT broadcast, as the index stores them.
pub const REGIONS: [&str; 3] = ["FD", "M1", "M2"];

/// What the runner does now; read each time an image arrives, so a change applies at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColourSettings {
    /// Make the false colour.
    pub false_colour: bool,
    /// Make the enhanced infrared images.
    pub infrared: bool,
    /// The regions to make images for (`FD`, `M1`, `M2`).
    pub regions: Vec<String>,
    /// How long a scan waits for its second channel.
    pub wait: Duration,
}

impl ColourSettings {
    /// Everything off.
    #[must_use]
    pub fn off() -> Self {
        Self {
            false_colour: false,
            infrared: false,
            regions: REGIONS.iter().map(|r| (*r).to_owned()).collect(),
            wait: Duration::from_secs(300),
        }
    }

    fn region_enabled(&self, region: &str) -> bool {
        self.regions.iter().any(|r| r.eq_ignore_ascii_case(region))
    }
}

/// Where the runner reads its settings.
pub type ColourSettingsSource = Arc<dyn Fn() -> ColourSettings + Send + Sync>;

/// What the runner counted since it started (memory only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColourStatus {
    /// Scans waiting for their second channel now.
    pub waiting: u64,
    /// Images stored.
    pub done: u64,
    /// Jobs that found their image already stored.
    pub skipped: u64,
    /// Scans given up: the second channel did not complete within the wait.
    pub given_up: u64,
    /// Jobs that ended in an error.
    pub failed: u64,
    /// Jobs and waiting scans dropped because a queue was full (or the events were lost), never
    /// delaying anything else.
    pub dropped: u64,
}

/// What the runner did, for the log (never a path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColourEvent {
    /// An image was stored.
    Made {
        /// `false-colour` or `infrared`.
        product: &'static str,
        /// The identifier of the version.
        id: String,
    },
    /// The image was already stored: nothing was written.
    AlreadyStored {
        /// `false-colour` or `infrared`.
        product: &'static str,
    },
    /// A scan was given up.
    GivenUp {
        /// The channel that did not complete.
        missing: String,
        /// Why, in words.
        reason: String,
    },
    /// A job or a scan was dropped.
    Dropped {
        /// Why, in words.
        reason: String,
    },
    /// A job failed.
    Failed {
        /// `false-colour` or `infrared`.
        product: &'static str,
        /// Why, in words.
        reason: String,
    },
    /// A scan could not be combined (another satellite, a scan too far apart): the rule that failed.
    NotCombined {
        /// Why, in words.
        reason: String,
    },
}

#[derive(Default)]
struct Counters {
    waiting: AtomicU64,
    done: AtomicU64,
    skipped: AtomicU64,
    given_up: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
}

/// A scan waiting for the other channel of the false colour.
struct Waiting {
    satellite: String,
    region: String,
    time_ms: i64,
    missing: &'static str,
    deadline: Instant,
}

/// The runner of the easy mode: its thread, its counters and its events. Cloning shares it.
#[derive(Clone)]
pub struct AutoColour {
    counters: Arc<Counters>,
    events: EventBus<ColourEvent>,
    handle: Arc<std::sync::Mutex<Option<ThreadHandle>>>,
}

impl std::fmt::Debug for AutoColour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutoColour")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl AutoColour {
    /// Starts the runner over `index`: one low-priority thread that reads `settings` at each event.
    ///
    /// # Errors
    ///
    /// The text of the error when the thread cannot be created.
    pub fn start(
        index: &ImageIndex,
        settings: ColourSettingsSource,
        threads: &ThreadManager,
    ) -> Result<Self, String> {
        let runner = Self {
            counters: Arc::new(Counters::default()),
            events: EventBus::new(),
            handle: Arc::new(std::sync::Mutex::new(None)),
        };
        let subscription = index.events().subscribe(EVENT_QUEUE);
        let worker = Runner {
            index: index.clone(),
            settings,
            counters: Arc::clone(&runner.counters),
            events: runner.events.clone(),
            waiting: Vec::new(),
        };
        let mut start = Some((worker, subscription));
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-image-colour", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((mut worker, subscription)) = start.take() {
                        worker.run(&subscription, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        *runner
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(handle);
        Ok(runner)
    }

    /// What the runner counted.
    #[must_use]
    pub fn status(&self) -> ColourStatus {
        let c = &self.counters;
        ColourStatus {
            waiting: c.waiting.load(Ordering::Relaxed),
            done: c.done.load(Ordering::Relaxed),
            skipped: c.skipped.load(Ordering::Relaxed),
            given_up: c.given_up.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            dropped: c.dropped.load(Ordering::Relaxed),
        }
    }

    /// The bus of what the runner did (the log subscribes).
    #[must_use]
    pub fn events(&self) -> EventBus<ColourEvent> {
        self.events.clone()
    }

    /// Stops the thread and waits up to a deadline; whether it ended.
    #[must_use = "tells whether the thread ended in time"]
    pub fn shutdown(&self) -> bool {
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        handle.is_none_or(|handle| {
            handle.stop();
            handle.join_timeout(JOIN_DEADLINE).is_some()
        })
    }
}

/// What the thread owns.
struct Runner {
    index: ImageIndex,
    settings: ColourSettingsSource,
    counters: Arc<Counters>,
    events: EventBus<ColourEvent>,
    waiting: Vec<Waiting>,
}

impl Runner {
    fn run(&mut self, subscription: &Subscription<IndexEvent>, stop: &StopToken) {
        loop {
            let mut worked = false;
            while let Some(delivery) = subscription.try_recv() {
                worked = true;
                if delivery.dropped > 0 {
                    self.counters
                        .dropped
                        .fetch_add(delivery.dropped, Ordering::Relaxed);
                    self.events.publish(ColourEvent::Dropped {
                        reason: format!(
                            "{} product notices were not received by the colour image runner",
                            delivery.dropped
                        ),
                    });
                }
                if let IndexEvent::Indexed { id } | IndexEvent::Updated { id } = &delivery.event {
                    self.on_product(id);
                }
                if stop.is_stopped() {
                    return;
                }
            }
            self.expire();
            if !worked && stop.wait_timeout(POLL) {
                return;
            }
        }
    }

    fn publish_waiting(&self) {
        self.counters
            .waiting
            .store(self.waiting.len() as u64, Ordering::Relaxed);
    }

    /// Gives up the scans whose wait is over (or whose switch was turned off, which forgets them).
    fn expire(&mut self) {
        if self.waiting.is_empty() {
            return;
        }
        let settings = (self.settings)();
        let now = Instant::now();
        let mut kept = Vec::with_capacity(self.waiting.len());
        for scan in std::mem::take(&mut self.waiting) {
            if !settings.false_colour {
                continue;
            }
            if scan.deadline <= now {
                self.counters.given_up.fetch_add(1, Ordering::Relaxed);
                self.events.publish(ColourEvent::GivenUp {
                    missing: scan.missing.to_owned(),
                    reason: format!(
                        "channel {} of the {} scan of {} did not complete within {} minutes",
                        scan.missing,
                        scan.region,
                        scan.satellite,
                        settings.wait.as_secs() / 60
                    ),
                });
            } else {
                kept.push(scan);
            }
        }
        self.waiting = kept;
        self.publish_waiting();
    }

    fn on_product(&mut self, id: &str) {
        let settings = (self.settings)();
        if !settings.false_colour && !settings.infrared {
            return;
        }
        let Some(product) = self.index.indexed_product(id) else {
            return;
        };
        if !is_complete_original(&product) {
            return;
        }
        let entry = &product.entry;
        let (Some(channel), Some(region), Some(satellite)) = (
            entry.channel.as_deref().filter(|c| !c.trim().is_empty()),
            entry.region.as_deref().filter(|r| !r.trim().is_empty()),
            entry.satellite.as_deref().filter(|s| !s.trim().is_empty()),
        ) else {
            return;
        };
        if !settings.region_enabled(region) {
            return;
        }
        if settings.infrared
            && let Some((_, gradient)) = INFRARED_GRADIENTS
                .iter()
                .find(|(c, _)| same_channel(c, channel))
        {
            self.infrared(&product, gradient);
        }
        if settings.false_colour
            && FALSE_COLOUR_CHANNELS
                .iter()
                .any(|c| same_channel(c, channel))
        {
            self.false_colour(&product, satellite, region, &settings);
        }
    }

    fn infrared(&mut self, product: &IndexedProduct, gradient: &str) {
        let steps = json!([{"id": "gradient", "parameters": {"preset": gradient}}]);
        let chain = match ImageIndex::enhancement_chain(&steps) {
            Ok(chain) => chain,
            Err(error) => {
                self.failed("infrared", format!("{error:?}"));
                return;
            }
        };
        match self.index.enhance_save(product, &chain) {
            Ok(saved) if saved.created => self.made("infrared", saved.id),
            Ok(_) => self.already("infrared"),
            Err(error) => self.enhance_error("infrared", &error),
        }
    }

    fn false_colour(
        &mut self,
        product: &IndexedProduct,
        satellite: &str,
        region: &str,
        settings: &ColourSettings,
    ) {
        let Some(recipe) = false_colour_recipe() else {
            self.failed("false-colour", "the false colour recipe is not valid".to_owned());
            return;
        };
        let resolved = match self.index.resolve_recipe(&recipe, product) {
            Ok(resolved) => resolved,
            Err(error) => {
                self.failed("false-colour", format!("the database did not answer ({error:?})"));
                return;
            }
        };
        let mut found: [Option<IndexedProduct>; 3] = [None, None, None];
        for item in &resolved {
            match &item.resolution {
                Resolution::Found { product, .. } => {
                    found[role_index(item.role)] = Some(product.clone());
                }
                Resolution::Missing => {
                    self.wait_for(product, satellite, region, &item.channel, settings);
                    return;
                }
                Resolution::Refused(mismatch) if mismatch.reason == MismatchReason::Incomplete => {
                    // The channel is there but not complete: it completes with an update of its
                    // row, which is another event.
                    self.wait_for(product, satellite, region, &item.channel, settings);
                    return;
                }
                Resolution::Refused(mismatch) => {
                    self.events.publish(ColourEvent::NotCombined {
                        reason: format!("the scan cannot be combined ({:?})", mismatch.reason),
                    });
                    return;
                }
            }
        }
        let [Some(red), Some(green), Some(blue)] = found else {
            return;
        };
        self.forget(satellite, region, product);
        let sources = Sources { red, green, blue };
        match self.index.compose_save(&sources, &recipe) {
            Ok(saved) if saved.version.created => self.made("false-colour", saved.version.id),
            Ok(_) => self.already("false-colour"),
            Err(CompositionError::Enhance(error)) => self.enhance_error("false-colour", &error),
            Err(other) => self.failed("false-colour", format!("{other:?}")),
        }
    }

    /// The scan of `product` lacks `channel`: it waits, unless it already does.
    fn wait_for(
        &mut self,
        product: &IndexedProduct,
        satellite: &str,
        region: &str,
        channel: &str,
        settings: &ColourSettings,
    ) {
        let time_ms = unix_ms(product);
        let tolerance = SCAN_TOLERANCE_SECONDS.saturating_mul(1_000);
        if self.waiting.iter().any(|w| {
            w.satellite == satellite
                && w.region.eq_ignore_ascii_case(region)
                && (w.time_ms - time_ms).abs() <= tolerance
        }) {
            return;
        }
        if self.waiting.len() >= MAX_WAITING {
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            self.events.publish(ColourEvent::Dropped {
                reason: format!(
                    "{MAX_WAITING} scans are already waiting: the {region} scan of {satellite} was dropped"
                ),
            });
            return;
        }
        let missing = FALSE_COLOUR_CHANNELS
            .iter()
            .copied()
            .find(|c| same_channel(c, channel))
            .unwrap_or("2");
        self.waiting.push(Waiting {
            satellite: satellite.to_owned(),
            region: region.to_owned(),
            time_ms,
            missing,
            deadline: Instant::now() + settings.wait,
        });
        self.publish_waiting();
    }

    /// The scan of `product` is complete: it no longer waits.
    fn forget(&mut self, satellite: &str, region: &str, product: &IndexedProduct) {
        let time_ms = unix_ms(product);
        let tolerance = SCAN_TOLERANCE_SECONDS.saturating_mul(1_000);
        self.waiting.retain(|w| {
            !(w.satellite == satellite
                && w.region.eq_ignore_ascii_case(region)
                && (w.time_ms - time_ms).abs() <= tolerance)
        });
        self.publish_waiting();
    }

    fn made(&self, product: &'static str, id: String) {
        self.counters.done.fetch_add(1, Ordering::Relaxed);
        self.events.publish(ColourEvent::Made { product, id });
    }

    fn already(&self, product: &'static str) {
        self.counters.skipped.fetch_add(1, Ordering::Relaxed);
        self.events.publish(ColourEvent::AlreadyStored { product });
    }

    fn failed(&self, product: &'static str, reason: String) {
        self.counters.failed.fetch_add(1, Ordering::Relaxed);
        self.events.publish(ColourEvent::Failed { product, reason });
    }

    fn enhance_error(&self, product: &'static str, error: &EnhanceError) {
        match error {
            EnhanceError::Busy => {
                self.counters.dropped.fetch_add(1, Ordering::Relaxed);
                self.events.publish(ColourEvent::Dropped {
                    reason: "the enhancement queue is full: the job was dropped".to_owned(),
                });
            }
            EnhanceError::Stopped => {}
            other => self.failed(product, format!("{other:?}")),
        }
    }
}

fn role_index(role: Role) -> usize {
    match role {
        Role::Red => 0,
        Role::Green => 1,
        Role::Blue => 2,
    }
}

fn unix_ms(product: &IndexedProduct) -> i64 {
    match product
        .entry
        .product_time
        .duration_since(std::time::UNIX_EPOCH)
    {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// Whether `product` is a complete original image: a derived version, an incomplete image and
/// anything that is not an image never starts a colour image.
fn is_complete_original(product: &IndexedProduct) -> bool {
    product.parent_id.is_none()
        && product.entry.product_type != KIND
        && product.entry.media == Media::Image
        && product.entry.status == ReceptionStatus::Complete
}

/// The false colour recipe: the built-in example of task 105.
fn false_colour_recipe() -> Option<Recipe> {
    let example = swr_image_proc::compose::examples()
        .into_iter()
        .find(|e| e.id == FALSE_COLOUR_EXAMPLE)?;
    ImageIndex::composition_recipe(&example.recipe).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_false_colour_recipe_is_the_builtin_one_and_needs_channels_2_and_13() {
        let recipe = false_colour_recipe().unwrap();
        assert_eq!(recipe.channels(), FALSE_COLOUR_CHANNELS);
    }

    #[test]
    fn every_infrared_channel_has_a_gradient_of_the_catalog() {
        for (channel, gradient) in INFRARED_GRADIENTS {
            assert!(
                swr_image_proc::catalog::gradient_named(gradient).is_some(),
                "{channel}: {gradient}"
            );
        }
    }

    #[test]
    fn regions_are_compared_without_regard_to_case() {
        let mut settings = ColourSettings::off();
        settings.regions = vec!["FD".to_owned()];
        assert!(settings.region_enabled("fd"));
        assert!(!settings.region_enabled("M1"));
    }
}
