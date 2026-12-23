// SPDX-License-Identifier: GPL-3.0-or-later

//! Weather bulletin classification (task 216): the 30 real bulletins kept in
//! `goes19-hrit-lrit-nominal` against the independent count of
//! `tests/data/goes-hrit/tools/bulletin-counts.py`; unit tests of UGC ranges and expiry, VTEC
//! actions, polygons, several segments, amended and corrected headings, wrapped UGC strings,
//! stations; bulletins of other origin classified by heading only; arbitrary input never panics.
//! The 847 bulletins of `goes19-hrit-emwin-long` are in `bulletin_long.rs` (external data).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;

use proptest::prelude::*;
use swr_plugin_goes_hrit::bulletin::{
    Bulletin, BulletinClass, BulletinFormat, RevisionKind, UgcExpiry, VtecAction,
    class_of_category, parse,
};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reference() -> Vec<(String, Vec<u8>)> {
    let dir = root().join("tests/data/goes-hrit/goes19-hrit-lrit-nominal/expected/emwin");
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(path).unwrap(),
            )
        })
        .collect();
    out.sort();
    out
}

fn crlf(text: &str) -> Vec<u8> {
    text.replace('\n', "\r\r\n").into_bytes()
}

fn numbers(b: &Bulletin) -> Vec<u16> {
    b.ugc()
        .flat_map(|u| {
            u.groups
                .iter()
                .flat_map(swr_plugin_goes_hrit::bulletin::UgcGroup::numbers)
        })
        .collect()
}

#[test]
fn the_reference_bulletins_match_the_independent_count() {
    let files = reference();
    assert_eq!(files.len(), 30);
    let (mut ugc, mut count, mut vtec, mut polygons) = (0, 0, 0, 0);
    for (name, bytes) in &files {
        let b = parse(bytes);
        assert_eq!(b.format, BulletinFormat::Nws, "{name}");
        assert!(b.heading.is_some(), "{name}");
        assert!(b.unparsed.is_empty(), "{name}: {:?}", b.unparsed);
        assert!(!b.retention_keys.is_empty(), "{name}");
        ugc += b.ugc().count();
        count += b
            .ugc()
            .flat_map(|u| &u.groups)
            .map(swr_plugin_goes_hrit::bulletin::UgcGroup::count)
            .sum::<usize>();
        vtec += b.vtec().count();
        polygons += b.polygons().count();
    }
    // bulletin-counts.py on the same directory: 30 headings, 19 UGC strings naming 21 numbers,
    // 1 VTEC string, 1 polygon.
    assert_eq!((ugc, count, vtec, polygons), (19, 21, 1, 1));
}

#[test]
fn the_reference_bulletins_are_classified_by_their_identifier() {
    let get = |suffix: &str| {
        let (name, bytes) = reference()
            .into_iter()
            .find(|(n, _)| n.ends_with(suffix))
            .unwrap();
        (name, parse(&bytes))
    };
    let (_, svs) = get("SVSPAHKY.TXT");
    assert_eq!(svs.class, BulletinClass::Alert);
    assert_eq!(svs.awips.as_ref().unwrap().category, "SVS");
    assert_eq!(svs.awips.as_ref().unwrap().site, "PAH");
    assert_eq!(svs.revision.as_ref().unwrap().kind, RevisionKind::Delayed);
    let v = svs.vtec().next().unwrap();
    assert_eq!(v.action, VtecAction::Exp);
    assert_eq!(v.event_key(), "KPAH.SV.W.0370");
    assert!(v.begin.is_none() && v.end.is_some());
    assert_eq!(svs.retention_keys, ["vtec:KPAH.SV.W.0370"]);
    let poly = svs.polygons().next().unwrap();
    assert_eq!(poly.points.len(), 4);
    assert_eq!(poly.points[0], (3805, 8765));
    assert!(
        svs.headlines()
            .next()
            .unwrap()
            .starts_with("SEVERE THUNDERSTORM WARNING HAS EXPIRED")
    );
    assert_eq!(numbers(&svs), vec![147, 163, 173]);

    let (_, afd) = get("AFDBOUCO.TXT");
    assert_eq!(afd.class, BulletinClass::Forecast);
    assert_eq!(afd.retention_keys, ["product:KBOU:AFDBOU"]);

    let (_, taf) = get("TAFHFOHI.TXT");
    assert_eq!(taf.class, BulletinClass::Aviation);
    assert!(taf.stations.iter().all(|s| s.starts_with('P')));
    assert!(taf.retention_keys[0].starts_with("airport:"));

    let (_, metar) = get("SAHOURLY.TXT");
    assert_eq!(metar.class, BulletinClass::Observation);
    assert!(metar.awips.is_none());
    assert!(!metar.stations.is_empty());
    assert!(metar.retention_keys[0].starts_with("station:"));
}

#[test]
fn ugc_ranges_and_expiry_are_expanded() {
    let b = parse(
        b"WWUS46 KHNX 141650\nWSWHNX\n\nURGENT\n\nCAZ323-325>330-150100-\n/O.NEW.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/\nText\n\n$$\n",
    );
    let u = b.ugc().next().unwrap();
    assert_eq!(
        u.expiry,
        UgcExpiry {
            day: 15,
            hour: 1,
            minute: 0
        }
    );
    assert_eq!(numbers(&b), vec![323, 325, 326, 327, 328, 329, 330]);
    assert_eq!(u.groups[0].state, "CA");
    assert_eq!(b.class, BulletinClass::Alert);
}

#[test]
fn several_states_and_both_kinds_are_separate_groups() {
    let b = parse(b"WWUS53 KPAH 112339\nSVSPAH\n\nINC147-163-KYZ001>003-ILC001-112349-\n");
    let groups: Vec<_> = b.ugc().next().unwrap().groups.iter().collect();
    assert_eq!(groups.len(), 3);
    assert_eq!((groups[0].state.as_str(), groups[0].count()), ("IN", 2));
    assert_eq!((groups[1].state.as_str(), groups[1].count()), ("KY", 3));
    assert_eq!(groups[2].state, "IL");
}

#[test]
fn a_wrapped_ugc_string_is_joined_and_a_missing_closing_dash_is_accepted() {
    let wrapped = parse(
        b"WWUS53 KPAH 112339\nSVSPAH\nINC001-003-005-007-009-011-013-\n015-017-019-112349-\n",
    );
    assert!(wrapped.unparsed.is_empty());
    assert_eq!(numbers(&wrapped).len(), 10);
    let bare = parse(b"ASUS43 KEAX 141705\nRWREAX\nMOZ028-029-141800\n...KANSAS CITY...\n");
    assert!(bare.unparsed.is_empty());
    assert_eq!(numbers(&bare), vec![28, 29]);
    // Headlines are decoded for alerts only: this is an area name of a roundup.
    assert_eq!(bare.headlines().count(), 0);
}

#[test]
fn malformed_ugc_and_vtec_lines_are_listed_and_the_rest_is_parsed() {
    let b = parse(
        b"WWUS46 KHNX 141650\nWSWHNX\nMTZ028>42-056-141800-\nCAZ001-141800-\n/O.XXX.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/\n/O.NEW.KHNX.WW.Y.0008.261114T1650Z-261117T1200Z/\n$$\n",
    );
    assert_eq!(b.unparsed.len(), 2);
    assert_eq!(b.unparsed[0].line, 3);
    assert_eq!(b.ugc().count(), 1);
    assert_eq!(b.vtec().count(), 1);
    assert_eq!(b.vtec().next().unwrap().tracking, 8);
    // A reversed range, a bad expiry, an impossible time, an unterminated string.
    for bad in [
        "CAZ010>005-141800-",
        "CAZ010-145900-",
        "CAZ010-141800",
        "CAZ010-",
    ] {
        let text = format!("WWUS46 KHNX 141650\nWSWHNX\n{bad}\n");
        let b = parse(text.as_bytes());
        // `CAZ010-141800` without the closing dash is the accepted bare form.
        let expect = usize::from(bad != "CAZ010-141800");
        assert_eq!(b.unparsed.len(), expect, "{bad}");
    }
    let b =
        parse(b"WWUS46 KHNX 141650\nWSWHNX\n/O.NEW.KHNX.WW.Y.0007.261314T1650Z-261117T1200Z/\n");
    assert_eq!(b.unparsed.len(), 1);
}

#[test]
fn vtec_actions_times_and_event_keys() {
    let actions = [
        ("NEW", VtecAction::New),
        ("CON", VtecAction::Con),
        ("EXT", VtecAction::Ext),
        ("EXA", VtecAction::Exa),
        ("EXB", VtecAction::Exb),
        ("UPG", VtecAction::Upg),
        ("CAN", VtecAction::Can),
        ("EXP", VtecAction::Exp),
        ("COR", VtecAction::Cor),
        ("ROU", VtecAction::Rou),
    ];
    for (code, action) in actions {
        let text = format!(
            "WWUS46 KHNX 141650\nWSWHNX\nCAZ001-150100-\n/O.{code}.KHNX.WS.W.0006.261114T1650Z-261117T1200Z/\n"
        );
        let b = parse(text.as_bytes());
        let v = b.vtec().next().unwrap();
        assert_eq!(v.action, action);
        assert_eq!(v.product_class, 'O');
        assert_eq!((v.office.as_str(), v.phenomenon.as_str()), ("KHNX", "WS"));
        assert_eq!(v.significance, 'W');
        let begin = v.begin.unwrap();
        assert_eq!(
            (begin.year, begin.month, begin.day, begin.hour, begin.minute),
            (2026, 11, 14, 16, 50)
        );
        assert_eq!(v.end.unwrap().day, 17);
    }
    // An event with no begin time (already in effect) keeps `None`, not an invented time.
    let b = parse(
        b"WHUS72 KMHX 141652\nMWWMHX\nAMZ135-231-141800-\n/O.EXT.KMHX.SC.Y.0097.000000T0000Z-261114T1800Z/\n",
    );
    assert!(b.vtec().next().unwrap().begin.is_none());
    assert_eq!(b.class, BulletinClass::Alert);
}

#[test]
fn several_segments_and_several_vtec_strings() {
    let text = "WWUS46 KHNX 141650\nWSWHNX\n\nURGENT\n\n\
CAZ323-325>330-150100-\n\
/O.CAN.KHNX.WS.W.0006.000000T0000Z-261117T1200Z/\n\
/O.NEW.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/\n\
...WINTER WEATHER ADVISORY IN EFFECT...\n\nText\n\n$$\n\n\
CAZ330-150100-\n\
/O.CON.KHNX.WW.Y.0008.261114T1650Z-261117T1200Z/\n\
...WINTER WEATHER ADVISORY\nREMAINS IN EFFECT...\n\nMore\n\n$$\n";
    let b = parse(&crlf(text));
    assert_eq!(b.segments.len(), 2);
    assert_eq!(b.segments[0].vtec.len(), 2);
    assert_eq!(b.segments[1].vtec.len(), 1);
    assert_eq!(
        b.headlines().collect::<Vec<_>>(),
        [
            "WINTER WEATHER ADVISORY IN EFFECT",
            "WINTER WEATHER ADVISORY REMAINS IN EFFECT"
        ]
    );
    assert_eq!(
        b.retention_keys,
        [
            "vtec:KHNX.WS.W.0006",
            "vtec:KHNX.WW.Y.0007",
            "vtec:KHNX.WW.Y.0008"
        ]
    );
}

#[test]
fn polygons_continue_over_lines_and_reject_bad_values() {
    let b = parse(
        b"WWUS53 KPAH 112339\nSVSPAH\nINC147-112349-\n\nLAT...LON 3805 8765 3817 8761\n      3817 10012 3793 8721\n\n$$\n",
    );
    let p = b.polygons().next().unwrap();
    assert_eq!(
        p.points,
        [(3805, 8765), (3817, 8761), (3817, 10012), (3793, 8721)]
    );
    for bad in [
        "LAT...LON 3805 8765 3817",
        "LAT...LON 38 8765",
        "LAT...LON 9999 8765",
        "LAT...LON",
    ] {
        let text = format!("WWUS53 KPAH 112339\nSVSPAH\n{bad}\n");
        let b = parse(text.as_bytes());
        assert_eq!(b.polygons().count(), 0, "{bad}");
        assert_eq!(b.unparsed.len(), 1, "{bad}");
    }
}

#[test]
fn amended_corrected_and_delayed_headings() {
    for (bbb, kind) in [
        ("RRA", RevisionKind::Delayed),
        ("AAB", RevisionKind::Amended),
        ("CCC", RevisionKind::Corrected),
        ("PAA", RevisionKind::Other),
    ] {
        let text = format!("FXUS62 KRAH 112339 {bbb}\nAFDRAH\n");
        let b = parse(text.as_bytes());
        let r = b.revision.unwrap();
        assert_eq!((r.kind, r.bbb.as_str()), (kind, bbb));
        assert_eq!(b.heading.unwrap().bbb.as_deref(), Some(bbb));
    }
    assert!(parse(b"FXUS62 KRAH 112339\nAFDRAH\n").revision.is_none());
}

#[test]
fn observation_and_taf_stations_become_retention_keys() {
    let metar = parse(&crlf(
        "SACA31 KWBC 141700\nMETAR\nMBJT NIL=\nMBPV 141700Z 27005KT 9999 BKN012CB 30/24 Q1012=\nMKJP 141700Z 14007KT 31/26\n     CEILOMETER RWY 30 NCD=\nMBPV 141700Z 27005KT=\n",
    ));
    assert_eq!(metar.class, BulletinClass::Observation);
    assert_eq!(metar.stations, ["MBJT", "MBPV", "MKJP"]);
    assert_eq!(
        metar.retention_keys,
        ["station:MBJT", "station:MBPV", "station:MKJP"]
    );
    let speci = parse(b"SPUS70 KWBC 141648\nSPECI\nSPECI PACE 141644Z AUTO 14003KT=\n");
    assert_eq!(speci.stations, ["PACE"]);
    let taf = parse(b"FTUS31 KWBC 141700\nTAF\nTAF AMD KDEN 141703Z 1418/1524 18019KT P6SM=\n");
    assert_eq!(taf.class, BulletinClass::Aviation);
    assert_eq!(taf.retention_keys, ["airport:KDEN"]);
    let hfo = parse(b"FTPA31 PHFO 112340\nTAFHFO\nTAF PHNL 112340Z 1200/1306 07012KT P6SM=\n");
    assert_eq!(hfo.awips.as_ref().unwrap().category, "TAF");
    assert_eq!(hfo.retention_keys, ["airport:PHNL"]);
}

#[test]
fn non_nws_bulletins_are_classified_by_heading_only() {
    let canada = parse(&crlf(
        "WWCN11 CWVR 141701\nYELLOW WARNING - WIND\nFOR COASTAL BRITISH COLUMBIA\n=NEW= GREATER VICTORIA\nCAZ323-150100-\n",
    ));
    assert_eq!(canada.format, BulletinFormat::NotParsed);
    assert!(canada.not_parsed_reason.is_some());
    assert!(canada.segments.is_empty() && canada.awips.is_none());
    assert_eq!(canada.heading.as_ref().unwrap().cccc, "CWVR");
    assert_eq!(canada.class, BulletinClass::Other);
    assert_eq!(canada.retention_keys, ["heading:WWCN11:CWVR"]);
    let taf = parse(b"FTAU31 YBBN 141700\nTAF AMD YSSY 141703Z 1418/1600 18019KT=\n");
    assert_eq!(taf.format, BulletinFormat::NotParsed);
    assert_eq!(taf.class, BulletinClass::Aviation);
    assert!(taf.stations.is_empty());
    assert_eq!(taf.retention_keys, ["heading:FTAU31:YBBN"]);
}

#[test]
fn text_without_a_heading_is_not_parsed() {
    for bytes in [
        &b""[..],
        b"\n\n",
        b"hello\nworld\n",
        b"\xff\xfe\x00",
        b"WWUS53 KPAH\n",
    ] {
        let b = parse(bytes);
        assert_eq!(b.format, BulletinFormat::NotParsed);
        assert!(b.heading.is_none());
        assert_eq!(b.class, BulletinClass::Other);
    }
    // Control codes before the heading (an SOH/ETX framed message) do not hide it.
    let b = parse(b"\x01\r\r\n\r\r\nWWUS53 KPAH 112339\r\r\nSVSPAH\r\r\n");
    assert!(b.heading.is_some());
}

#[test]
fn categories_not_in_the_table_are_other() {
    assert_eq!(class_of_category("TOR"), BulletinClass::Alert);
    assert_eq!(class_of_category("RWR"), BulletinClass::Observation);
    assert_eq!(class_of_category("XYZ"), BulletinClass::Other);
    let b = parse(b"FPUS82 KCHS 141710\nOPUCHS\n");
    assert_eq!(b.class, BulletinClass::Other);
    assert_eq!(b.retention_keys, ["product:KCHS:OPUCHS"]);
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(data in proptest::collection::vec(any::<u8>(), 0..800)) {
        let _ = parse(&data);
    }

    #[test]
    fn mutated_reference_bulletins_never_panic(
        index in 0usize..30,
        edits in proptest::collection::vec((any::<usize>(), any::<u8>()), 0..12),
        cut in any::<usize>(),
    ) {
        let files = reference();
        let mut bytes = files[index].1.clone();
        for (at, value) in edits {
            if !bytes.is_empty() {
                let len = bytes.len();
                bytes[at % len] = value;
            }
        }
        if !bytes.is_empty() {
            bytes.truncate(cut % (bytes.len() + 1));
        }
        let _ = parse(&bytes);
    }

    #[test]
    fn structured_lines_with_arbitrary_fields_never_panic(
        ugc in "[A-Z0-9>-]{0,60}",
        vtec in "/[OTEX]\\.[A-Z0-9.]{0,50}-?[0-9TZ]{0,12}/?",
        poly in "LAT\\.\\.\\.LON[ 0-9]{0,60}",
    ) {
        let text = format!("WWUS46 KHNX 141650\nWSWHNX\n{ugc}\n{vtec}\n{poly}\n$$\n...X...\n");
        let b = parse(text.as_bytes());
        prop_assert!(b.heading.is_some());
    }
}
