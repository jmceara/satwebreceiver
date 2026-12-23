// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in tables of the colour operations (task 103): lookup-table curves, colour maps and
//! gradients in physical units, each with the credit of its origin and its license. The numbers come
//! from the sources named in [`docs/protocols/goes-imagery-enhancements.md`] and are generated into
//! `tables.rs` by `tools/generate_tables.py` (the short stop lists of Goestools are in that
//! generated file too, so every number has a recorded origin). A table without a license statement
//! is used under the project owner's exception of 2026-11-18, with credit; the credit is part of the
//! data here, shown next to the preset in the interface and listed in `THIRD-PARTY-NOTICES.md`.

mod tables;

use crate::format::{ColorList, Gradient, Interpolation, LutTable};

/// Where a table comes from and under what terms it is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Credit {
    /// The source (a project, a site, a file).
    pub source: &'static str,
    /// The author or authors.
    pub author: &'static str,
    /// The license of the source, or what is known of it.
    pub license: &'static str,
    /// Where the source is.
    pub url: &'static str,
    /// How the table was made from the source.
    pub note: &'static str,
}

/// What a table is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A one-dimensional lookup table (operation `lut`).
    Lut,
    /// A colour map from a normalized value (operation `colormap`).
    ColorMap,
    /// A gradient in physical units (operation `gradient`).
    Gradient,
}

impl Kind {
    /// Stable identifier used by the API.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Lut => "lut",
            Self::ColorMap => "colormap",
            Self::Gradient => "gradient",
        }
    }
}

/// A built-in table as a client is told about it.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// The identifier: the value of the `preset` parameter.
    pub id: &'static str,
    /// What it is for.
    pub kind: Kind,
    /// A short English title.
    pub title: &'static str,
    /// What it is meant for.
    pub description: &'static str,
    /// The unit of a gradient (empty for the others).
    pub unit: &'static str,
    /// The first and last stop of a gradient, in thousandths of the unit.
    pub range: Option<(i64, i64)>,
    /// Whether a gradient has transparent stops (the result is RGBA).
    pub transparent: bool,
    /// Where it comes from.
    pub credit: &'static Credit,
}

const PROJECT: Credit = Credit {
    source: "SatWebReceiver",
    author: "The SatWebReceiver authors",
    license: "GPL-3.0-or-later",
    url: "",
    note: "Defined by the project as a few control points; not taken from another source.",
};
const GOESTOOLS: Credit = Credit {
    source: "Goestools goesproc configuration (as edited by usradioguy.com)",
    author: "Pieter Noordhuis (Goestools); edition by Carl Reinemann",
    license: "BSD-2-Clause (Goestools); the edited file has no license statement",
    url: "https://github.com/pietern/goestools",
    note: "Rough approximations of the McIDAS enhancements of NOAA/NESDIS/STAR; stops taken unchanged from goesproc-goesr.conf.",
};
const USRADIOGUY: Credit = Credit {
    source: "usradioguy.com, Custom Color Lookup Table",
    author: "Carl Reinemann",
    license: "No license statement; used under the project owner's exception of 2026-11-18, with credit",
    url: "https://usradioguy.com/custom-color-lookup-table/",
    note: "The SSEC/CIRA-style channel 13 block published on the page, stops unchanged.",
};
const USRADIOGUY_CH02: Credit = Credit {
    source: "USRadioguy edition of Goestools, share/usradioguy/usradioguy_ch02_curve.png",
    author: "Carl Reinemann (USRadioguy edition); Pieter Noordhuis (Goestools)",
    license: "BSD-2-Clause, Copyright 2017 Pieter Noordhuis (the licence of the repository); used with the project owner's authorization, with credit",
    url: "https://github.com/creinemann/goestools",
    note: "The 256 entries of the improved channel 02 contrast curve (usradioguy.com), unchanged; it is the curve the false colour products of the usradioguy tables use for the rows.",
};
const SATDUMP: Credit = Credit {
    source: "SatDump resources/lut/cal and resources/instrument_cfgs/abi.json",
    author: "SatDump contributors",
    license: "GPL-3.0",
    url: "https://github.com/SatDump/SatDump",
    note: "The 256-colour strip is spread evenly over the value range of the SatDump preset.",
};
const NONCMIP: Credit = Credit {
    source: "EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS, GOESnoncmip.conf",
    author: "Carl Reinemann; scripts by Taylor Bates",
    license: "No license statement; used under the project owner's exception of 2026-11-18, with credit",
    url: "https://github.com/creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS",
    note: "Level 2+ gradients in the unit of the product, stops unchanged.",
};
const MATPLOTLIB: Credit = Credit {
    source: "matplotlib perceptually uniform colour maps (_cm_listed.py)",
    author: "Nathaniel J. Smith, Stefan van der Walt, Eric Firing",
    license: "CC0-1.0",
    url: "https://github.com/matplotlib/matplotlib",
    note: "The 256-entry tables, unchanged.",
};

/// The data behind an entry.
enum Data {
    /// Stops: the value in thousandths and the colour as `0xRRGGBBAA`.
    Stops(&'static [(i64, u32)]),
    /// 256 colours spread evenly from the first to the last value (thousandths).
    Strip(i64, i64, &'static [[u8; 4]; 256]),
    /// 256 colours of a colour map.
    Map(&'static [[u8; 3]; 256]),
    /// Colours as `0xRRGGBB`, spread evenly.
    Colors(&'static [u32]),
    /// Lookup-table entries, spread evenly.
    Points(&'static [u16]),
    /// A curve of 256 octets (the output for each 8-bit count), the data file of a false colour curve.
    Octets(&'static [u8; 256]),
}

struct Item {
    entry: Entry,
    data: Data,
}

const fn lut(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    points: &'static [u16],
) -> Item {
    Item {
        entry: Entry {
            id,
            kind: Kind::Lut,
            title,
            description,
            unit: "",
            range: None,
            transparent: false,
            credit: &PROJECT,
        },
        data: Data::Points(points),
    }
}

const fn map(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    credit: &'static Credit,
    data: Data,
) -> Item {
    Item {
        entry: Entry {
            id,
            kind: Kind::ColorMap,
            title,
            description,
            unit: "",
            range: None,
            transparent: false,
            credit,
        },
        data,
    }
}

#[allow(clippy::too_many_arguments)]
const fn gradient(
    id: &'static str,
    title: &'static str,
    description: &'static str,
    unit: &'static str,
    range: (i64, i64),
    transparent: bool,
    credit: &'static Credit,
    data: Data,
) -> Item {
    Item {
        entry: Entry {
            id,
            kind: Kind::Gradient,
            title,
            description,
            unit,
            range: Some(range),
            transparent,
            credit,
        },
        data,
    }
}

static ITEMS: &[Item] = &[
    lut(
        "identity",
        "Identity",
        "Every value unchanged.",
        &[0, 65_535],
    ),
    lut(
        "inverted",
        "Inverted",
        "The scale reversed: the infrared images of the satellites are transmitted with the coldest as the brightest.",
        &[65_535, 0],
    ),
    lut(
        "s-curve",
        "S curve",
        "More contrast in the middle of the range, less at the ends.",
        &[0, 3_277, 16_384, 49_151, 62_258, 65_535],
    ),
    lut(
        "cold-tops",
        "Cold tops",
        "Darkens the warm half and spreads the cold cloud tops of an infrared image sent with the coldest as the brightest.",
        &[0, 1_311, 3_932, 13_107, 36_044, 65_535],
    ),
    Item {
        entry: Entry {
            id: "usradioguy-ch02",
            kind: Kind::Lut,
            title: "USRadioguy channel 02 curve",
            description: "The contrast curve of the USRadioguy false colour for the visible channel 2: it brightens the dark half so land and low cloud show. Used alone it makes the visible channel easier to look at.",
            unit: "",
            range: None,
            transparent: false,
            credit: &USRADIOGUY_CH02,
        },
        data: Data::Octets(include_bytes!("../../data/curve_usradioguy.bin")),
    },
    map(
        "grayscale",
        "Grayscale",
        "Black to white.",
        &PROJECT,
        Data::Colors(&[0x00_00_00, 0xff_ff_ff]),
    ),
    map(
        "grayscale-inverted",
        "Grayscale, inverted",
        "White to black.",
        &PROJECT,
        Data::Colors(&[0xff_ff_ff, 0x00_00_00]),
    ),
    map(
        "thermal",
        "Thermal",
        "Black, blue, cyan, green, yellow, red and white: a rainbow that rises in brightness.",
        &PROJECT,
        Data::Colors(&[
            0x00_00_00, 0x1a_00_66, 0x00_00_ff, 0x00_ff_ff, 0x00_ff_00, 0xff_ff_00, 0xff_00_00,
            0xff_ff_ff,
        ]),
    ),
    map(
        "viridis",
        "Viridis",
        "Perceptually uniform, readable in grayscale and by colour-blind viewers.",
        &MATPLOTLIB,
        Data::Map(&tables::VIRIDIS),
    ),
    map(
        "magma",
        "Magma",
        "Perceptually uniform, black to pale yellow through purple and pink.",
        &MATPLOTLIB,
        Data::Map(&tables::MAGMA),
    ),
    map(
        "inferno",
        "Inferno",
        "Perceptually uniform, black to pale yellow through purple and orange.",
        &MATPLOTLIB,
        Data::Map(&tables::INFERNO),
    ),
    map(
        "plasma",
        "Plasma",
        "Perceptually uniform, blue to yellow through purple and orange.",
        &MATPLOTLIB,
        Data::Map(&tables::PLASMA),
    ),
    gradient(
        "goestools-ch07",
        "Goestools, shortwave infrared (channel 07)",
        "Black to grey above 250 K, then cyan, navy, green, yellow, red for the cold side. The default of goesproc for channel 07.",
        "K",
        (190_000, 400_000),
        false,
        &GOESTOOLS,
        Data::Stops(&tables::GOESTOOLS_CH07),
    ),
    gradient(
        "goestools-wv",
        "Goestools, water vapour (channels 08 and 09)",
        "The default of goesproc for the water vapour channels: black, red and yellow for the dry side, navy and white for the moist side.",
        "K",
        (178_000, 276_000),
        false,
        &GOESTOOLS,
        Data::Stops(&tables::GOESTOOLS_WV),
    ),
    gradient(
        "goestools-ir",
        "Goestools, longwave infrared (channels 13, 14 and 15)",
        "A grey scale for the warm side and a colour scale for cold cloud tops, with a hard step at 238 K. The default of goesproc.",
        "K",
        (178_000, 333_000),
        false,
        &GOESTOOLS,
        Data::Stops(&tables::GOESTOOLS_IR),
    ),
    gradient(
        "ssec-cira-ch13",
        "SSEC/CIRA style, channel 13",
        "A channel 13 enhancement in the style of SSEC and CIRA, as published by usradioguy.com.",
        "K",
        (178_000, 333_000),
        false,
        &USRADIOGUY,
        Data::Stops(&tables::SSEC_CIRA_CH13),
    ),
    gradient(
        "satdump-ir",
        "SatDump, longwave infrared (channels 13, 14 and 15)",
        "The table of the SatDump presets Clean, Infrared and Dirty Longwave Window, 163 K to 330 K.",
        "K",
        (163_000, 330_000),
        false,
        &SATDUMP,
        Data::Strip(163_000, 330_000, &tables::SATDUMP_IR_11_15),
    ),
    gradient(
        "satdump-ir-transparent",
        "SatDump, longwave infrared, transparent",
        "As the previous one, with the warm side transparent so it can lie over another image.",
        "K",
        (163_000, 330_000),
        true,
        &SATDUMP,
        Data::Strip(163_000, 330_000, &tables::SATDUMP_IR_11_15_TRANSPARENT),
    ),
    gradient(
        "satdump-wv",
        "SatDump, water vapour (channels 08 and 09)",
        "The table of the SatDump presets Mid- and Upper-level Tropospheric Water Vapor, 180 K to 280 K.",
        "K",
        (180_000, 280_000),
        false,
        &SATDUMP,
        Data::Strip(180_000, 280_000, &tables::SATDUMP_WV_8_10),
    ),
    gradient(
        "satdump-shortwave",
        "SatDump, shortwave window (channel 07)",
        "The table of the SatDump preset Shortwave Window Band, 190 K to 400 K.",
        "K",
        (190_000, 400_000),
        false,
        &SATDUMP,
        Data::Strip(190_000, 400_000, &tables::SATDUMP_IR_7),
    ),
    gradient(
        "satdump-shortwave-transparent",
        "SatDump, shortwave window, transparent",
        "As the previous one, with the warm side transparent.",
        "K",
        (190_000, 400_000),
        true,
        &SATDUMP,
        Data::Strip(190_000, 400_000, &tables::SATDUMP_IR_7_TRANSPARENT),
    ),
    gradient(
        "l2-sst",
        "Level 2+ sea surface temperature (SST)",
        "Skin sea surface temperature, 180 K to 340 K, white where it is not water.",
        "K",
        (180_000, 340_000),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_SST),
    ),
    gradient(
        "l2-lst",
        "Level 2+ land surface temperature (LST)",
        "Skin land surface temperature, 215 K to 353 K.",
        "K",
        (215_000, 353_000),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_LST),
    ),
    gradient(
        "l2-dsi-cape",
        "Level 2+ CAPE (DSI)",
        "Convective available potential energy of the derived stability indices, 0 to 4980.9 J/kg.",
        "J/kg",
        (0, 4_980_925),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_DSI_CAPE),
    ),
    gradient(
        "l2-tpw",
        "Level 2+ total precipitable water (TPW)",
        "Total precipitable water, 0 to 99.6 mm.",
        "mm",
        (0, 99_619),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_TPW),
    ),
    gradient(
        "l2-rrqpe",
        "Level 2+ rainfall rate (RRQPE)",
        "Rainfall rate, 0 to 99.6 mm/h.",
        "mm/h",
        (0, 99_619),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_RRQPE),
    ),
    gradient(
        "l2-acht",
        "Level 2+ cloud top temperature (ACHT)",
        "Cloud top temperature, 180 K to 321 K.",
        "K",
        (180_000, 321_000),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_ACHT),
    ),
    gradient(
        "l2-acha",
        "Level 2+ cloud top height (ACHA)",
        "Cloud top height, 0 to 19 923 m.",
        "m",
        (0, 19_923_000),
        false,
        &NONCMIP,
        Data::Stops(&tables::L2_ACHA),
    ),
];

/// The value of the `preset` parameter that means "the table is in the `custom` parameter".
pub const CUSTOM: &str = "custom";

/// The values of the `preset` parameter of the `lut` operation.
pub const LUT_PRESETS: &[&str] = &[
    CUSTOM,
    "identity",
    "inverted",
    "s-curve",
    "cold-tops",
    "usradioguy-ch02",
];
/// The values of the `preset` parameter of the `colormap` operation.
pub const COLORMAP_PRESETS: &[&str] = &[
    CUSTOM,
    "grayscale",
    "grayscale-inverted",
    "thermal",
    "viridis",
    "magma",
    "inferno",
    "plasma",
];
/// The values of the `preset` parameter of the `gradient` operation.
pub const GRADIENT_PRESETS: &[&str] = &[
    CUSTOM,
    "goestools-ch07",
    "goestools-wv",
    "goestools-ir",
    "ssec-cira-ch13",
    "satdump-ir",
    "satdump-ir-transparent",
    "satdump-wv",
    "satdump-shortwave",
    "satdump-shortwave-transparent",
    "l2-sst",
    "l2-lst",
    "l2-dsi-cape",
    "l2-tpw",
    "l2-rrqpe",
    "l2-acht",
    "l2-acha",
];

/// Every built-in table, in the order the interface lists them.
#[must_use]
pub fn entries() -> Vec<Entry> {
    ITEMS.iter().map(|item| item.entry).collect()
}

/// The built-in table `id` of `kind`.
#[must_use]
pub fn entry(kind: Kind, id: &str) -> Option<Entry> {
    ITEMS
        .iter()
        .find(|item| item.entry.kind == kind && item.entry.id == id)
        .map(|item| item.entry)
}

fn item(kind: Kind, id: &str) -> Option<&'static Item> {
    ITEMS
        .iter()
        .find(|item| item.entry.kind == kind && item.entry.id == id)
}

/// The built-in gradient `id`.
#[must_use]
pub fn gradient_named(id: &str) -> Option<Gradient> {
    let item = item(Kind::Gradient, id)?;
    let stops: Vec<(i64, [u8; 4])> = match item.data {
        Data::Stops(stops) => stops
            .iter()
            .map(|&(value, rgba)| (value, rgba.to_be_bytes()))
            .collect(),
        Data::Strip(first, last, table) => table
            .iter()
            .enumerate()
            .map(|(i, color)| {
                let at = i64::try_from(i).unwrap_or(0);
                // Rounded to the nearest, as the `strip` of the text format.
                (first + ((last - first) * at + 127) / 255, *color)
            })
            .collect(),
        _ => return None,
    };
    Gradient::new(item.entry.unit, Interpolation::Rgb, stops).ok()
}

/// The built-in colour map `id`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn color_list_named(id: &str) -> Option<ColorList> {
    let colors: Vec<[u8; 3]> = match item(Kind::ColorMap, id)?.data {
        Data::Map(table) => table.to_vec(),
        Data::Colors(colors) => colors
            .iter()
            .map(|c| [(c >> 16) as u8, (c >> 8) as u8, *c as u8])
            .collect(),
        _ => return None,
    };
    ColorList::new(colors).ok()
}

/// The built-in lookup table `id`.
#[must_use]
pub fn lut_named(id: &str) -> Option<LutTable> {
    match item(Kind::Lut, id)?.data {
        Data::Points(points) => LutTable::new(points.to_vec()).ok(),
        // 65 535 = 255 x 257: an octet scaled to the 16-bit range exactly, so an 8-bit image gets back
        // the octet of the data file.
        Data::Octets(octets) => {
            LutTable::new(octets.iter().map(|&v| u16::from(v) * 257).collect()).ok()
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preset_lists_name_every_entry_once() {
        for (kind, presets) in [
            (Kind::Lut, LUT_PRESETS),
            (Kind::ColorMap, COLORMAP_PRESETS),
            (Kind::Gradient, GRADIENT_PRESETS),
        ] {
            let ids: Vec<&str> = entries()
                .iter()
                .filter(|e| e.kind == kind)
                .map(|e| e.id)
                .collect();
            assert_eq!(&presets[1..], ids.as_slice(), "{kind:?}");
            assert_eq!(presets[0], CUSTOM);
        }
    }

    #[test]
    fn every_entry_has_its_origin_and_license_and_builds() {
        for e in entries() {
            assert!(!e.title.is_empty() && !e.description.is_empty(), "{}", e.id);
            let c = e.credit;
            assert!(!c.source.is_empty() && !c.author.is_empty(), "{}", e.id);
            assert!(!c.license.is_empty() && !c.note.is_empty(), "{}", e.id);
            // A source other than the project's own has an address.
            assert!(
                c.url.starts_with("https://") || c.source == "SatWebReceiver",
                "{}",
                e.id
            );
            match e.kind {
                Kind::Lut => assert!(lut_named(e.id).is_some(), "{}", e.id),
                Kind::ColorMap => assert!(color_list_named(e.id).is_some(), "{}", e.id),
                Kind::Gradient => {
                    let g = gradient_named(e.id).unwrap();
                    assert_eq!(g.unit(), e.unit, "{}", e.id);
                    assert_eq!(g.has_alpha(), e.transparent, "{}", e.id);
                    let (first, last) = e.range.unwrap();
                    assert_eq!(g.stops().first().unwrap().0, first, "{}", e.id);
                    assert_eq!(g.stops().last().unwrap().0, last, "{}", e.id);
                }
            }
        }
    }

    #[test]
    fn the_channel_02_curve_of_the_usradioguy_edition_gives_back_the_octets_of_its_file() {
        let table = lut_named("usradioguy-ch02").unwrap();
        let file = include_bytes!("../../data/curve_usradioguy.bin");
        for value in 0..=255_u32 {
            assert_eq!(
                table.output_for(value, 255, 255),
                u32::from(file[value as usize]),
                "{value}"
            );
        }
        let credit = entry(Kind::Lut, "usradioguy-ch02").unwrap().credit;
        assert!(credit.author.contains("Carl Reinemann") && credit.author.contains("Noordhuis"));
        assert!(credit.license.contains("BSD-2-Clause"));
        assert_eq!(credit.url, "https://github.com/creinemann/goestools");
    }

    #[test]
    fn the_goestools_infrared_gradient_is_the_one_of_the_configuration() {
        let g = gradient_named("goestools-ir").unwrap();
        assert_eq!(g.stops().len(), 9);
        assert_eq!(g.color_at(333_000), [0, 0, 0, 255]);
        assert_eq!(g.color_at(238_000), [0xb9, 0xb9, 0xb9, 255]);
        assert_eq!(g.color_at(237_999), [0x00, 0xff, 0xff, 255]);
        assert_eq!(g.color_at(178_000), [255, 255, 255, 255]);
        let ssec = gradient_named("ssec-cira-ch13").unwrap();
        assert_eq!(ssec.stops().len(), 14);
        assert_eq!(ssec.color_at(193_150), [0x80, 0x00, 0x80, 255]);
    }

    #[test]
    fn a_strip_gradient_has_its_first_colour_at_the_start_of_its_range() {
        let g = gradient_named("satdump-ir").unwrap();
        assert_eq!(g.stops().len(), 256);
        assert_eq!(g.color_at(163_000), [255, 255, 255, 255]);
        assert_eq!(g.color_at(330_000), [1, 1, 1, 255]);
        let transparent = gradient_named("satdump-ir-transparent").unwrap();
        assert!(transparent.has_alpha());
        assert_eq!(transparent.color_at(330_000)[3], 0);
    }

    #[test]
    fn the_perceptually_uniform_maps_start_and_end_where_their_authors_put_them() {
        let viridis = color_list_named("viridis").unwrap();
        assert_eq!(viridis.color_for(0, 255), [68, 1, 84]);
        assert_eq!(viridis.color_for(255, 255), [253, 231, 37]);
        let magma = color_list_named("magma").unwrap();
        assert_eq!(magma.color_for(0, 255), [0, 0, 4]);
        assert_eq!(
            color_list_named("grayscale").unwrap().color_for(255, 255),
            [255, 255, 255]
        );
    }
}
