// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic enhanced products (task 249; the easy mode of task 252 before it) through the real store,
//! database, index and workers: a rule of several channels makes the false colour of a scan by itself
//! when the second channel completes (in either order), once; an incomplete original, another region or
//! a scan too far apart does not trigger; a scan whose channel does not come is given up with the
//! reason; a master switch, a rule or a region that is off produces nothing; a chain rule stores its
//! gradient for one channel and fails honestly without a calibration; a Level 2+ rule selects by its
//! product code; a rule changed since replaces its output; a rule that cannot run is reported and never
//! run; a back-fill counts, makes and reports its progress; each rule is a product line of its own; a
//! full queue drops the job and counts it. The originals are compared before and after.

use std::fmt::Write as _;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::*;
use crate::auto_products::{
    AutoProducts, MAX_WAITING, ProductEvent, ProductSettings, ProductStatus,
};
use crate::enhance::compose::Sources;
use crate::rules::Rule;
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

/// A short wait so that a scan is given up within a test.
const SHORT_WAIT: Duration = Duration::from_millis(400);

/// An original of channel `channel` of the scan `seconds` after the base time.
fn scan_image(
    channel: &str,
    region: &str,
    seconds: u64,
    status: &str,
    calibrated: bool,
) -> StoredProduct {
    let name = format!("c{channel}-{region}-{seconds}-{status}.png");
    let mut product = image(&name, 0, channel, region, status);
    let k = channel.len() * 61 + usize::from(channel.as_bytes()[0]);
    product.bytes = encode_test_png(
        40,
        30,
        8,
        0,
        0,
        move |x, y| u32::try_from((x * 7 + y * 5 + k) % 256).unwrap(),
        |_| 0,
    );
    let stamp = |s: u64| swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(s));
    product.record = product
        .record
        .replace(&stamp(BASE_TIME), &stamp(BASE_TIME + seconds));
    if calibrated {
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
    }
    product.product_time = Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds));
    product.received = UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds + 30);
    product
}

/// A Level 2+ product (no channel) with the product code `code`.
fn level2(code: &str, seconds: u64) -> StoredProduct {
    let mut product = scan_image("N/A", "FD", seconds, "complete", false);
    product.name = format!("l2-{code}-{seconds}.png");
    let _ = writeln!(product.record, "image.product={code}");
    product
}

fn rule(id: &str, value: &Value) -> Rule {
    Rule::from_value(id, value).unwrap()
}

/// The false colour rule, without an overlay (the test images have no navigation).
fn fc_rule() -> Rule {
    rule(
        "fc",
        &json!({"name": "False colour", "enabled": true, "kind": "false-colour",
            "regions": ["FD", "M1", "M2"],
            "recipe": {"type": "composition", "example": "false-colour-fc"}}),
    )
}

/// The enhanced infrared rule of channel 13 (the Goestools gradient).
fn ir_rule() -> Rule {
    rule(
        "ch13-enhanced",
        &json!({"name": "Channel 13 enhanced", "enabled": true, "kind": "enhanced",
            "channels": ["13"], "regions": ["FD"],
            "recipe": {"type": "chain", "steps": [{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]}}),
    )
}

/// A chain rule on channel 13 with any chain.
fn chain_rule(id: &str, steps: &Value) -> Rule {
    rule(
        id,
        &json!({"name": id, "enabled": true, "kind": "enhanced", "channels": ["13"],
            "recipe": {"type": "chain", "steps": steps}}),
    )
}

fn settings(rules: Vec<Rule>) -> ProductSettings {
    ProductSettings {
        enabled: true,
        rules,
    }
}

struct Auto {
    station: Station,
    runner: AutoProducts,
    events: Subscription<ProductEvent>,
    settings: Arc<Mutex<ProductSettings>>,
}

impl Auto {
    fn new(settings: ProductSettings) -> Self {
        let station = station();
        let settings = Arc::new(Mutex::new(settings));
        let shared = Arc::clone(&settings);
        let runner = AutoProducts::start(
            &station.index,
            Arc::new(move || shared.lock().unwrap().clone()),
            &station.threads,
        )
        .unwrap();
        let events = runner.events().subscribe(64);
        Self {
            station,
            runner,
            events,
            settings,
        }
    }

    fn status(&self) -> ProductStatus {
        self.runner.status()
    }

    fn set(&self, settings: ProductSettings) {
        *self.settings.lock().unwrap() = settings;
    }

    /// Offers the products and waits until all of them are indexed, announced and taken by the
    /// runner. No wait of a rule expires meanwhile: what is offered together arrives together.
    fn offer(&self, products: Vec<StoredProduct>) {
        let before = self.station.all().len();
        let announced = self.station.index.events().published();
        let count = products.len();
        self.runner.hold_expiry(true);
        for product in products {
            self.station.offer(product);
        }
        wait("the products are indexed", || {
            self.station.all().len() >= before + count
        });
        // The row is visible before the notice is published: wait for the notice too.
        wait("the index announced the products", || {
            self.station.index.events().published() >= announced + count as u64
        });
        wait("the runner took the products", || {
            self.runner.events_taken() >= announced + count as u64
        });
        self.runner.hold_expiry(false);
    }

    fn enhanced(&self) -> Vec<IndexedProduct> {
        self.station
            .all()
            .into_iter()
            .filter(|p| p.entry.product_type == "enhanced")
            .collect()
    }

    fn original_named(&self, name: &str) -> IndexedProduct {
        self.station
            .all()
            .into_iter()
            .find(|p| p.path.ends_with(name) && p.parent_id.is_none())
            .unwrap()
    }

    /// Changes the row of `id` and changes it back: two update events of a complete image. The
    /// notices are published before the call returns.
    fn touch(&self, id: &str) {
        assert!(
            self.station
                .index
                .change_status(id, ReceptionStatus::Incomplete)
                .unwrap()
        );
        assert!(
            self.station
                .index
                .change_status(id, ReceptionStatus::Complete)
                .unwrap()
        );
    }

    fn drain(&self) -> Vec<ProductEvent> {
        let mut out = Vec::new();
        while let Some(delivery) = self.events.try_recv() {
            out.push(delivery.event);
        }
        out
    }

    /// Waits until the runner is caught up: it has taken and handled every notice the index
    /// published, and every animation job it asked for has ended (the animation it made announces
    /// itself, and the runner takes that notice too). Then "nothing happened" is a finding and not
    /// a race, at any speed of the machine; the deadline only bounds a hang.
    fn settle(&self) {
        self.settle_with(true);
    }

    /// [`Auto::settle`] for a test whose animation jobs are held on purpose: only the notices.
    fn settle_notices(&self) {
        self.settle_with(false);
    }

    fn settle_with(&self, jobs: bool) {
        let index = &self.station.index;
        wait(
            "the runner is caught up and the animation jobs ended",
            || {
                // Notices first, then the jobs: a job that ended has published its product.
                let published = index.events().published();
                let caught_up = self.runner.events_taken() >= published;
                let jobs_ended = !jobs
                    || (1_u64..)
                        .map_while(|n| index.animation_job(&n.to_string()))
                        .all(|job| {
                            matches!(
                                job.state,
                                crate::animation::State::Done
                                    | crate::animation::State::Failed
                                    | crate::animation::State::Cancelled
                            ) && job.marked != crate::animation::Marked::Encoding
                        });
                caught_up && jobs_ended && index.events().published() == published
            },
        );
    }

    fn stop(self) {
        assert!(self.runner.shutdown_within(hang_bound()));
        self.station.stop();
    }
}

fn originals_of(station: &Station) -> BTreeMap<String, String> {
    files_of(&station.root)
}

#[test]
fn the_false_colour_appears_by_itself_when_the_second_channel_completes_in_either_order() {
    for order in [["13", "2"], ["2", "13"]] {
        let auto = Auto::new(settings(vec![fc_rule()]));
        auto.offer(vec![scan_image(order[0], "FD", 0, "complete", false)]);
        auto.settle();
        assert!(
            auto.enhanced().is_empty(),
            "one channel makes nothing ({order:?})"
        );
        assert_eq!(auto.status().waiting, 1);

        auto.offer(vec![scan_image(order[1], "FD", 20, "complete", false)]);
        // The derived versions live in their own area: the products directory is what the
        // originals are, and it is compared from here to the end.
        let before = originals_of(&auto.station);
        wait("the false colour is stored", || auto.status().done == 1);
        let made = auto.enhanced();
        assert_eq!(made.len(), 1, "{order:?}");
        let status = auto.status();
        assert_eq!((status.waiting, status.failed, status.dropped), (0, 0, 0));

        // A colour version listed with its rule, linked to its sources.
        assert_eq!(made[0].entry.bit_depth, Some(8));
        assert_eq!(made[0].entry.rule.as_deref(), Some("fc"));
        let channel_2 = auto.original_named(&format!(
            "c2-FD-{}-complete.png",
            if order[0] == "2" { 0 } else { 20 }
        ));
        let info = auto
            .station
            .index
            .describe_composition(&made[0].entry.id)
            .unwrap();
        assert_eq!(info.parents.len(), 3);
        assert!(info.parents.iter().all(|p| p.available));
        assert!(
            info.parents.iter().any(|p| p.id == channel_2.entry.id),
            "channel 2 is a parent"
        );
        let fields =
            swr_storage::metadata::list_blocking(&auto.station.database, &made[0].entry.id)
                .unwrap();
        let field = |name: &str| {
            fields
                .iter()
                .find(|f| f.name == name)
                .map(|f| f.value.clone())
        };
        assert_eq!(field("enhance.rule").as_deref(), Some("fc"));
        assert_eq!(field("enhance.rule_kind").as_deref(), Some("false-colour"));
        assert_eq!(auto.runner.rule_status()["fc"].done, 1);

        // Nothing but the derived area changed: the originals are as they were.
        assert_eq!(originals_of(&auto.station), before, "{order:?}");
        auto.stop();
    }
}

#[test]
fn a_second_event_for_the_same_scan_is_already_stored_and_writes_nothing() {
    let auto = Auto::new(settings(vec![fc_rule()]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    wait("the false colour is stored", || auto.status().done == 1);
    let id = auto.original_named("c2-FD-10-complete.png").entry.id;
    auto.touch(&id);
    wait("the repeated scan is already stored", || {
        auto.status().skipped >= 1
    });
    assert_eq!(auto.enhanced().len(), 1);
    assert_eq!(auto.status().done, 1);
    auto.stop();
}

#[test]
fn an_incomplete_original_does_not_trigger_and_completing_it_does() {
    let auto = Auto::new(settings(vec![fc_rule()]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "incomplete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    auto.settle();
    assert!(auto.enhanced().is_empty());
    assert_eq!(auto.status().done, 0);
    let id = auto.original_named("c13-FD-0-incomplete.png").entry.id;
    assert!(
        auto.station
            .index
            .change_status(&id, ReceptionStatus::Complete)
            .unwrap()
    );
    wait("the false colour is stored", || auto.status().done == 1);
    assert_eq!(auto.enhanced().len(), 1);
    auto.stop();
}

#[test]
fn another_region_or_a_scan_more_than_the_tolerance_apart_is_not_combined() {
    let auto = Auto::new(settings(vec![fc_rule()]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "M1", 5, "complete", false),
        scan_image("2", "FD", 120, "complete", false),
    ]);
    auto.settle();
    assert!(auto.enhanced().is_empty());
    assert_eq!(auto.status().done, 0);
    // Three scans wait, each for its own channel.
    assert_eq!(auto.status().waiting, 3);
    auto.stop();
}

#[test]
fn a_scan_whose_channel_does_not_come_is_given_up_with_the_reason() {
    let mut fc = fc_rule();
    fc.wait = SHORT_WAIT;
    let auto = Auto::new(settings(vec![fc]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", false)]);
    // The runner counts the give-up before it clears the waiting scan: wait for both.
    wait("the scan is given up and no longer waiting", || {
        let status = auto.status();
        status.given_up == 1 && status.waiting == 0
    });
    let status = auto.status();
    assert_eq!((status.waiting, status.done, status.failed), (0, 0, 0));
    assert!(auto.enhanced().is_empty());
    let reasons: Vec<(String, String, String)> = auto
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            ProductEvent::GivenUp {
                rule,
                missing,
                reason,
            } => Some((rule, missing, reason)),
            _ => None,
        })
        .collect();
    assert_eq!(reasons.len(), 1);
    assert_eq!((reasons[0].0.as_str(), reasons[0].1.as_str()), ("fc", "2"));
    assert!(reasons[0].2.contains("channel 2") && reasons[0].2.contains("FD"));
    let recorded = auto.runner.rule_status()["fc"].clone();
    assert_eq!(recorded.given_up, 1);
    assert!(recorded.last_error.unwrap().contains("did not complete"));
    auto.stop();
}

#[test]
fn a_region_a_rule_or_the_master_switch_that_is_off_produces_nothing() {
    let mut fc = fc_rule();
    fc.regions = vec!["M1".to_owned()];
    let auto = Auto::new(settings(vec![fc]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    auto.settle();
    assert!(auto.enhanced().is_empty());
    assert_eq!(auto.status(), ProductStatus::default());
    auto.stop();

    let mut disabled = ir_rule();
    disabled.enabled = false;
    for off in [
        ProductSettings {
            enabled: false,
            rules: vec![fc_rule(), ir_rule()],
        },
        settings(vec![disabled]),
    ] {
        let auto = Auto::new(off);
        auto.offer(vec![
            scan_image("13", "FD", 0, "complete", true),
            scan_image("2", "FD", 10, "complete", false),
        ]);
        auto.settle();
        assert!(auto.enhanced().is_empty());
        assert_eq!(auto.status(), ProductStatus::default());
        auto.stop();
    }
}

#[test]
fn disabling_a_rule_stops_its_outputs_and_the_others_go_on() {
    let auto = Auto::new(settings(vec![
        ir_rule(),
        chain_rule("inverted", &json!([{"id": "invert"}])),
    ]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("both rules made their output", || auto.status().done == 2);
    let mut ir = ir_rule();
    ir.enabled = false;
    auto.set(settings(vec![
        ir,
        chain_rule("inverted", &json!([{"id": "invert"}])),
    ]));
    auto.offer(vec![scan_image("13", "FD", 900, "complete", true)]);
    wait("the enabled rule made its output", || {
        auto.status().done == 3
    });
    auto.settle();
    assert_eq!(auto.status().done, 3);
    let by_rule = |rule: &str| {
        auto.enhanced()
            .into_iter()
            .filter(|p| p.entry.rule.as_deref() == Some(rule))
            .count()
    };
    assert_eq!((by_rule("ch13-enhanced"), by_rule("inverted")), (1, 2));
    auto.stop();
}

#[test]
fn the_infrared_gradient_is_stored_for_one_calibrated_channel_and_fails_without_calibration() {
    let mut any_channel = ir_rule();
    any_channel.channels = vec!["13".to_owned(), "7".to_owned()];
    let auto = Auto::new(settings(vec![any_channel]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the infrared image is stored", || auto.status().done == 1);
    let made = auto.enhanced();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].entry.rule.as_deref(), Some("ch13-enhanced"));
    let reference =
        swr_storage::files::find_blocking(&auto.station.database, made[0].area, &made[0].path)
            .unwrap()
            .unwrap();
    let saved = auto
        .station
        .index
        .describe_enhancement(&made[0].entry.id, &reference);
    assert_eq!(saved.channels, 3);
    let chain = saved.chain.unwrap();
    assert_eq!(chain[0]["id"], "gradient");
    assert_eq!(chain[0]["parameters"]["preset"], "goestools-ir");

    // Channel 7 without an image data function: the gradient is refused, counted as failed, and no
    // image is invented.
    auto.offer(vec![scan_image("7", "FD", 0, "complete", false)]);
    wait("the job fails", || auto.status().failed == 1);
    assert_eq!(auto.enhanced().len(), 1);
    assert!(
        auto.runner.rule_status()["ch13-enhanced"]
            .last_error
            .is_some()
    );
    // A channel the rule does not select (channel 3 here) is no job at all.
    auto.offer(vec![scan_image("3", "FD", 0, "complete", false)]);
    auto.settle();
    let status = auto.status();
    assert_eq!((status.done, status.failed), (1, 1));
    auto.stop();
}

#[test]
fn a_level_2_rule_selects_by_its_product_code() {
    let acht = rule(
        "l2-acht",
        &json!({"name": "ACHT", "enabled": true, "kind": "enhanced", "products": ["ACHT"],
            "recipe": {"type": "chain", "steps": [{"id": "invert"}]}}),
    );
    let auto = Auto::new(settings(vec![acht]));
    auto.offer(vec![level2("ACHT", 0), level2("TPW", 0)]);
    wait("the ACHT product is made", || auto.status().done == 1);
    auto.settle();
    let made = auto.enhanced();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].entry.channel, None);
    let parent = auto.original_named("l2-ACHT-0.png");
    assert_eq!(made[0].parent_id.as_deref(), Some(parent.entry.id.as_str()));
    assert_eq!(
        auto.station.index.product_code(&parent).as_deref(),
        Some("ACHT")
    );
    auto.stop();
}

#[test]
fn a_changed_rule_replaces_its_earlier_output_and_the_same_rule_is_idempotent() {
    let auto = Auto::new(settings(vec![chain_rule(
        "mine",
        &json!([{"id": "invert"}]),
    )]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", false)]);
    wait("the first output is stored", || auto.status().done == 1);
    let original = auto.original_named("c13-FD-0-complete.png");
    let first = auto.enhanced()[0].entry.id.clone();
    // The same rule again: already stored, nothing written.
    auto.touch(&original.entry.id);
    wait("the repeated event is already stored", || {
        auto.status().skipped >= 1
    });
    assert_eq!(auto.enhanced().len(), 1);

    // The rule is changed: its new output replaces the old one, which is deleted with its rows.
    auto.set(settings(vec![chain_rule(
        "mine",
        &json!([{"id": "gamma", "parameters": {"gamma": 150}}]),
    )]));
    auto.touch(&original.entry.id);
    wait("the new output is stored", || auto.status().done == 2);
    let made = auto.enhanced();
    assert_eq!(made.len(), 1, "the earlier output was replaced");
    assert_ne!(made[0].entry.id, first);
    assert_eq!(
        auto.station.index.rule_versions("mine", &original.entry.id),
        [made[0].entry.id.clone()]
    );
    assert_eq!(auto.runner.rule_status()["mine"].replaced, 1);
    assert!(
        auto.drain()
            .iter()
            .any(|e| matches!(e, ProductEvent::Replaced { count: 1, .. }))
    );
    // The original is untouched.
    assert_eq!(
        auto.original_named("c13-FD-0-complete.png").checksum,
        original.checksum
    );
    auto.stop();
}

#[test]
fn a_rule_that_cannot_run_is_reported_once_and_never_run() {
    let broken = chain_rule(
        "broken",
        &json!([{"id": "invert"}, {"id": "no-such-operation"}]),
    );
    let auto = Auto::new(settings(vec![
        broken,
        chain_rule("fine", &json!([{"id": "invert"}])),
    ]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("13", "FD", 900, "complete", false),
    ]);
    wait("the valid rule ran twice", || auto.status().done == 2);
    auto.settle();
    let invalid: Vec<String> = auto
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            ProductEvent::Invalid { rule, reason } => Some(format!("{rule}: {reason}")),
            _ => None,
        })
        .collect();
    assert_eq!(invalid.len(), 1, "{invalid:?}");
    assert!(
        invalid[0].starts_with("broken: recipe.steps"),
        "{invalid:?}"
    );
    assert_eq!(auto.status().failed, 0);
    assert!(auto.runner.rule_status()["broken"].last_error.is_some());
    assert!(
        auto.enhanced()
            .iter()
            .all(|p| p.entry.rule.as_deref() == Some("fine"))
    );
    auto.stop();
}

#[test]
fn a_backfill_counts_makes_and_reports_its_progress() {
    use crate::auto_products::BackfillRefused;

    // The master switch is off: nothing is made on arrival, and the back-fill works anyway.
    let fine = chain_rule("fine", &json!([{"id": "invert"}]));
    let auto = Auto::new(ProductSettings {
        enabled: false,
        rules: vec![fine, fc_rule()],
    });
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
        scan_image("13", "FD", 900, "complete", false),
        scan_image("13", "FD", 1_800, "incomplete", false),
        scan_image("7", "FD", 0, "complete", false),
    ]);
    auto.settle();
    assert!(auto.enhanced().is_empty());
    let from = UNIX_EPOCH + Duration::from_secs(BASE_TIME - 60);
    let to = UNIX_EPOCH + Duration::from_secs(BASE_TIME + 3_600);
    let count = auto.runner.backfill_count("fine", from, to).unwrap();
    assert_eq!((count.count, count.truncated), (2, false));
    // A rule of several channels counts each scan once (its first channel).
    assert_eq!(auto.runner.backfill_count("fc", from, to).unwrap().count, 1);
    let started = auto.runner.start_backfill("fine", from, to).unwrap();
    assert_eq!((started.total, started.running), (2, true));
    wait("the back-fill ends", || {
        auto.runner.backfill().is_some_and(|b| !b.running)
    });
    let ended = auto.runner.backfill().unwrap();
    assert_eq!(
        (ended.processed, ended.made, ended.skipped, ended.failed),
        (2, 2, 0, 0)
    );
    assert!(!ended.cancelled);
    assert_eq!(auto.enhanced().len(), 2);
    assert!(
        auto.drain()
            .iter()
            .any(|e| matches!(e, ProductEvent::BackfillEnded { .. }))
    );
    // Again: everything is already stored.
    auto.runner.start_backfill("fine", from, to).unwrap();
    wait("the second back-fill ends", || {
        auto.runner.backfill().is_some_and(|b| !b.running)
    });
    let again = auto.runner.backfill().unwrap();
    assert_eq!((again.made, again.skipped), (0, 2));
    // The false colour of the one complete scan.
    auto.runner.start_backfill("fc", from, to).unwrap();
    wait("the false colour back-fill ends", || {
        auto.runner
            .backfill()
            .is_some_and(|b| !b.running && b.rule == "fc")
    });
    assert_eq!(auto.runner.backfill().unwrap().made, 1);
    // Refusals.
    assert_eq!(
        auto.runner.start_backfill("nothing", from, to),
        Err(BackfillRefused::UnknownRule)
    );
    assert_eq!(
        auto.runner.start_backfill("fine", to, from),
        Err(BackfillRefused::Range)
    );
    let far = to + Duration::from_hours(40 * 24);
    assert_eq!(
        auto.runner.backfill_count("fine", from, far),
        Err(BackfillRefused::Range)
    );
    assert!(!auto.runner.cancel_backfill(), "nothing runs");
    auto.stop();
}

#[test]
fn each_rule_is_a_product_line_of_its_own() {
    let auto = Auto::new(settings(vec![
        chain_rule("first", &json!([{"id": "invert"}])),
        chain_rule(
            "second",
            &json!([{"id": "gamma", "parameters": {"gamma": 150}}]),
        ),
    ]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("13", "FD", 900, "complete", false),
    ]);
    wait("both rules ran on both scans", || auto.status().done == 4);
    let rt = runtime();
    let latest = rt
        .block_on(index::latest_per_product(&auto.station.database, "goes-19"))
        .unwrap();
    let lines: Vec<(String, Option<String>)> = latest
        .iter()
        .map(|e| (e.product_type.clone(), e.rule.clone()))
        .collect();
    assert!(lines.contains(&("enhanced".to_owned(), Some("first".to_owned()))));
    assert!(lines.contains(&("enhanced".to_owned(), Some("second".to_owned()))));
    assert!(lines.contains(&("image-abi".to_owned(), None)));
    let key = |rule: Option<&str>| index::SeriesKey {
        satellite: "goes-19".to_owned(),
        product_type: "enhanced".to_owned(),
        channel: Some("13".to_owned()),
        region: Some("FD".to_owned()),
        rule: rule.map(str::to_owned),
    };
    let from = UNIX_EPOCH + Duration::from_secs(BASE_TIME - 60);
    let to = UNIX_EPOCH + Duration::from_secs(BASE_TIME + 3_600);
    for (rule, frames) in [(Some("first"), 2), (Some("second"), 2), (None, 0)] {
        let series = rt
            .block_on(index::series(
                &auto.station.database,
                &key(rule),
                from,
                to,
                10,
            ))
            .unwrap();
        assert_eq!(series.len(), frames, "{rule:?}");
    }
    // The gallery filter and its facet.
    let query = index::IndexQuery {
        rule: vec!["second".to_owned()],
        ..index::IndexQuery::default()
    };
    let page = rt
        .block_on(index::list(&auto.station.database, &query))
        .unwrap();
    assert_eq!(page.total, 2);
    let facets = rt
        .block_on(index::facets(
            &auto.station.database,
            &index::IndexQuery::default(),
        ))
        .unwrap();
    let values: Vec<(&str, u64)> = facets
        .rule
        .values
        .iter()
        .map(|v| (v.value.as_str(), v.count))
        .collect();
    assert_eq!(values, [("first", 2), ("second", 2)]);
    auto.stop();
}

/// A navigated 60-pixel full disk of `channel` (the test disk of task 246), calibrated when asked.
fn navigated(channel: &str, calibrated: bool) -> StoredProduct {
    let mut product = super::overlay::disk(&format!("nav-{channel}.png"), true);
    product.record = product
        .record
        .replace("image.channel=13", &format!("image.channel={channel}"));
    if calibrated {
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
    }
    product
}

/// The defaults of the configuration carry the borders: a chain rule draws them after its gradient,
/// and a false colour rule after the composition (the georeference of the source of the same size),
/// recorded in the metadata and in the processing history.
#[test]
fn the_borders_are_burned_into_the_coloured_outputs_of_the_rules() {
    let overlay = json!({"borders": true, "states": false, "grid": true, "colour": "white"});
    let ir = rule(
        "ir",
        &json!({"name": "IR", "enabled": true, "kind": "enhanced", "channels": ["13"],
            "recipe": {"type": "chain", "steps": [{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]},
            "overlay": overlay}),
    );
    let fc = rule(
        "fc",
        &json!({"name": "FC", "enabled": true, "kind": "false-colour",
            "recipe": {"type": "composition", "example": "false-colour-fc"}, "overlay": overlay}),
    );
    let auto = Auto::new(settings(vec![ir, fc]));
    auto.offer(vec![navigated("13", true), navigated("2", false)]);
    wait("both outputs are stored", || auto.status().done == 2);
    let made = auto.enhanced();
    let of = |rule: &str| {
        made.iter()
            .find(|p| p.entry.rule.as_deref() == Some(rule))
            .unwrap()
    };
    let field = |id: &str, name: &str| {
        swr_storage::metadata::list_blocking(&auto.station.database, id)
            .unwrap()
            .into_iter()
            .find(|f| f.name == name)
            .map(|f| f.value)
    };
    // The chain rule: the gradient and the overlay in one chain (the legend band needs a larger image).
    let ir_version = of("ir");
    let reference = swr_storage::files::find_blocking(
        &auto.station.database,
        ir_version.area,
        &ir_version.path,
    )
    .unwrap()
    .unwrap();
    let described = auto
        .station
        .index
        .describe_enhancement(&ir_version.entry.id, &reference);
    let ids: Vec<String> = described
        .chain
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids, ["gradient", "overlay"]);
    // The false colour: the post chain is recorded with the version and in its processing history.
    let fc_version = of("fc");
    assert_eq!(fc_version.entry.width, Some(super::overlay::SIDE));
    let post = field(&fc_version.entry.id, "enhance.post").unwrap();
    assert!(post.contains("overlay"), "{post}");
    let history = auto
        .station
        .index
        .processing_of(&fc_version.entry.id)
        .unwrap();
    assert_eq!(history.recipe.unwrap()["post"][0]["id"], "overlay");
    // The same rule without the overlay is another file: the borders changed pixels.
    let mut plain = fc_rule();
    plain.id = "fc".to_owned();
    auto.set(settings(vec![plain]));
    let channel_2 = auto.original_named("nav-2.png");
    auto.touch(&channel_2.entry.id);
    wait("the false colour without borders replaces it", || {
        auto.status().done == 3
    });
    let replaced = auto.enhanced();
    let fc_now = replaced
        .iter()
        .find(|p| p.entry.rule.as_deref() == Some("fc"))
        .unwrap();
    assert_ne!(fc_now.entry.id, fc_version.entry.id);
    assert_ne!(fc_now.checksum, fc_version.checksum);
    auto.stop();
}

#[test]
fn a_full_queue_drops_the_job_and_counts_it_and_reception_goes_on() {
    let auto = Auto::new(settings(vec![fc_rule()]));
    // The worker is held by a job and eight more wait: the queue is full.
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let index = auto.station.index.clone();
    let holder = std::thread::spawn(move || {
        index
            .shared
            .enhancer
            .submit_hold_for_test(Duration::from_secs(30), started_tx, release_rx)
    });
    started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut waiters = Vec::new();
    for _ in 0..crate::enhance::QUEUE_CAPACITY {
        let index = auto.station.index.clone();
        waiters.push(std::thread::spawn(move || {
            index
                .shared
                .enhancer
                .submit_for_test(Duration::from_secs(30))
        }));
    }
    wait("the queue is full", || {
        auto.station.index.enhance_status().queued == crate::enhance::QUEUE_CAPACITY
    });

    // The pair of a scan arrives: the job is dropped at once and the products are still indexed.
    let started = Instant::now();
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    wait("the job is dropped and counted", || {
        auto.status().dropped >= 1
    });
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(auto.status().done, 0);
    assert!(auto.enhanced().is_empty());

    release_tx.send(()).unwrap();
    holder.join().unwrap().unwrap();
    for waiter in waiters {
        waiter.join().unwrap().unwrap();
    }
    auto.stop();
}

/// Measures the false colour rule on a real-size scan, end to end through the runner: channel 02 at
/// 5424 x 5424 and channel 13 at 2712 x 2712 (the smaller source is enlarged), 8 bits. Prints the time
/// from the arrival of the second channel to the stored version. Run in release mode:
/// `cargo test --release -p swr-image --lib measure_the_automatic_false_colour -- --ignored --nocapture`.
#[test]
#[ignore = "builds two large images: run in release mode with --ignored --nocapture"]
fn measure_the_automatic_false_colour() {
    let auto = Auto::new(settings(vec![fc_rule()]));
    for (channel, side, k) in [("13", 2_712_u32, 0_usize), ("2", 5_424, 1)] {
        let mut product = image(&format!("full-{channel}.png"), 0, channel, "FD", "complete");
        product.bytes = encode_test_png(
            side,
            side,
            8,
            0,
            0,
            move |x, y| u32::try_from((x * 7 + y * 5 + k * 61) % 256).unwrap(),
            |_| 0,
        );
        println!(
            "original {channel}: {side} x {side}, {} octets",
            product.bytes.len()
        );
        if channel == "2" {
            std::thread::sleep(Duration::from_secs(20));
            println!("PHASE_START {:?}", std::time::SystemTime::now());
        }
        auto.station.offer(product);
    }
    let started = Instant::now();
    wait("the false colour is stored", || auto.status().done == 1);
    println!(
        "false colour stored {:.2?} after the second channel was offered (includes its indexing)",
        started.elapsed()
    );
    println!("PHASE_END {:?}", std::time::SystemTime::now());
    let made = auto.enhanced();
    assert_eq!(made.len(), 1);
    println!(
        "version: {:?} x {:?}",
        made[0].entry.width, made[0].entry.height
    );
    auto.stop();
}

/// The built-in rule of channel 13 as the runner reads it, without the overlay (the test images have no
/// navigation).
fn built_in_ch13() -> Rule {
    let mut value = swr_config::default_rules()["ch13-enhanced"].to_value();
    value["overlay"] = Value::Null;
    Rule::from_value("ch13-enhanced", &value).unwrap()
}

#[test]
fn a_built_in_rule_makes_its_animation_by_default_inside_the_bounds_of_task_392() {
    let rule = built_in_ch13();
    let spec = rule
        .animation
        .expect("the built-in rule asks for an animation");
    assert_eq!(spec.frames, 24);
    assert_eq!(spec.frame_ms, 500);
    let auto = Auto::new(settings(vec![rule]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the first output is stored", || auto.status().done == 1);
    auto.settle();
    assert!(animations(&auto).is_empty(), "one frame is no animation");
    auto.offer(vec![scan_image("13", "FD", 600, "complete", true)]);
    wait("the animation is stored", || !animations(&auto).is_empty());
    let made = animations(&auto);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].entry.format.as_deref(), Some("gif"));
    assert_eq!(made[0].entry.rule.as_deref(), Some("ch13-enhanced"));
    assert!(made[0].entry.width.unwrap() <= 768 && made[0].entry.height.unwrap() <= 768);
    // At most one animation per line inside the interval, and at most one kept.
    auto.offer(vec![scan_image("13", "FD", 1200, "complete", true)]);
    wait("the third output is stored", || auto.status().done == 3);
    auto.settle();
    assert_eq!(animations(&auto).len(), 1);
    auto.stop();
}

#[test]
fn the_animation_a_built_in_rule_makes_by_default_gets_its_marked_copy_when_the_scope_covers_the_gallery()
 {
    use crate::animation::{Settings, Watermarking};
    use crate::watermark::Mark;

    let auto = Auto::new(settings(vec![built_in_ch13()]));
    let mut watermark = swr_config::Watermark {
        scope: swr_config::WatermarkScope::PublicGallery,
        ..swr_config::Watermark::default()
    };
    watermark.text.content = "SKY".to_owned();
    let mark = Arc::new(Mark::new(&watermark, "Station", auto.station.dir.path()).unwrap());
    let shared = Arc::clone(&mark);
    auto.station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            watermark: Watermarking::On(Arc::clone(&shared)),
            ..Settings::default()
        }));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the first output is stored", || auto.status().done == 1);
    auto.offer(vec![scan_image("13", "FD", 600, "complete", true)]);
    wait("the animation is stored", || !animations(&auto).is_empty());
    let id = animations(&auto)[0].entry.id.clone();
    let cache = auto.station.dir.path().join("cache");
    wait("the marked copy is made", || {
        swr_storage::cache::marked_path(&cache, &id, mark.hash(), "gif")
            .is_some_and(|path| path.is_file())
    });
    auto.stop();
}

#[test]
fn a_full_animation_queue_skips_the_animation_and_reception_never_waits() {
    use crate::animation::mp4::fake::Fake;
    use crate::animation::{Request, Series, Settings, State, SubmitError};
    use swr_image_proc::animation::{Format, Output};

    let auto = Auto::new(settings(vec![built_in_ch13()]));
    let fake = Fake::new("hang");
    let path = fake.path();
    auto.station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            ffmpeg_path: path.clone(),
            ..Settings::default()
        }));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the first output is stored", || auto.status().done == 1);
    let frames: Vec<String> = auto.station.all().into_iter().map(|p| p.entry.id).collect();
    let asked = Request {
        series: Series {
            satellite: "goes-19".to_owned(),
            product_type: "image-abi".to_owned(),
            channel: Some("C13".to_owned()),
            region: Some("Full Disk".to_owned()),
            rule: None,
            from: std::time::UNIX_EPOCH,
            to: std::time::SystemTime::now() + Duration::from_hours(24),
        },
        frames,
        output: Output {
            format: Format::Mp4,
            fps: 5,
            max_side: 256,
            dwell_last_ms: 500,
        },
        automatic: false,
        stamp: None,
    };
    // One job runs (the encoder hangs), the queue behind it is filled, the next one is refused.
    let running = auto.station.index.animation_submit(asked.clone()).unwrap();
    wait("the first job runs", || {
        auto.station.index.animation_job(&running.id).unwrap().state == State::Running
    });
    let queued: Vec<_> = (0..crate::animation::MAX_QUEUED)
        .map(|_| auto.station.index.animation_submit(asked.clone()).unwrap())
        .collect();
    assert_eq!(
        auto.station
            .index
            .animation_submit(asked.clone())
            .unwrap_err(),
        SubmitError::Busy
    );

    // The second output arrives: it is made at once, the animation is skipped and nothing waits.
    let started = Instant::now();
    auto.offer(vec![scan_image("13", "FD", 600, "complete", true)]);
    wait("the second output is stored", || auto.status().done == 2);
    assert!(started.elapsed() < Duration::from_secs(20));
    auto.settle_notices();
    assert!(animations(&auto).is_empty());

    for job in queued.iter().chain([&running]) {
        let _ = auto.station.index.animation_cancel(&job.id);
    }
    auto.stop();
}

// ---- the USRadioguy tables (task 380) ----

/// The default rules of task 380 as the runner reads them, without the overlay (the test images have no
/// navigation), the false colour ones with a short wait.
fn usradioguy_rules(only: &[&str]) -> Vec<Rule> {
    swr_config::default_rules()
        .into_iter()
        .filter(|(id, _)| id.contains("usradioguy") || id.starts_with("fc-himawari9"))
        .filter(|(id, _)| only.is_empty() || only.contains(&id.as_str()))
        .map(|(id, rule)| {
            let mut value = rule.to_value();
            value["overlay"] = Value::Null;
            let mut rule = Rule::from_value(&id, &value).unwrap();
            rule.wait = SHORT_WAIT;
            rule
        })
        .collect()
}

/// A band of a relayed Himawari-9 full disk, in the index as the relay writes it.
fn himawari_band(band: &str, seconds: u64) -> StoredProduct {
    let mut product = scan_image(band, "FD", seconds, "complete", false);
    product.record = product
        .record
        .replace("image.satellite=GOES-19", "image.satellite=HIMAWARI-9");
    product
}

fn made_by(auto: &Auto) -> Vec<String> {
    let mut rules: Vec<String> = auto
        .enhanced()
        .into_iter()
        .filter_map(|p| p.entry.rule)
        .collect();
    rules.sort();
    rules
}

#[test]
fn a_goes_scan_gets_the_three_usradioguy_colour_products_and_the_channel_02_curve_by_itself() {
    let auto = Auto::new(settings(usradioguy_rules(&[])));
    assert_eq!(usradioguy_rules(&[]).len(), 6);
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    wait("the four products are stored", || auto.status().done == 4);
    assert_eq!(
        made_by(&auto),
        [
            "ch02-usradioguy",
            "fc-usradioguy",
            "fc-usradioguy-natural",
            "fc-usradioguy-night"
        ]
    );
    // The tables differ: four different pictures of one scan.
    let mut pictures = std::collections::BTreeSet::new();
    for product in auto.enhanced() {
        let file = auto.station.dir.path().join("derived").join(&product.path);
        let bytes = std::fs::read(&file).unwrap();
        assert!(!bytes.is_empty());
        pictures.insert(bytes);
    }
    assert_eq!(pictures.len(), 4);
    assert_eq!(auto.status().failed, 0);
    auto.stop();
}

#[test]
fn a_himawari_scan_gets_only_the_himawari_tables_and_a_goes_scan_none_of_them() {
    let auto = Auto::new(settings(usradioguy_rules(&[])));
    auto.offer(vec![himawari_band("VIS", 0), himawari_band("IR1", 20)]);
    wait("the two products are stored", || auto.status().done == 2);
    assert_eq!(made_by(&auto), ["fc-himawari9", "fc-himawari9-night"]);
    auto.stop();

    // The Himawari rules never take a GOES scan (and the other way round, above).
    let auto = Auto::new(settings(usradioguy_rules(&[
        "fc-himawari9",
        "fc-himawari9-night",
    ])));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    auto.settle();
    assert!(auto.enhanced().is_empty());
    assert_eq!(auto.status(), ProductStatus::default());
    auto.stop();
}

#[test]
fn the_usradioguy_rules_take_the_full_disk_only_and_a_rule_that_is_off_makes_nothing() {
    let mut rules = usradioguy_rules(&[]);
    for rule in &mut rules {
        if rule.id == "fc-usradioguy-night" {
            rule.enabled = false;
        }
    }
    let auto = Auto::new(settings(rules));
    auto.offer(vec![
        scan_image("13", "M1", 0, "complete", false),
        scan_image("2", "M1", 10, "complete", false),
    ]);
    auto.settle();
    assert!(
        auto.enhanced().is_empty(),
        "the default regions are FD only"
    );
    auto.offer(vec![
        scan_image("13", "FD", 600, "complete", false),
        scan_image("2", "FD", 610, "complete", false),
    ]);
    wait("three products are stored", || auto.status().done == 3);
    assert_eq!(
        made_by(&auto),
        ["ch02-usradioguy", "fc-usradioguy", "fc-usradioguy-natural"]
    );
    auto.stop();
}

#[test]
fn a_scan_without_its_second_channel_is_given_up_for_every_usradioguy_table_and_nothing_is_invented()
 {
    let auto = Auto::new(settings(usradioguy_rules(&[
        "fc-usradioguy",
        "fc-usradioguy-night",
        "fc-usradioguy-natural",
    ])));
    auto.offer(vec![scan_image("2", "FD", 0, "complete", false)]);
    wait("the three scans are given up", || {
        auto.status().given_up == 3
    });
    assert!(auto.enhanced().is_empty());
    let missing: Vec<String> = auto
        .drain()
        .into_iter()
        .filter_map(|event| match event {
            ProductEvent::GivenUp { missing, .. } => Some(missing),
            _ => None,
        })
        .collect();
    assert_eq!(missing, ["13", "13", "13"]);
    auto.stop();
}

/// The three tables of the `USRadioGuy` false colour, held for the longest wait so that nothing is
/// given up while a test looks at the waiting table.
fn long_waiting_rules() -> Vec<Rule> {
    let mut rules = usradioguy_rules(&[
        "fc-usradioguy",
        "fc-usradioguy-night",
        "fc-usradioguy-natural",
    ]);
    for rule in &mut rules {
        rule.wait = Duration::from_mins(60);
    }
    rules
}

#[test]
fn the_waiting_table_holds_max_waiting_scans_and_drops_and_counts_the_next_ones() {
    let auto = Auto::new(settings(long_waiting_rules()));
    // Three rules wait for the channel 13 of each scan: two scans more than fill the table.
    let scans = (MAX_WAITING as u64).div_ceil(3) + 2;
    for scan in 0..scans {
        auto.offer(vec![scan_image("2", "FD", scan * 600, "complete", false)]);
    }
    auto.settle();
    let status = auto.status();
    assert_eq!(status.waiting, MAX_WAITING as u64);
    assert_eq!(status.dropped, scans * 3 - MAX_WAITING as u64);
    assert_eq!((status.done, status.failed, status.given_up), (0, 0, 0));
    let dropped_events = auto
        .drain()
        .into_iter()
        .filter(|event| matches!(event, ProductEvent::Dropped { .. }))
        .count();
    assert_eq!(dropped_events as u64, status.dropped);
    auto.stop();
}

/// Measures what the waiting table costs: the memory of one entry, the resident memory of the
/// process with the table empty and full, and the scans dropped. An entry holds names and times,
/// never an image, and the images are made one at a time. `SWR_WAITING_SCANS` is the number of scans
/// offered (each asks for three entries, default 14). Run alone:
/// `cargo test --release -p swr-image --lib measure_the_waiting_table -- --ignored --nocapture`.
#[test]
#[ignore = "measurement: run in release mode with --ignored --nocapture"]
fn measure_the_waiting_table() {
    let scans: u64 = std::env::var("SWR_WAITING_SCANS")
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(14);
    let entry = std::mem::size_of::<crate::auto_products::Waiting>();
    println!(
        "one waiting entry: {entry} octets of structure plus its short strings (about 64 octets): {} octets for MAX_WAITING = {MAX_WAITING}",
        MAX_WAITING * (entry + 64)
    );
    // `SWR_WAITING_NO_RULES=1` offers the same images with no rule, to subtract the cost of indexing them.
    let rules = if std::env::var_os("SWR_WAITING_NO_RULES").is_some() {
        Vec::new()
    } else {
        long_waiting_rules()
    };
    let auto = Auto::new(settings(rules));
    std::thread::sleep(Duration::from_secs(1));
    let empty = memory("VmRSS");
    for scan in 0..scans {
        auto.offer(vec![scan_image("2", "FD", scan * 600, "complete", false)]);
    }
    auto.settle();
    let status = auto.status();
    println!(
        "{scans} scans asked for {} entries: waiting {}, dropped {}; VmRSS {empty} with the table empty (images in the index), {} full; peak {}",
        scans * 3,
        status.waiting,
        status.dropped,
        memory("VmRSS"),
        memory("VmHWM")
    );
    auto.stop();
}

// ---- GeoColor and GeoFusion (task 381) ----

/// The default rules of task 381, unchanged but for a short wait (the overlay of the defaults stays).
fn geocolor_rules() -> Vec<Rule> {
    swr_config::default_rules()
        .into_iter()
        .filter(|(id, _)| id.starts_with("usrg-"))
        .map(|(id, rule)| {
            let mut rule = Rule::from_value(&id, &rule.to_value()).unwrap();
            rule.wait = SHORT_WAIT;
            rule
        })
        .collect()
}

/// A full disk of 60 pixels of `satellite` seen from over `longitude`.
fn disk_of(satellite: &str, longitude: &str, channel: &str, calibrated: bool) -> StoredProduct {
    let mut product = navigated(channel, calibrated);
    product.name = format!("{satellite}-{channel}.png");
    // Clear warm land in the counts of each satellite (the relayed Himawari-9 ones are darker).
    let level = match channel {
        "2" => 90,
        "VIS" => 8,
        "IR1" => 20,
        _ => 30,
    };
    product.bytes = encode_test_png(60, 60, 8, 0, 0, move |_, _| level, |_| 0);
    product.record = product
        .record
        .replace(
            "image.satellite=GOES-19",
            &format!("image.satellite={satellite}"),
        )
        .replace("geos(-75.0)", &format!("geos({longitude})"));
    product
}

/// The pixels of the product the rule `rule` made.
fn pixels_of(auto: &Auto, rule: &str) -> (IndexedProduct, Vec<u16>) {
    let made = auto.enhanced();
    let product = made
        .iter()
        .find(|p| p.entry.rule.as_deref() == Some(rule))
        .unwrap();
    let file = auto.station.dir.path().join("derived").join(&product.path);
    let image = crate::rendition::decode::decode_samples_any(std::fs::read(file).unwrap()).unwrap();
    (product.clone(), image.samples)
}

#[test]
fn a_full_disk_gets_one_geocolor_and_one_geofusion_linked_to_its_channels_with_the_credit() {
    let auto = Auto::new(settings(geocolor_rules()));
    auto.offer(vec![
        disk_of("GOES-19", "-75.0", "13", true),
        disk_of("GOES-19", "-75.0", "2", false),
    ]);
    wait("the two products are stored", || auto.status().done == 2);
    assert_eq!(made_by(&auto), ["usrg-geocolor", "usrg-geofusion"]);
    // Another notice of the same scan makes nothing new.
    auto.touch(&auto.original_named("GOES-19-2.png").entry.id);
    auto.settle();
    assert_eq!(auto.enhanced().len(), 2);
    assert_eq!((auto.status().done, auto.status().failed), (2, 0));

    for (rule, fusion) in [("usrg-geocolor", false), ("usrg-geofusion", true)] {
        let (product, _) = pixels_of(&auto, rule);
        let info = auto
            .station
            .index
            .describe_composition(&product.entry.id)
            .unwrap();
        let parents: Vec<&str> = info.parents.iter().map(|p| p.id.as_str()).collect();
        let visible = auto.original_named("GOES-19-2.png").entry.id;
        let infrared = auto.original_named("GOES-19-13.png").entry.id;
        assert_eq!(parents, [&visible, &infrared, &infrared]);
        // The recipe read back from the metadata still has its merge.
        let merge = &info.recipe.unwrap()["merge"];
        assert_eq!(merge["kind"], "geocolor");
        assert_eq!(merge["fusion"].is_object(), fusion);
        let fields =
            swr_storage::metadata::list_blocking(&auto.station.database, &product.entry.id)
                .unwrap();
        let credit = fields.iter().find(|f| f.name == "enhance.credit").unwrap();
        for name in [
            "Carl Reinemann",
            "Pieter Noordhuis",
            "NASA",
            "Natural Earth",
        ] {
            assert!(credit.value.contains(name), "{name}");
        }
    }
    auto.stop();
}

/// The land is where the satellite of the image sees it: the relayed Himawari-9 gets Asia and Australia
/// with no setting, from its own navigation.
#[test]
fn a_relayed_satellite_gets_the_land_of_its_own_view() {
    let land_of = |satellite: &str, longitude: &str, channels: [&str; 2], rule: &str| {
        let mut rules = geocolor_rules();
        for rule in &mut rules {
            rule.overlay = None;
        }
        let auto = Auto::new(settings(rules));
        auto.offer(vec![
            disk_of(satellite, longitude, channels[1], true),
            disk_of(satellite, longitude, channels[0], false),
        ]);
        wait("the two products are stored", || auto.status().done == 2);
        let (_, pixels) = pixels_of(&auto, rule);
        auto.stop();
        // Every source pixel is the same level: what differs from a corner, off the Earth, is land.
        let sea = pixels[..3].to_vec();
        (0..3600)
            .map(|n| pixels[n * 3..][..3] != sea)
            .collect::<Vec<bool>>()
    };
    let east = land_of("GOES-19", "-75.0", ["2", "13"], "usrg-geocolor");
    let west = land_of("GOES-18", "-137.0", ["2", "13"], "usrg-geocolor");
    let himawari = land_of(
        "HIMAWARI-9",
        "140.7",
        ["VIS", "IR1"],
        "usrg-geocolor-himawari9",
    );
    // Points near the one under each satellite.
    let at = |land: &[bool], column: usize, line: usize| land[line * 60 + column];
    assert!(at(&east, 32, 36), "Peru");
    assert!(!at(&west, 30, 22), "the Pacific");
    assert!(at(&himawari, 27, 42), "Australia");
    assert!(!at(&east, 27, 42), "the Pacific off Peru");
}

#[test]
fn a_scan_without_a_channel_or_without_a_place_gets_no_composite_but_a_reason() {
    let auto = Auto::new(settings(geocolor_rules()));
    // GOES-18 relayed through GOES-19 carries channel 13 only.
    auto.offer(vec![disk_of("GOES-18", "-137.0", "13", true)]);
    wait("both are given up", || auto.status().given_up == 2);
    let events = auto.drain();
    assert!(events.iter().any(|e| matches!(
        e,
        ProductEvent::GivenUp { missing, reason, .. } if missing == "2" && reason.contains("channel 2")
    )));
    auto.stop();

    let auto = Auto::new(settings(geocolor_rules()));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", true),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    // Each channel that arrives with the other one already there tries again.
    wait("both fail", || auto.status().failed >= 2);
    assert!(auto.enhanced().is_empty());
    assert!(auto.drain().iter().any(|e| matches!(
        e,
        ProductEvent::Failed { reason, .. } if reason.contains("no navigation")
    )));
    auto.stop();
}

// ---- the neighbouring scan (task 446) ----

/// The GOES-19 full disk of `channel` taken `seconds` after the base time.
fn disk_at(channel: &str, seconds: u64) -> StoredProduct {
    let mut product = disk_of("GOES-19", "-75.0", channel, channel == "13");
    let stamp = |s: u64| swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(s));
    product.name = format!("disk-{channel}-{seconds}.png");
    product.record = product
        .record
        .replace(&stamp(BASE_TIME), &stamp(BASE_TIME + seconds));
    product.product_time = Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds));
    product.received = UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds + 30);
    product
}

/// The built-in `GeoColor` of GOES alone, with a short wait.
fn neighbouring_geocolor() -> Vec<Rule> {
    let mut rules = geocolor_rules();
    rules.retain(|rule| rule.id == "usrg-geocolor");
    assert!(rules[0].neighbour.is_some());
    rules
}

/// The originals the only version was made from (visible, infrared) and its metadata.
fn only_version(auto: &Auto) -> (Vec<String>, BTreeMap<String, String>) {
    let made = auto.enhanced();
    assert_eq!(made.len(), 1);
    let id = &made[0].entry.id;
    let info = auto.station.index.describe_composition(id).unwrap();
    let names = info.parents[..2]
        .iter()
        .map(|parent| {
            let all = auto.station.all();
            let original = all.iter().find(|p| p.entry.id == parent.id).unwrap();
            original.path.rsplit('/').next().unwrap().to_owned()
        })
        .collect();
    let fields = swr_storage::metadata::list_blocking(&auto.station.database, id).unwrap();
    let fields = fields.into_iter().map(|f| (f.name, f.value)).collect();
    (names, fields)
}

#[test]
fn channels_of_neighbouring_disks_make_one_picture_after_the_wait_that_says_both_times() {
    let auto = Auto::new(settings(neighbouring_geocolor()));
    // The clock of the scans is not exact: ten minutes and a few seconds are still the next disk.
    auto.offer(vec![disk_at("13", 0), disk_at("2", 604)]);
    wait("the picture is stored", || auto.status().done == 1);
    wait("no scan waits", || auto.status().waiting == 0);
    auto.settle();
    assert_eq!((auto.status().done, auto.status().given_up), (1, 0));
    let (parents, fields) = only_version(&auto);
    assert_eq!(parents, ["disk-2-604.png", "disk-13-0.png"]);
    // The picture has the time of the visible channel.
    let visible = auto.original_named("disk-2-604.png");
    assert_eq!(
        auto.enhanced()[0].entry.product_time,
        visible.entry.product_time
    );
    let time = |seconds: u64| {
        swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE_TIME + seconds))
    };
    assert_eq!(fields["enhance.scan_time.red"], time(604));
    assert_eq!(fields["enhance.scan_time.green"], time(0));
    assert_eq!(fields["enhance.tolerance_seconds"], "660");
    auto.stop();
}

#[test]
fn channels_of_one_disk_are_combined_at_once_and_never_with_the_neighbour() {
    let auto = Auto::new(settings(neighbouring_geocolor()));
    auto.offer(vec![
        disk_at("13", 0),
        disk_at("13", 600),
        disk_at("2", 610),
    ]);
    wait("the picture is stored", || auto.status().done == 1);
    wait("no scan waits", || auto.status().waiting == 0);
    auto.settle();
    let (parents, fields) = only_version(&auto);
    assert_eq!(parents, ["disk-2-610.png", "disk-13-600.png"]);
    assert!(!fields.contains_key("enhance.scan_time.red"));
    auto.stop();
}

#[test]
fn a_late_channel_of_the_same_disk_replaces_the_picture_made_with_the_neighbour() {
    let auto = Auto::new(settings(neighbouring_geocolor()));
    auto.offer(vec![disk_at("13", 0), disk_at("2", 600)]);
    wait("the first picture is stored", || auto.status().done == 1);
    wait("no scan waits", || auto.status().waiting == 0);
    auto.settle();
    auto.offer(vec![disk_at("13", 605)]);
    wait("the second picture is stored", || auto.status().done == 2);
    auto.settle();
    let (parents, _) = only_version(&auto);
    assert_eq!(parents, ["disk-2-600.png", "disk-13-605.png"]);
    auto.stop();
}

#[test]
fn a_disk_too_far_a_channel_that_never_came_and_a_rule_without_the_setting_are_given_up() {
    for (rules, products) in [
        (
            neighbouring_geocolor(),
            vec![disk_at("13", 0), disk_at("2", 1200)],
        ),
        (
            neighbouring_geocolor(),
            vec![disk_at("2", 0), disk_at("2", 600)],
        ),
        (
            neighbouring_geocolor()
                .into_iter()
                .map(|rule| Rule {
                    neighbour: None,
                    ..rule
                })
                .collect(),
            vec![disk_at("13", 0), disk_at("2", 600)],
        ),
    ] {
        let auto = Auto::new(settings(rules));
        auto.offer(products);
        wait("both scans are given up", || auto.status().given_up == 2);
        auto.settle();
        assert!(auto.enhanced().is_empty());
        auto.stop();
    }
}

/// Resets the peak of the resident memory of this process and reads it (Linux only).
fn reset_peak() {
    let _ = std::fs::write("/proc/self/clear_refs", "5");
}

fn memory(key: &str) -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            let line = text.lines().find(|l| l.starts_with(key))?;
            Some(line.split_once(':')?.1.trim().to_owned())
        })
        .unwrap_or_else(|| "not read on this system".to_owned())
}

/// Measures the composites on a full disk of 5424 x 5424, decoding, compositing, borders, encoding and
/// storing, against the false colour table alone. `SWR_GEOCOLOR_SCAN` names a folder with `ch02.png`,
/// `ch13.png` and their `.record` files (a real scan); without it both are synthetic. `SWR_KEEP_OUTPUT`
/// names a folder the results are copied to. Run in release mode, alone:
/// `cargo test --release -p swr-image --lib measure_geocolor_on_a_full_disk -- --ignored --nocapture`.
#[test]
#[ignore = "builds full-disk images: run in release mode with --ignored --nocapture"]
fn measure_geocolor_on_a_full_disk() {
    let station = station();
    let folder = std::env::var_os("SWR_GEOCOLOR_SCAN").map(std::path::PathBuf::from);
    for (channel, k) in [("2", 1_usize), ("13", 0)] {
        let mut product = navigated(channel, channel == "13");
        product.name = format!("full-{channel}.png");
        if let Some(folder) = &folder {
            let file = folder.join(format!("ch{channel:0>2}.png"));
            product.bytes = std::fs::read(&file).unwrap();
            product.record = std::fs::read_to_string(file.with_extension("png.record")).unwrap();
        } else {
            product.bytes = encode_test_png(
                5_424,
                5_424,
                8,
                0,
                0,
                move |x, y| u32::try_from((x / 9 + y / 7 + k * 61) % 256).unwrap(),
                |_| 0,
            );
            let small = super::overlay::NAVIGATION;
            product.record = product
                .record
                .replace(
                    "image.columns=60\nimage.lines=60\n",
                    "image.columns=5424\nimage.lines=5424\n",
                )
                .replace(small, super::navigation::FULL_DISK);
        }
        println!("channel {channel}: {} octets", product.bytes.len());
        station.offer(product);
    }
    wait("the products are indexed", || station.all().len() == 2);
    let find = |channel: &str| {
        let all = station.all();
        let of = |p: &&IndexedProduct| p.entry.channel.as_deref() == Some(channel);
        all.iter().find(of).unwrap().clone()
    };
    let (visible, infrared) = (find("2"), find("13"));
    for product in [&visible, &infrared] {
        wait("the thumbnail", || {
            matches!(
                station.index.thumbnail(product),
                crate::ThumbnailLookup::Ready { .. }
            )
        });
    }
    std::thread::sleep(Duration::from_secs(5));
    let sources = Sources {
        red: visible,
        green: infrared.clone(),
        blue: infrared,
    };
    let defaults = swr_config::default_rules();
    for id in ["fc-usradioguy", "usrg-geocolor", "usrg-geofusion"] {
        let prepared = Rule::from_value(id, &defaults[id].to_value())
            .unwrap()
            .prepare()
            .unwrap();
        let crate::rules::Work::Composition(recipe) = &prepared.work else {
            panic!("a composition");
        };
        reset_peak();
        let before = memory("VmRSS");
        let started = Instant::now();
        let saved = station
            .index
            .compose_save_with(&sources, recipe, &prepared.output);
        let elapsed = started.elapsed();
        println!(
            "{id}: {elapsed:.2?}, peak {} (before {before})",
            memory("VmHWM")
        );
        let id_of = saved.unwrap().version.id;
        if let Some(keep) = std::env::var_os("SWR_KEEP_OUTPUT") {
            let product = station.index.indexed_product(&id_of).unwrap();
            let from = station.dir.path().join("derived").join(&product.path);
            std::fs::copy(from, Path::new(&keep).join(format!("{id}.png"))).unwrap();
        }
    }
    station.stop();
}

/// The rule of channel 13 of the full disk with an animation of its newest two outputs (task 392).
fn animated_rule(frames: Option<u32>) -> Rule {
    let mut value = json!({"name": "Channel 13 enhanced", "enabled": true, "kind": "enhanced",
        "channels": ["13"], "regions": ["FD"],
        "recipe": {"type": "chain", "steps": [{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]}});
    if let Some(frames) = frames {
        value["animationFrames"] = json!(frames);
        value["animationFrameMs"] = json!(250);
    }
    rule("ch13-enhanced", &value)
}

fn animations(auto: &Auto) -> Vec<IndexedProduct> {
    auto.station
        .all()
        .into_iter()
        .filter(|p| p.entry.product_type == "animation")
        .collect()
}

#[test]
fn a_rule_with_an_animation_makes_the_gif_of_its_newest_outputs_once_and_listed_under_the_rule() {
    let auto = Auto::new(settings(vec![animated_rule(Some(2))]));
    auto.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the first output is stored", || auto.status().done == 1);
    auto.settle();
    assert!(animations(&auto).is_empty(), "one frame is no animation");

    auto.offer(vec![scan_image("13", "FD", 600, "complete", true)]);
    wait("the animation is stored", || !animations(&auto).is_empty());
    let made = animations(&auto);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].entry.format.as_deref(), Some("gif"));
    assert_eq!(made[0].entry.rule.as_deref(), Some("ch13-enhanced"));
    assert_eq!(
        made[0].entry.channel.as_deref(),
        auto.enhanced()[0].entry.channel.as_deref()
    );
    let fields =
        swr_storage::metadata::list_blocking(&auto.station.database, &made[0].entry.id).unwrap();
    let field = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    assert_eq!(field("animation.frame_count").as_deref(), Some("2"));
    assert_eq!(field("animation.fps").as_deref(), Some("4"));

    // A third output inside the interval asks for nothing more: a line has one animation at a time.
    auto.offer(vec![scan_image("13", "FD", 1200, "complete", true)]);
    wait("the third output is stored", || auto.status().done == 3);
    auto.settle();
    assert_eq!(animations(&auto).len(), 1);
    auto.stop();
}

#[test]
fn a_rule_without_an_animation_makes_none_and_the_default_is_off() {
    assert_eq!(animated_rule(None).animation, None);
    assert!(animated_rule(Some(1)).animation.is_none());
    assert_eq!(animated_rule(Some(12)).animation.unwrap().frames, 12);
    let auto = Auto::new(settings(vec![animated_rule(None)]));
    auto.offer(vec![
        scan_image("13", "FD", 0, "complete", true),
        scan_image("13", "FD", 600, "complete", true),
    ]);
    wait("both outputs are stored", || auto.status().done == 2);
    auto.settle();
    assert!(animations(&auto).is_empty());
    auto.stop();
}
