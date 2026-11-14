// SPDX-License-Identifier: GPL-3.0-or-later

//! Peak memory of the image handler (task 085), measured by a counting global allocator: the
//! largest number of octets allocated at once while images are assembled, encoded and delivered,
//! above what was allocated before (the input files). A synthetic segmented image runs in every test
//! run; the largest reference product, the GOES-19 full disk of 5 424 × 5 424 samples, needs the
//! external files of `goes19-hrit-image-fulldisk`:
//! `cargo test -p swr-plugin-goes-hrit --release --test image_memory -- --ignored --nocapture`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use swr_core::{ProfileId, Unit};
use swr_plugin::Output;
use swr_plugin_goes_hrit::image::{ImageHandler, ImageLimits, ImageReport};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};

struct PeakAllocator;

// Per thread: the tests of this binary run in parallel, and the handler allocates and frees on the
// thread that calls it.
thread_local! {
    static CURRENT: Cell<isize> = const { Cell::new(0) };
    static PEAK: Cell<isize> = const { Cell::new(0) };
}

fn grow(n: usize) {
    let now = CURRENT.get() + n.cast_signed();
    CURRENT.set(now);
    PEAK.set(PEAK.get().max(now));
}

fn shrink(n: usize) {
    CURRENT.set(CURRENT.get() - n.cast_signed());
}

// A test-only global allocator needs `unsafe` (the `GlobalAlloc` contract). It only forwards to
// `System` and counts; it is not part of any production binary.
#[allow(unsafe_code)]
// SAFETY: every method forwards its arguments unchanged to the system allocator, which upholds the
// `GlobalAlloc` contract; counting touches only `const`-initialized thread locals, which do not
// allocate.
unsafe impl GlobalAlloc for PeakAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        shrink(layout.size());
        // SAFETY: `ptr` was returned by `System` for this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        grow(layout.size());
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // Counted as a new block next to the old one, the worst case of a moving realloc.
        grow(new_size);
        shrink(layout.size());
        // SAFETY: `ptr` and `layout` come from this allocator; same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator;

/// Runs `files` through a handler and flushes it; returns the peak of octets allocated above the
/// level before, the octets of image products delivered, and the largest one.
fn measure(files: &[ReconstructedFile]) -> (usize, usize, usize) {
    let report = Arc::new(ImageReport::default());
    let mut handler = ImageHandler::new(ImageLimits::default(), report);
    handler.set_profile(ProfileId::RaspberryPi3);
    let mut output = Output::with_capacity(64);
    let base = CURRENT.get();
    PEAK.set(base);
    let mut delivered = 0;
    let mut largest = 0;
    let mut take = |output: &mut Output| {
        for unit in output.drain() {
            if let Unit::File(f) = unit
                && f.kind().starts_with("image-")
            {
                delivered += f.content().len();
                largest = largest.max(f.content().len());
            }
        }
    };
    for f in files {
        handler.handle(f, &mut output);
        take(&mut output);
    }
    handler.flush(&mut output);
    take(&mut output);
    let peak = usize::try_from(PEAK.get() - base).unwrap();
    (peak, delivered, largest)
}

fn file(name: String, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 1,
        apid: 0,
        file_counter: 0,
        decompressed: Some(bytes.clone()),
        compressed: true,
        kind: ProductKind::Image,
        name,
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
        bytes,
    }
}

fn record(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut r = vec![kind];
    r.extend_from_slice(&u16::try_from(payload.len() + 3).unwrap().to_be_bytes());
    r.extend_from_slice(payload);
    r
}

/// Segment `n` of 8 of a 1 024 × 1 024 8-bit image.
fn synthetic_segment(n: u16) -> ReconstructedFile {
    let (width, lines) = (1024u16, 128u16);
    let mut headers = Vec::new();
    let mut structure = vec![8];
    structure.extend_from_slice(&width.to_be_bytes());
    structure.extend_from_slice(&lines.to_be_bytes());
    structure.push(0);
    headers.extend(record(1, &structure));
    let mut segment = Vec::new();
    for v in [1u16, n, 0, n * lines, 8, width, 1024] {
        segment.extend_from_slice(&v.to_be_bytes());
    }
    headers.extend(record(128, &segment));
    let data: Vec<u8> = (0..usize::from(width) * usize::from(lines))
        .map(|i| (i % 251) as u8 ^ (i / 4096) as u8)
        .collect();
    let mut f = vec![0, 0, 16, 0];
    f.extend_from_slice(&u32::try_from(16 + headers.len()).unwrap().to_be_bytes());
    f.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    f.extend(headers);
    f.extend(data);
    file(format!("synthetic_{n:03}.lrit"), f)
}

#[test]
fn assembling_an_image_holds_the_image_and_one_encoded_copy() {
    let files: Vec<ReconstructedFile> = (0..8).map(synthetic_segment).collect();
    let (peak, delivered, largest) = measure(&files);
    let image = 1024 * 1024;
    assert!(delivered > 0);
    println!("synthetic 1024 x 1024: peak {peak} octets, PNG {largest} octets");
    // The sample buffer, the encoder's output sized for half the samples, the forwarded originals
    // (one segment at a time, drained), the compressor state and the row buffers.
    assert!(
        peak <= image + image / 2 + (1 << 16) + largest + 2 * 1024 * 1024,
        "peak {peak}"
    );
}

#[test]
#[ignore = "needs the external LRIT files of goes19-hrit-image-fulldisk"]
fn ext_peak_memory_of_the_largest_reference_product() {
    let set = "goes19-hrit-image-fulldisk";
    let roots: Vec<PathBuf> = std::iter::once(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/goes-hrit"),
    )
    .chain(std::env::var_os("SWR_REFERENCE_DATA").map(PathBuf::from))
    .collect();
    let dir = roots
        .iter()
        .map(|r| r.join(set).join("external/lrit"))
        .find(|d| d.is_dir())
        .expect("external LRIT files");
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    let files: Vec<ReconstructedFile> = names
        .iter()
        .map(|p| {
            file(
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(p).unwrap(),
            )
        })
        .collect();
    assert_eq!(files.len(), 16);
    let begun = std::time::Instant::now();
    let (peak, _, largest) = measure(&files);
    let elapsed = begun.elapsed();
    let image = 5424 * 5424;
    println!(
        "GOES-19 full disk 5424 x 5424: peak {peak} octets ({:.1} MiB), image {image}, PNG {largest}, \
         {:.2} s for the 16 segments, the encoding and the delivery",
        peak as f64 / f64::from(1 << 20),
        elapsed.as_secs_f64()
    );
    assert!(
        peak <= image + image / 2 + (1 << 16) + largest + 4 * 1024 * 1024,
        "peak {peak}"
    );
}

/// Segment `n` of 16 of a 5 424 × 5 424 8-bit image of white noise (task 229): the worst case of
/// the encoder, whose output does not compress.
fn noise_segment(n: u16, state: &mut u64) -> ReconstructedFile {
    let (width, lines) = (5424u16, 339u16);
    let mut headers = Vec::new();
    let mut structure = vec![8];
    structure.extend_from_slice(&width.to_be_bytes());
    structure.extend_from_slice(&lines.to_be_bytes());
    structure.push(0);
    headers.extend(record(1, &structure));
    let mut segment = Vec::new();
    for v in [2u16, n, 0, n * lines, 16, width, width] {
        segment.extend_from_slice(&v.to_be_bytes());
    }
    headers.extend(record(128, &segment));
    let data: Vec<u8> = (0..usize::from(width) * usize::from(lines))
        .map(|_| {
            *state ^= *state << 13;
            *state ^= *state >> 7;
            *state ^= *state << 17;
            state.to_be_bytes()[0]
        })
        .collect();
    let mut f = vec![0, 0, 16, 0];
    f.extend_from_slice(&u32::try_from(16 + headers.len()).unwrap().to_be_bytes());
    f.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    f.extend(headers);
    f.extend(data);
    file(format!("noise_{n:03}.lrit"), f)
}

#[test]
fn the_worst_case_image_stays_within_its_measured_bound() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let files: Vec<ReconstructedFile> = (0..16).map(|n| noise_segment(n, &mut state)).collect();
    let (peak, delivered, largest) = measure(&files);
    let image = 5424 * 5424;
    println!(
        "incompressible 5424 x 5424: peak {peak} octets ({:.1} MiB), PNG {largest} octets",
        peak as f64 / f64::from(1 << 20)
    );
    assert_eq!(delivered, largest, "one image");
    assert!(largest > 16 << 20 && largest <= swr_core::MAX_FILE_UNIT_BOUND);
    // The samples, the encoder output pre-sized to half of them and its growth to the full PNG
    // (counted as a moving reallocation), one forwarded segment, the compressor.
    assert!(
        peak <= image + image / 2 + largest + 4 * 1024 * 1024,
        "peak {peak}"
    );
}
