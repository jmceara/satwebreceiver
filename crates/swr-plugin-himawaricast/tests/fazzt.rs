// SPDX-License-Identifier: GPL-3.0-or-later

//! The datagrams of the broadcast and the files they carry (task 369): the received reference set,
//! then losses, repetitions and orders built by hand.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use common::{datagrams, expected_sha256, received_segments, sha256};
use proptest::prelude::*;
use swr_plugin_himawaricast::bzip2;
use swr_plugin_himawaricast::fazzt::{
    AssemblerConfig, Datagram, DatagramError, FileAssembler, FileEvent, IncompleteFile,
};
use swr_plugin_himawaricast::protocol::MAX_DECOMPRESSED_OCTETS;
use swr_plugin_himawaricast::testing::{content, contents, information};

const NAME: &str = "IMG_DK01B05_202009201110_010.bz2";

fn push_all(assembler: &mut FileAssembler, datagrams: &[Vec<u8>]) -> Vec<FileEvent> {
    let mut events = Vec::new();
    for d in datagrams {
        assembler.push(d, &mut events).unwrap();
    }
    events
}

fn received(events: &[FileEvent]) -> Vec<(&str, &[u8])> {
    events
        .iter()
        .filter_map(|e| match e {
            FileEvent::Received(f) => Some((f.name.as_str(), &f.data[..])),
            FileEvent::Incomplete(_) => None,
        })
        .collect()
}

fn pattern(octets: usize) -> Vec<u8> {
    (0..octets)
        .map(|i| u8::try_from(i * 7 % 251).unwrap())
        .collect()
}

#[test]
fn the_received_information_datagrams_announce_the_files_of_the_reference_set() {
    let all = datagrams("file_info_packets.bin");
    assert_eq!(all.len(), 176);
    let mut names = std::collections::BTreeMap::new();
    for d in &all {
        let Datagram::Information(i) = Datagram::parse(d).unwrap() else {
            panic!("not an information datagram");
        };
        assert_eq!(i.path, format!("\\HRIT_in\\{}", i.name));
        // Between 11 and 12 % of redundant parts on top of those that hold the file [HC-FZ-05].
        let needed = i.length.div_ceil(1411);
        assert!(
            (needed * 110..=needed * 113).contains(&(u64::from(i.parts_sent) * 100)),
            "{i:?}"
        );
        names.insert(i.name.to_owned(), (i.length, i.parts_sent, i.sent_at));
    }
    assert_eq!(names.len(), 18);
    assert_eq!(
        names["IMG_DK01B14_202007060930_004.bz2"],
        (527_543, 416, 1_594_028_309)
    );
    assert_eq!(names["IMG_DK01VIS_202007060930_001.bz2"].0, 3_118_230);
    // Announced and never carried: open, and closed as incomplete at the end.
    let mut assembler = FileAssembler::default();
    assert!(push_all(&mut assembler, &all).is_empty());
    assert_eq!(assembler.open_files(), 18);
    let mut events = Vec::new();
    assembler.finish(&mut events);
    assert_eq!(assembler.counters().files_incomplete, 18);
    assert!(received(&events).is_empty());
}

#[test]
fn the_received_content_holds_the_bzip2_stream_of_the_reference_set() {
    let all = datagrams("file_content_packets.bin");
    let mut joined = Vec::new();
    for (i, d) in all.iter().enumerate() {
        let Datagram::Content { file, part, data } = Datagram::parse(d).unwrap() else {
            panic!("not a content datagram");
        };
        assert_eq!((file, part as usize), (0xC602_DDE2, 344 + i));
        joined.extend_from_slice(data);
    }
    // The position and the size are those the manifest gives; the stream has its own checksums.
    let stream = &joined[211_583..211_583 + 337_087];
    let output = bzip2::decompress(stream, MAX_DECOMPRESSED_OCTETS).unwrap();
    assert_eq!(output.len(), 900_000);
    assert_eq!(
        sha256(&output),
        expected_sha256("himawaricast-fazzt-2020-07-06", "stream.bin")
    );
    // Without its information datagram and its first parts the file is never delivered.
    let mut assembler = FileAssembler::default();
    assert!(push_all(&mut assembler, &all).is_empty());
    let mut events = Vec::new();
    assembler.finish(&mut events);
    assert_eq!(
        events,
        [FileEvent::Incomplete(IncompleteFile {
            file: 0xC602_DDE2,
            name: None,
            parts_needed: None,
            parts_received: 474,
        })]
    );
}

#[test]
fn a_received_file_is_rebuilt_before_its_redundant_parts_arrive() {
    let (_, data) = received_segments().remove(0);
    let parts = contents(7, &data, 4);
    let sent = u32::try_from(parts.len()).unwrap();
    let mut assembler = FileAssembler::default();
    let mut events = Vec::new();
    assembler
        .push(&information(7, NAME, data.len(), sent), &mut events)
        .unwrap();
    for d in &parts[..parts.len() - 4] {
        assert!(events.is_empty());
        assembler.push(d, &mut events).unwrap();
    }
    assert_eq!(received(&events), [(NAME, &data[..])]);
    // What follows of the same file opens nothing.
    let mut late = parts[parts.len() - 4..].to_vec();
    late.push(information(7, NAME, data.len(), sent));
    assert!(push_all(&mut assembler, &late).is_empty());
    assert_eq!(assembler.open_files(), 0);
    let counters = assembler.counters();
    assert_eq!((counters.files_received, counters.repeated), (1, 5));
}

#[test]
fn the_order_and_the_repetition_of_the_datagrams_do_not_matter() {
    let data = pattern(10 * 1411 + 3);
    let mut order = contents(1, &data, 2);
    order.reverse();
    order.insert(3, order[0].clone());
    // The information comes after most parts.
    order.insert(9, information(1, NAME, data.len(), 13));
    let mut assembler = FileAssembler::default();
    let events = push_all(&mut assembler, &order);
    assert_eq!(received(&events), [(NAME, &data[..])]);
    // The redundant parts came first, before the length was known; one was repeated.
    assert_eq!(assembler.counters().repeated, 1);
}

#[test]
fn files_sent_at_the_same_time_do_not_mix() {
    let (a, b) = (pattern(5000), pattern(9000));
    let mut order = vec![
        information(1, "a.bz2", a.len(), 9),
        information(2, "b.bz2", b.len(), 9),
    ];
    let (pa, pb) = (contents(1, &a, 0), contents(2, &b, 0));
    for (i, d) in pb.iter().enumerate() {
        order.extend(pa.get(i).cloned());
        order.push(d.clone());
    }
    let events = push_all(&mut FileAssembler::default(), &order);
    assert_eq!(received(&events), [("a.bz2", &a[..]), ("b.bz2", &b[..])]);
}

#[test]
fn a_file_with_a_lost_part_is_incomplete_even_when_redundant_parts_arrived() {
    let data = pattern(10 * 1411);
    let mut order = contents(1, &data, 3);
    order.remove(4);
    order.insert(0, information(1, NAME, data.len(), 13));
    order.push(vec![0, 255, 8, 0, 1, 0, 0, 0]);
    let mut assembler = FileAssembler::default();
    let events = push_all(&mut assembler, &order);
    assert_eq!(
        events,
        [FileEvent::Incomplete(IncompleteFile {
            file: 1,
            name: Some(NAME.to_owned()),
            parts_needed: Some(10),
            parts_received: 9,
        })]
    );
    assert_eq!(assembler.counters().redundant, 3);
}

#[test]
fn an_abandoned_file_is_closed_and_the_memory_is_bounded() {
    let config = AssemblerConfig {
        max_open_files: 2,
        max_buffered_octets: 10 * 1411,
        max_idle_datagrams: 20,
    };
    let mut assembler = FileAssembler::new(config);
    let mut events = Vec::new();
    let part = pattern(1411);
    assembler.push(&content(1, 0, &part), &mut events).unwrap();
    assembler.push(&content(2, 0, &part), &mut events).unwrap();
    assert!(events.is_empty());
    // A third file closes the one idle the longest.
    assembler.push(&content(3, 0, &part), &mut events).unwrap();
    assert!(matches!(&events[..], [FileEvent::Incomplete(f)] if f.file == 1));
    // So does a part that needs more octets than the bound leaves.
    assembler.push(&content(3, 9, &part), &mut events).unwrap();
    assert!(matches!(&events[1..], [FileEvent::Incomplete(f)] if f.file == 2));
    // Repeated datagrams of a closed file make the open one idle.
    for _ in 0..21 {
        assembler.push(&content(1, 0, &part), &mut events).unwrap();
    }
    assert!(matches!(&events[2..], [FileEvent::Incomplete(f)] if f.file == 3));
    assert_eq!(assembler.open_files(), 0);
}

#[test]
fn a_datagram_with_impossible_fields_is_refused_and_counted() {
    let good = information(1, NAME, 5000, 5);
    let mut refused: Vec<(Vec<u8>, DatagramError)> = vec![
        (Vec::new(), DatagramError::Length),
        (good[..good.len() - 1].to_vec(), DatagramError::Length),
        (
            information(1, "../etc/passwd", 5000, 5),
            DatagramError::Information("name"),
        ),
        (
            information(1, ".hidden", 5000, 5),
            DatagramError::Information("name"),
        ),
        (
            information(1, "", 5000, 5),
            DatagramError::Information("name"),
        ),
        (
            information(1, NAME, 0, 5),
            DatagramError::Information("length"),
        ),
        // More than the parts sent can hold, and more than any file of the service.
        (
            information(1, NAME, 5 * 1411 + 1, 5),
            DatagramError::Information("length"),
        ),
        (
            information(1, NAME, usize::MAX, u32::MAX),
            DatagramError::Information("length"),
        ),
        (content(1, 0, &[]), DatagramError::Length),
        (content(1, 0, &[1; 1412]), DatagramError::Length),
        // Short parts are only possible at the end of a file of known length.
        (content(1, 0, &[1; 1410]), DatagramError::Length),
        (content(1, u32::MAX, &[1; 1411]), DatagramError::Length),
    ];
    let mut other = good.clone();
    other[1] = 9;
    refused.push((other, DatagramError::UnknownType(9)));
    let mut size = good;
    size[56] = 1;
    refused.push((size, DatagramError::Information("octets per part")));
    let mut assembler = FileAssembler::default();
    let mut events = Vec::new();
    for (i, (datagram, error)) in refused.iter().enumerate() {
        assert_eq!(assembler.push(datagram, &mut events), Err(*error), "{i}");
    }
    assert_eq!(assembler.counters().invalid, refused.len() as u64);
    assert_eq!(assembler.open_files(), 0);
}

#[test]
fn the_last_part_may_be_short() {
    let data = pattern(1411 + 100);
    let order = [
        information(1, NAME, data.len(), 2),
        content(1, 0, &data[..1411]),
        content(1, 1, &data[1411..]),
    ];
    let events = push_all(&mut FileAssembler::default(), &order);
    assert_eq!(received(&events), [(NAME, &data[..])]);
}

proptest! {
    #[test]
    fn arbitrary_datagrams_never_panic(
        datagrams in prop::collection::vec(
            (0_u8..5, prop::collection::vec(any::<u8>(), 0..400)), 0..40)
    ) {
        let mut assembler = FileAssembler::default();
        let mut events = Vec::new();
        for (kind, mut d) in datagrams {
            // Mostly a valid prefix, so that the fields behind it are reached.
            if kind > 0 && d.len() >= 8 {
                let size = u16::try_from(d.len()).unwrap().to_le_bytes();
                d[..4].copy_from_slice(&[0, [1, 3, 255, 1][usize::from(kind) - 1], size[0], size[1]]);
                let file = d[4] % 3;
                d[4..8].copy_from_slice(&[file, 0, 0, 0]);
            }
            let _ = assembler.push(&d, &mut events);
        }
        assembler.finish(&mut events);
        prop_assert_eq!(assembler.open_files(), 0);
    }

    #[test]
    fn a_file_is_delivered_exactly_when_every_part_that_holds_it_arrived(
        octets in 1_usize..20_000,
        lost in prop::collection::btree_set(0_usize..16, 0..3),
        seed in any::<u64>(),
    ) {
        let data = pattern(octets);
        let needed = octets.div_ceil(1411);
        let mut order: Vec<_> = contents(1, &data, 2)
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !lost.contains(i))
            .map(|(_, d)| d)
            .collect();
        order.push(information(1, NAME, octets, u32::try_from(needed + 2).unwrap()));
        // A deterministic shuffle.
        let mut state = seed | 1;
        for i in (1..order.len()).rev() {
            state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            order.swap(i, usize::try_from(state >> 33).unwrap() % (i + 1));
        }
        let mut assembler = FileAssembler::default();
        let mut events = push_all(&mut assembler, &order);
        assembler.finish(&mut events);
        let whole = lost.iter().all(|&l| l >= needed);
        prop_assert_eq!(received(&events).len(), usize::from(whole));
        if whole {
            prop_assert_eq!(received(&events)[0].1, &data[..]);
        }
    }
}
