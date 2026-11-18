// SPDX-License-Identifier: GPL-3.0-or-later

//! Easy mode of the colour images (task 252) through the real store, database, index and workers:
//! the false colour of a scan appears by itself when the second channel completes (in either order),
//! once; an incomplete original, another region or a scan too far apart does not trigger; a scan
//! whose channel does not come is given up with the reason; a switch that is off produces nothing;
//! the infrared gradient is stored for one channel and fails honestly without a calibration; a full
//! queue drops the job and counts it. The originals are compared before and after.

use std::fmt::Write as _;
use std::sync::Mutex;

use super::*;
use crate::auto_colour::{AutoColour, ColourEvent, ColourSettings, ColourStatus};
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

/// A short wait so that a scan is given up within a test.
const SHORT_WAIT: Duration = Duration::from_millis(400);

/// An original of channel `channel` of the scan `seconds` after the base time.
fn scan_image(channel: &str, region: &str, seconds: u64, status: &str, calibrated: bool) -> StoredProduct {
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

struct Easy {
    station: Station,
    colour: AutoColour,
    events: Subscription<ColourEvent>,
}

impl Easy {
    fn new(settings: ColourSettings) -> Self {
        let station = station();
        let settings = Arc::new(Mutex::new(settings));
        let shared = Arc::clone(&settings);
        let colour = AutoColour::start(
            &station.index,
            Arc::new(move || shared.lock().unwrap().clone()),
            &station.threads,
        )
        .unwrap();
        let events = colour.events().subscribe(64);
        Self {
            station,
            colour,
            events,
        }
    }

    fn status(&self) -> ColourStatus {
        self.colour.status()
    }

    /// Offers the products and waits until all of them are indexed.
    fn offer(&self, products: Vec<StoredProduct>) {
        let before = self.station.all().len();
        let count = products.len();
        for product in products {
            self.station.offer(product);
        }
        wait("the products are indexed", || {
            self.station.all().len() >= before + count
        });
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

    /// Lets the runner see what is queued, so that "nothing happened" is a finding and not a race.
    fn settle() {
        std::thread::sleep(Duration::from_millis(1_200));
    }

    fn stop(self) {
        assert!(self.colour.shutdown());
        self.station.stop();
    }
}

fn on() -> ColourSettings {
    ColourSettings {
        false_colour: true,
        infrared: false,
        wait: Duration::from_secs(300),
        ..ColourSettings::off()
    }
}

fn originals_of(station: &Station) -> BTreeMap<String, String> {
    files_of(&station.root)
}

#[test]
fn the_false_colour_appears_by_itself_when_the_second_channel_completes_in_either_order() {
    for order in [["13", "2"], ["2", "13"]] {
        let easy = Easy::new(on());
        easy.offer(vec![scan_image(order[0], "FD", 0, "complete", false)]);
        Easy::settle();
        assert!(easy.enhanced().is_empty(), "one channel makes nothing ({order:?})");
        assert_eq!(easy.status().waiting, 1);

        easy.offer(vec![scan_image(order[1], "FD", 20, "complete", false)]);
        // The derived versions live in their own area: the products directory is what the
        // originals are, and it is compared from here to the end.
        let before = originals_of(&easy.station);
        wait("the false colour is stored", || easy.status().done == 1);
        let made = easy.enhanced();
        assert_eq!(made.len(), 1, "{order:?}");
        let status = easy.status();
        assert_eq!((status.waiting, status.failed, status.dropped), (0, 0, 0));

        // A colour version of the size of the sources, linked to its sources.
        assert_eq!(made[0].entry.bit_depth, Some(8));
        let channel_2 = easy.original_named(&format!("c2-FD-{}-complete.png", if order[0] == "2" { 0 } else { 20 }));
        let info = easy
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

        // Nothing but the derived area changed: the originals are as they were.
        assert_eq!(originals_of(&easy.station), before, "{order:?}");
        easy.stop();
    }
}

#[test]
fn a_second_event_for_the_same_scan_is_already_stored_and_writes_nothing() {
    let easy = Easy::new(on());
    easy.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    wait("the false colour is stored", || easy.status().done == 1);
    let id = easy.original_named("c2-FD-10-complete.png").entry.id;
    // The row of channel 2 changes and changes back: two updates, the second is a complete image
    // again, so the same sources are matched again.
    assert!(easy.station.index.change_status(&id, ReceptionStatus::Incomplete).unwrap());
    assert!(easy.station.index.change_status(&id, ReceptionStatus::Complete).unwrap());
    wait("the repeated scan is already stored", || easy.status().skipped >= 1);
    assert_eq!(easy.enhanced().len(), 1);
    assert_eq!(easy.status().done, 1);
    easy.stop();
}

#[test]
fn an_incomplete_original_does_not_trigger_and_completing_it_does() {
    let easy = Easy::new(on());
    easy.offer(vec![
        scan_image("13", "FD", 0, "incomplete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    Easy::settle();
    assert!(easy.enhanced().is_empty());
    assert_eq!(easy.status().done, 0);
    // The incomplete image completes (an update of its row): the scan is made without any action.
    let id = easy.original_named("c13-FD-0-incomplete.png").entry.id;
    assert!(easy.station.index.change_status(&id, ReceptionStatus::Complete).unwrap());
    wait("the false colour is stored", || easy.status().done == 1);
    assert_eq!(easy.enhanced().len(), 1);
    easy.stop();
}

#[test]
fn another_region_or_a_scan_more_than_the_tolerance_apart_is_not_combined() {
    let easy = Easy::new(on());
    easy.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "M1", 5, "complete", false),
        scan_image("2", "FD", 120, "complete", false),
    ]);
    Easy::settle();
    assert!(easy.enhanced().is_empty());
    assert_eq!(easy.status().done, 0);
    // Three scans wait, each for its own channel.
    assert_eq!(easy.status().waiting, 3);
    easy.stop();
}

#[test]
fn a_scan_whose_channel_does_not_come_is_given_up_with_the_reason() {
    let mut settings = on();
    settings.wait = SHORT_WAIT;
    let easy = Easy::new(settings);
    easy.offer(vec![scan_image("13", "FD", 0, "complete", false)]);
    wait("the scan is given up", || easy.status().given_up == 1);
    let status = easy.status();
    assert_eq!((status.waiting, status.done, status.failed), (0, 0, 0));
    assert!(easy.enhanced().is_empty());
    let mut reasons = Vec::new();
    while let Some(delivery) = easy.events.try_recv() {
        if let ColourEvent::GivenUp { missing, reason } = delivery.event {
            reasons.push((missing, reason));
        }
    }
    assert_eq!(reasons.len(), 1);
    assert_eq!(reasons[0].0, "2");
    assert!(reasons[0].1.contains("channel 2") && reasons[0].1.contains("FD"));
    easy.stop();
}

#[test]
fn a_region_that_is_off_and_a_switch_that_is_off_produce_nothing() {
    let mut settings = on();
    settings.regions = vec!["M1".to_owned()];
    let easy = Easy::new(settings);
    easy.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    Easy::settle();
    assert!(easy.enhanced().is_empty());
    assert_eq!(easy.status(), ColourStatus::default());
    easy.stop();

    let easy = Easy::new(ColourSettings::off());
    easy.offer(vec![
        scan_image("13", "FD", 0, "complete", true),
        scan_image("2", "FD", 10, "complete", false),
        scan_image("7", "FD", 10, "complete", false),
    ]);
    Easy::settle();
    assert!(easy.enhanced().is_empty());
    assert_eq!(easy.status(), ColourStatus::default());
    easy.stop();
}

#[test]
fn the_infrared_gradient_is_stored_for_one_calibrated_channel_and_fails_without_calibration() {
    let mut settings = on();
    settings.false_colour = false;
    settings.infrared = true;
    let easy = Easy::new(settings);
    easy.offer(vec![scan_image("13", "FD", 0, "complete", true)]);
    wait("the infrared image is stored", || easy.status().done == 1);
    let made = easy.enhanced();
    assert_eq!(made.len(), 1);
    let saved = easy
        .station
        .index
        .describe_enhancement(&made[0].entry.id, &swr_storage::files::find_blocking(
            &easy.station.database,
            made[0].area,
            &made[0].path,
        ).unwrap().unwrap());
    assert_eq!(saved.channels, 3);
    let chain = saved.chain.unwrap();
    assert_eq!(chain[0]["id"], "gradient");
    assert_eq!(chain[0]["parameters"]["preset"], "goestools-ir");

    // Channel 7 without an image data function: the gradient is refused, counted as failed, and no
    // image is invented.
    easy.offer(vec![scan_image("7", "FD", 0, "complete", false)]);
    wait("the job fails", || easy.status().failed == 1);
    assert_eq!(easy.enhanced().len(), 1);
    // A channel that has no enhanced image (channel 3 here) is no job at all.
    easy.offer(vec![scan_image("3", "FD", 0, "complete", false)]);
    Easy::settle();
    let status = easy.status();
    assert_eq!((status.done, status.failed), (1, 1));
    easy.stop();
}

#[test]
fn a_full_queue_drops_the_job_and_counts_it_and_reception_goes_on() {
    let easy = Easy::new(on());
    // The worker is held by a job and eight more wait: the queue is full.
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let index = easy.station.index.clone();
    let holder = std::thread::spawn(move || {
        index
            .shared
            .enhancer
            .submit_hold_for_test(Duration::from_secs(30), started_tx, release_rx)
    });
    started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut waiters = Vec::new();
    for _ in 0..crate::enhance::QUEUE_CAPACITY {
        let index = easy.station.index.clone();
        waiters.push(std::thread::spawn(move || {
            index.shared.enhancer.submit_for_test(Duration::from_secs(30))
        }));
    }
    wait("the queue is full", || {
        easy.station.index.enhance_status().queued == crate::enhance::QUEUE_CAPACITY
    });

    // The pair of a scan arrives: the job is dropped at once and the products are still indexed.
    let started = Instant::now();
    easy.offer(vec![
        scan_image("13", "FD", 0, "complete", false),
        scan_image("2", "FD", 10, "complete", false),
    ]);
    // Each of the two events of the pair may try the job: at least one is dropped and counted.
    wait("the job is dropped and counted", || easy.status().dropped >= 1);
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(easy.status().done, 0);
    assert!(easy.enhanced().is_empty());

    release_tx.send(()).unwrap();
    holder.join().unwrap().unwrap();
    for waiter in waiters {
        waiter.join().unwrap().unwrap();
    }
    easy.stop();
}

/// Measures the false colour of the easy mode on a real-size scan, end to end through the runner:
/// channel 02 at 5424 x 5424 and channel 13 at 2712 x 2712 (the smaller source is enlarged), 8 bits.
/// Prints the time from the arrival of the second channel to the stored version, and the instants
/// of the phase so a process monitor can be read for its memory. Run in release mode:
/// `cargo test --release -p swr-image --lib measure_the_automatic_false_colour -- --ignored --nocapture`.
#[test]
#[ignore = "builds two large images: run in release mode with --ignored --nocapture"]
fn measure_the_automatic_false_colour() {
    let easy = Easy::new(on());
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
        println!("original {channel}: {side} x {side}, {} octets", product.bytes.len());
        if channel == "2" {
            // Let the thumbnails and renditions of the first original finish: they are not in the numbers.
            std::thread::sleep(Duration::from_secs(20));
            println!("PHASE_START {:?}", std::time::SystemTime::now());
        }
        easy.station.offer(product);
    }
    let started = Instant::now();
    wait("the false colour is stored", || easy.status().done == 1);
    println!(
        "false colour stored {:.2?} after the second channel was offered (includes its indexing)",
        started.elapsed()
    );
    println!("PHASE_END {:?}", std::time::SystemTime::now());
    let made = easy.enhanced();
    assert_eq!(made.len(), 1);
    println!("version: {:?} x {:?}", made[0].entry.width, made[0].entry.height);
    easy.stop();
}
