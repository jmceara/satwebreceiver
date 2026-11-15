// SPDX-License-Identifier: GPL-3.0-or-later

//! The text handler on a real administrative message (task 210, set `goes19-hrit-text-admin`).
//!
//! The capture of 2026-11-14 21:55–22:35 UTC holds one administrative message
//! (`GOES_EAST_Admin_message_updated_2025.04.07.lrit`: file type 2, NOAA product 1, virtual channel
//! 0). Its three VCDUs (in the repository) go through the frame, packet and file stages with every
//! handler of the plugin: the file is goeslrit's byte for byte, claimed once by the text handler as
//! an administrative message; the original bytes are the data field, equal to what goesproc's
//! `other` text handler writes (`expected/goesproc/`, obtained from a copy whose annotation goesproc
//! can parse: `tests/data/goes-hrit/tools/build-text-admin-set.py`), and the rendition is that text
//! decoded as UTF-8 with LF line ends, nothing replaced (LRIT-PRD-01, LRIT-PRD-04).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use swr_core::{FrameUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_plugin::{BuildContext, Output, Stage, StageFactory, resolve};
use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport};
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::product::{ProductStatus, RECORD_KIND};
use swr_plugin_goes_hrit::protocol::{SYMBOL_RATE, VCDU_OCTETS};
use swr_plugin_goes_hrit::text::{
    EXTENSION_RAW, EXTENSION_RENDITION, RENDITION_KIND, TextKind, TextLimits, extract,
};
use swr_plugin_goes_hrit::{Reports, stage_factories};

const SET: &str = "tests/data/goes-hrit/goes19-hrit-text-admin";
const NAME: &str = "GOES_EAST_Admin_message_updated_2025.04.07";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(SET)
}

fn goeslrit_file() -> Vec<u8> {
    std::fs::read(root().join(format!("input/lrit/{NAME}.lrit"))).unwrap()
}

fn goesproc_text() -> Vec<u8> {
    std::fs::read(root().join(format!("expected/goesproc/{NAME}.txt"))).unwrap()
}

/// What the rendition must be: goesproc's text decoded as UTF-8, CR LF as LF.
fn expected_rendition() -> String {
    String::from_utf8(goesproc_text())
        .unwrap()
        .replace("\r\n", "\n")
}

fn reconstructed(bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 0,
        apid: 0,
        file_counter: 0,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Text,
        name: format!("{NAME}.lrit"),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
    }
}

#[test]
fn the_real_administrative_message_keeps_its_bytes_and_renders_as_utf8() {
    let x = extract(&reconstructed(goeslrit_file()), &TextLimits::default());
    assert_eq!(x.kind, Some(TextKind::Admin));
    assert_eq!((x.replaced, x.controls), (0, 0));
    let [original, rendition] = x.products.as_slice() else {
        panic!("{} products", x.products.len());
    };
    assert_eq!(original.product.name, format!("{NAME}.{EXTENSION_RAW}"));
    assert_eq!(original.product.kind, "text-admin");
    assert_eq!(original.product.status, ProductStatus::Complete);
    // The original bytes: the data field, as goesproc writes it.
    assert_eq!(original.product.bytes, goesproc_text());
    let r = &original.product.record;
    assert_eq!(r.get("noaa.product_id"), Some("1"));
    assert_eq!(r.get("lrit.file_type"), Some("2"));
    assert_eq!(r.get("text.replaced"), Some("0"));
    assert_eq!(r.get("text.controls"), Some("0"));
    assert_eq!(r.get("transmitted"), None, "no time stamp record");
    assert!(
        r.get("text.title")
            .unwrap()
            .starts_with("The GOES-19 HRIT/EMWIN East broadcast")
    );
    // The rendition: UTF-8, its seven en dashes kept.
    assert_eq!(
        rendition.product.name,
        format!("{NAME}.{EXTENSION_RENDITION}")
    );
    let text = String::from_utf8(rendition.product.bytes.clone()).unwrap();
    assert_eq!(text, expected_rendition());
    assert_eq!(text.matches('\u{2013}').count(), 7);
    assert!(!text.contains('\u{fffd}'));
    assert_eq!(
        rendition.product.record.get("rendition.source_encoding"),
        Some("UTF-8")
    );
}

fn build(factory: &dyn StageFactory) -> Box<dyn Stage> {
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap()
}

fn drive(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut out = Vec::new();
    for u in inputs {
        stage.process(u, &mut output);
        out.extend(output.drain());
    }
    stage.flush(&mut output);
    out.extend(output.drain());
    out
}

/// The VCDUs of virtual channel 0 through the plugin's frame, packet and file stages; the file
/// stage with every handler of the plugin, or with none.
fn through_the_stages(with_handlers: bool) -> (Vec<Unit>, Reports) {
    let vcdus: Vec<Unit> = std::fs::read(root().join("input/vcdu-vc0.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(|v| {
            let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            f.set(v).unwrap();
            f.corrected = Some(true);
            Unit::Frame(f)
        })
        .collect();
    assert_eq!(vcdus.len(), 3);
    let reports = Reports::new(Duration::from_secs(1));
    let factories = stage_factories(&reports);
    let get = |kind: &str| {
        Arc::clone(
            factories
                .iter()
                .find(|f| f.kind() == kind)
                .unwrap_or_else(|| panic!("{kind}")),
        )
    };
    let frames = drive(
        build(get("goes-hrit.frame_decoding").as_ref()).as_mut(),
        &vcdus,
    );
    let packets = drive(
        build(get("goes-hrit.packet_reconstruction").as_ref()).as_mut(),
        &frames,
    );
    let out = if with_handlers {
        drive(
            build(get("goes-hrit.file_reconstruction").as_ref()).as_mut(),
            &packets,
        )
    } else {
        let bare = FileReconstructionFactory::new(Arc::new(FileReport::default()));
        drive(build(&bare).as_mut(), &packets)
    };
    (out, reports)
}

#[test]
fn the_vcdus_give_goeslrit_file_and_one_administrative_message() {
    // Without handlers: the file as transmitted, goeslrit's byte for byte.
    let (raw, _) = through_the_stages(false);
    let [Unit::File(file)] = raw.as_slice() else {
        panic!("{} units", raw.len());
    };
    assert_eq!(file.kind(), "lrit-text");
    assert_eq!(file.name(), format!("{NAME}.lrit"));
    assert!(file.complete);
    assert_eq!(file.content(), goeslrit_file().as_slice());

    // With every handler: claimed once, by the text handler, as an administrative message.
    let (out, reports) = through_the_stages(true);
    let mut kinds = BTreeMap::<String, Vec<Vec<u8>>>::new();
    for u in &out {
        let Unit::File(f) = u else {
            panic!("not a file")
        };
        kinds
            .entry(f.kind().to_owned())
            .or_default()
            .push(f.content().to_vec());
    }
    let types: Vec<&str> = kinds.keys().map(String::as_str).collect();
    assert_eq!(types, [RECORD_KIND, "text-admin", RENDITION_KIND]);
    assert_eq!(kinds[RECORD_KIND].len(), 2);
    assert_eq!(kinds["text-admin"], [goesproc_text()]);
    assert_eq!(kinds[RENDITION_KIND], [expected_rendition().into_bytes()]);
    let files = reports.files.snapshot().unwrap();
    assert_eq!(files.by_kind[ProductKind::Text.index()], 1);
    assert_eq!(files.unhandled[ProductKind::Text.index()], 0);
    assert_eq!(reports.text.snapshot().unwrap().replaced_octets, 0);
}
