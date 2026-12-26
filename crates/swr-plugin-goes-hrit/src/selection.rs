// SPDX-License-Identifier: GPL-3.0-or-later

//! What the station stores (task 255): the kinds a reception keeps, and the tables that tell, at the
//! earliest safe point of the reception, which data can only lead to a kind that is not kept.
//!
//! Three tables, all pure, all tested on the real recordings
//! (`docs/modules/swr-plugin-goes-hrit.md#images-only-reception`):
//!
//! - [`kind_of_product_type`]: the product type of every unit the plugin delivers to the kind a
//!   person chooses (`image-abi` → satellite images, `emwin-text` → EMWIN text, …). A type the table
//!   does not know has no kind and is **not** an image: it is never stored while only images are
//!   kept.
//! - [`FILE_CLASSES`]: the class of an LRIT file (its headers, [`crate::lrit::classify`]) to the
//!   kinds it can yield. A file whose kinds are all dropped is counted and discarded right after
//!   its headers are read: no fill, no decompression, no EMWIN parsing, no ZIP extraction, no text
//!   decoding, no rendition, no product record, nothing reaches the product store.
//! - [`CHANNELS`]: the virtual channels that carry only non-image data in the operational table of
//!   `docs/protocols/goes-hrit.md` (administrative text, EMWIN, DCS), each verified on the
//!   recordings. A channel whose kinds are all dropped is not reassembled into packets at all; its
//!   VCDUs are counted. A channel absent from the table is never skipped: its files are judged one
//!   by one.
//!
//! Satellite images are always kept and the image channels are never skipped.

use std::sync::Arc;

use crate::lrit::ProductKind;

/// A kind of stored product, as a person chooses it (the Advanced list of
/// `docs/frontend/simple-forms.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StoredKind {
    /// Satellite images (`image-abi`, `image-nws`, `image-other`): always kept.
    Images,
    /// The original LRIT files of the images (`lrit-image`).
    OriginalImages,
    /// EMWIN text products (`emwin-text`).
    EmwinText,
    /// EMWIN graphics (`emwin-graphic`): weather charts, not satellite images.
    EmwinGraphics,
    /// Text messages (`text-nws`, `text-gts`, `text-admin`) and their renditions.
    TextMessages,
    /// DCS files (`unhandled-dcs`).
    Dcs,
    /// Everything else: the unknown EMWIN kinds and the files of an unknown class.
    Other,
}

impl StoredKind {
    /// Every kind, in order.
    pub const ALL: [Self; 7] = [
        Self::Images,
        Self::OriginalImages,
        Self::EmwinText,
        Self::EmwinGraphics,
        Self::TextMessages,
        Self::Dcs,
        Self::Other,
    ];

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Images => "images",
            Self::OriginalImages => "original-images",
            Self::EmwinText => "emwin-text",
            Self::EmwinGraphics => "emwin-graphics",
            Self::TextMessages => "text-messages",
            Self::Dcs => "dcs",
            Self::Other => "other",
        }
    }

    const fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The product type of every unit the plugin delivers, with its kind. The record that follows a
/// product (`product-record`) goes with its product and is not listed.
pub const PRODUCT_TYPES: [(&str, StoredKind); 17] = [
    ("image-abi", StoredKind::Images),
    ("image-nws", StoredKind::Images),
    ("image-other", StoredKind::Images),
    ("lrit-image", StoredKind::OriginalImages),
    ("emwin-text", StoredKind::EmwinText),
    ("emwin-graphic", StoredKind::EmwinGraphics),
    ("emwin-unknown", StoredKind::Other),
    ("text-nws", StoredKind::TextMessages),
    ("text-gts", StoredKind::TextMessages),
    ("text-admin", StoredKind::TextMessages),
    ("text-rendition", StoredKind::TextMessages),
    ("unhandled-dcs", StoredKind::Dcs),
    ("unhandled-other", StoredKind::Other),
    // A class delivered as received because no handler is registered for it (never the case with
    // every handler of the plugin; kept so that such a unit has a kind too).
    ("lrit-emwin", StoredKind::Other),
    ("lrit-text", StoredKind::TextMessages),
    ("lrit-dcs", StoredKind::Dcs),
    ("lrit-other", StoredKind::Other),
];

/// The kind of a product type; `None` for a type the table does not know, which is not an image.
#[must_use]
pub fn kind_of_product_type(product_type: &str) -> Option<StoredKind> {
    PRODUCT_TYPES
        .iter()
        .find(|(t, _)| *t == product_type)
        .map(|&(_, k)| k)
}

/// The kinds each LRIT file class can yield. The image class yields the images (always kept) and
/// the original files.
pub const FILE_CLASSES: [(ProductKind, &[StoredKind]); 5] = [
    (
        ProductKind::Image,
        &[StoredKind::Images, StoredKind::OriginalImages],
    ),
    (
        ProductKind::Emwin,
        &[
            StoredKind::EmwinText,
            StoredKind::EmwinGraphics,
            StoredKind::Other,
        ],
    ),
    (ProductKind::Text, &[StoredKind::TextMessages]),
    (ProductKind::Dcs, &[StoredKind::Dcs]),
    // The class the classification does not name: unknown, never guessed to be an image.
    (ProductKind::Other, &[StoredKind::Other]),
];

/// Virtual channels that carry only non-image data (table of `docs/protocols/goes-hrit.md`), with
/// the kinds each one yields; every row is checked on the recordings (the inventory of
/// `docs/protocols/goes-hrit-compatibility.md`). Channel 30 (DCS administration) is not listed: no
/// recording has it, so its files are judged one by one.
pub const CHANNELS: [(u8, &[StoredKind]); 5] = [
    // Administrative text.
    (0, &[StoredKind::TextMessages]),
    // EMWIN high priority, EMWIN graphics, EMWIN low priority.
    (
        20,
        &[
            StoredKind::EmwinText,
            StoredKind::EmwinGraphics,
            StoredKind::Other,
        ],
    ),
    (
        21,
        &[
            StoredKind::EmwinText,
            StoredKind::EmwinGraphics,
            StoredKind::Other,
        ],
    ),
    (
        22,
        &[
            StoredKind::EmwinText,
            StoredKind::EmwinGraphics,
            StoredKind::Other,
        ],
    ),
    // DCS data.
    (32, &[StoredKind::Dcs]),
];

/// The kinds that can be decoded without being stored (task 386): the text of the EMWIN
/// bulletins and the DCS messages, which feed the search database.
pub const DECODABLE: [StoredKind; 2] = [StoredKind::EmwinText, StoredKind::Dcs];

/// The kinds a reception stores, and what it does with an image that did not arrive whole. Satellite
/// images are always in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    bits: u8,
    /// Task 386: kinds that are decoded although they are not stored (a bit per [`StoredKind`]):
    /// their text goes to the search database and the raw file is dropped. Only the EMWIN text and
    /// the DCS can be decode-only ([`DECODABLE`]).
    decode_only: u8,
    /// Task 256: the least share of segments, in percent (1 to 100), an incomplete image must
    /// have for the reception to keep it; `None` keeps every incomplete image (the behaviour that
    /// is documented as difference D-07).
    incomplete_floor: Option<u8>,
}

impl Selection {
    /// Every kind: what the plugin stored before task 255.
    pub const EVERYTHING: Self = Self {
        bits: 0x7F,
        decode_only: 0,
        incomplete_floor: None,
    };
    /// Satellite images only (`storage.keepOnlyImages`, the default).
    pub const IMAGES_ONLY: Self = Self {
        bits: StoredKind::Images.bit(),
        decode_only: 0,
        incomplete_floor: None,
    };

    /// The images and `kinds`.
    #[must_use]
    pub fn of(kinds: impl IntoIterator<Item = StoredKind>) -> Self {
        let bits = kinds
            .into_iter()
            .fold(StoredKind::Images.bit(), |b, k| b | k.bit());
        Self {
            bits,
            decode_only: 0,
            incomplete_floor: None,
        }
    }

    /// This selection also decoding `kinds` that it does not store (task 386). Kinds outside
    /// [`DECODABLE`] and kinds already stored are ignored. The kinds stored, [`Self::keeps`],
    /// [`Self::keeps_type`] and [`Self::images_only`] do not change; the file classes and the
    /// virtual channels that can yield a decoded kind are no longer dropped, and the handler of the
    /// class receives the file.
    #[must_use]
    pub fn decoding(self, kinds: impl IntoIterator<Item = StoredKind>) -> Self {
        let decode_only = kinds
            .into_iter()
            .filter(|k| DECODABLE.contains(k))
            .fold(self.decode_only, |b, k| b | k.bit())
            & !self.bits;
        Self {
            decode_only,
            ..self
        }
    }

    /// Whether `kind` is decoded: stored, or decode-only.
    #[must_use]
    pub fn decodes(self, kind: StoredKind) -> bool {
        (self.bits | self.decode_only) & kind.bit() != 0
    }

    /// Whether `kind` is decoded without being stored.
    #[must_use]
    pub fn decodes_only(self, kind: StoredKind) -> bool {
        self.decode_only & kind.bit() != 0
    }

    /// This selection discarding the images that arrived with less than `floor` percent of their
    /// segments (task 256, `images.discardIncomplete` with `images.minimumCompletePercent`);
    /// `None` keeps every incomplete image. A value above 100 counts as 100, and 0 as 1: an image
    /// is never discarded for having more than the floor.
    #[must_use]
    pub fn discarding_incomplete_below(self, floor: Option<u8>) -> Self {
        Self {
            incomplete_floor: floor.map(|f| f.clamp(1, 100)),
            ..self
        }
    }

    /// The least share of segments an incomplete image must have to be kept, in percent; `None`
    /// when incomplete images are kept whatever they have.
    #[must_use]
    pub fn incomplete_floor(self) -> Option<u8> {
        self.incomplete_floor
    }

    /// Whether `kind` is stored.
    #[must_use]
    pub fn keeps(self, kind: StoredKind) -> bool {
        self.bits & kind.bit() != 0
    }

    /// Whether a product of type `product_type` is stored: a type without a kind never is while a
    /// kind is dropped (it is stored only when everything is).
    #[must_use]
    pub fn keeps_type(self, product_type: &str) -> bool {
        kind_of_product_type(product_type)
            .map_or(self.bits == Self::EVERYTHING.bits, |k| self.keeps(k))
    }

    /// Whether only the images are stored.
    #[must_use]
    pub fn images_only(self) -> bool {
        self.bits == Self::IMAGES_ONLY.bits
    }

    fn decodes_any(self, kinds: &[StoredKind]) -> bool {
        kinds.iter().any(|&k| self.decodes(k))
    }

    /// Whether a file of class `class` can yield a stored product (a class that is only decoded
    /// does not: its raw file is not stored).
    #[must_use]
    pub fn stores_class(self, class: ProductKind) -> bool {
        FILE_CLASSES
            .iter()
            .find(|(c, _)| *c == class)
            .is_none_or(|(_, kinds)| kinds.iter().any(|&k| self.keeps(k)))
    }

    /// Whether a file of class `class` can yield a kept product or a decoded kind (otherwise it is
    /// discarded once its headers are read). A class that is only decoded still reaches its
    /// handler, which stores nothing of it ([`Self::decodes_only`]).
    #[must_use]
    pub fn decodes_class(self, class: ProductKind) -> bool {
        FILE_CLASSES
            .iter()
            .find(|(c, _)| *c == class)
            .is_none_or(|(_, kinds)| self.decodes_any(kinds))
    }

    /// Whether the VCDUs of virtual channel `channel` are not reassembled at all: the channel is
    /// in [`CHANNELS`] and none of its kinds is kept or decoded.
    #[must_use]
    pub fn skips_channel(self, channel: u8) -> bool {
        CHANNELS
            .iter()
            .find(|(c, _)| *c == channel)
            .is_some_and(|(_, kinds)| !self.decodes_any(kinds))
    }

    /// The channels skipped, as a mask of 64 bits (bit `n` for channel `n`).
    #[must_use]
    pub fn skipped_channels(self) -> u64 {
        CHANNELS
            .iter()
            .filter(|(c, _)| self.skips_channel(*c))
            .fold(0, |mask, (c, _)| mask | (1_u64 << c))
    }
}

impl Default for Selection {
    /// Every kind: a factory built without a selection stores what it always stored.
    fn default() -> Self {
        Self::EVERYTHING
    }
}

/// Where the stages read the selection when a pipeline instance is built: the composition root
/// gives one that reads the configuration, so a change applies at the next instance start.
pub type SelectionSource = Arc<dyn Fn() -> Selection + Send + Sync>;

/// A source that always gives `selection`.
#[must_use]
pub fn fixed(selection: Selection) -> SelectionSource {
    Arc::new(move || selection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::OUTPUT_FORMATS;

    #[test]
    fn every_delivered_product_type_has_a_kind_and_an_unknown_one_is_not_an_image() {
        for format in OUTPUT_FORMATS {
            if format == crate::product::RECORD_KIND {
                assert_eq!(kind_of_product_type(format), None);
                continue;
            }
            assert!(kind_of_product_type(format).is_some(), "{format}");
        }
        assert_eq!(kind_of_product_type("image-something-new"), None);
        assert!(!Selection::IMAGES_ONLY.keeps_type("image-something-new"));
        assert!(!Selection::IMAGES_ONLY.keeps_type("emwin-new"));
        assert!(Selection::EVERYTHING.keeps_type("emwin-new"));
        let partial = Selection::of([StoredKind::EmwinText]);
        assert!(!partial.keeps_type("emwin-new"));
    }

    #[test]
    fn images_only_keeps_the_images_and_nothing_else() {
        let s = Selection::IMAGES_ONLY;
        assert!(s.images_only());
        for (t, k) in PRODUCT_TYPES {
            assert_eq!(s.keeps_type(t), k == StoredKind::Images, "{t}");
        }
        assert!(s.decodes_class(ProductKind::Image));
        for class in [
            ProductKind::Emwin,
            ProductKind::Text,
            ProductKind::Dcs,
            ProductKind::Other,
        ] {
            assert!(!s.decodes_class(class), "{class:?}");
        }
        for vc in [0, 20, 21, 22, 32] {
            assert!(s.skips_channel(vc), "{vc}");
        }
        // Image channels, the channels with images and charts, and unknown ones are never skipped.
        for vc in [1, 2, 7, 8, 9, 13, 14, 15, 16, 17, 24, 25, 30, 45, 60, 63] {
            assert!(!s.skips_channel(vc), "{vc}");
        }
        assert_eq!(
            s.skipped_channels(),
            1 | 1 << 20 | 1 << 21 | 1 << 22 | 1 << 32
        );
    }

    #[test]
    fn the_incomplete_floor_is_a_choice_apart_from_the_kinds() {
        assert_eq!(Selection::IMAGES_ONLY.incomplete_floor(), None);
        assert_eq!(Selection::default().incomplete_floor(), None);
        let s = Selection::IMAGES_ONLY.discarding_incomplete_below(Some(85));
        assert_eq!(s.incomplete_floor(), Some(85));
        // The kinds, the classes and the channels do not depend on it.
        assert!(s.images_only());
        assert!(!s.keeps_type("emwin-text"));
        assert!(s.keeps_type("image-abi"));
        assert_eq!(
            s.skipped_channels(),
            Selection::IMAGES_ONLY.skipped_channels()
        );
        let all = Selection::EVERYTHING.discarding_incomplete_below(Some(100));
        assert!(
            all.keeps_type("emwin-new"),
            "unknown types are kept with everything"
        );
        // A value outside 1 to 100 is brought inside; None turns it off again.
        assert_eq!(
            Selection::EVERYTHING
                .discarding_incomplete_below(Some(0))
                .incomplete_floor(),
            Some(1)
        );
        assert_eq!(
            Selection::EVERYTHING
                .discarding_incomplete_below(Some(250))
                .incomplete_floor(),
            Some(100)
        );
        assert_eq!(s.discarding_incomplete_below(None).incomplete_floor(), None);
    }

    #[test]
    fn everything_keeps_every_type_class_and_channel() {
        let s = Selection::EVERYTHING;
        assert_eq!(Selection::default(), s);
        assert_eq!(Selection::of(StoredKind::ALL), s);
        for (t, _) in PRODUCT_TYPES {
            assert!(s.keeps_type(t), "{t}");
        }
        for (class, _) in FILE_CLASSES {
            assert!(s.decodes_class(class));
        }
        assert_eq!(s.skipped_channels(), 0);
    }

    #[test]
    fn a_partial_choice_decodes_what_can_yield_a_kept_kind() {
        // EMWIN graphics only: EMWIN files are decoded (the handler keeps the graphics), the EMWIN
        // channels are reassembled, text and DCS are not.
        let s = Selection::of([StoredKind::EmwinGraphics]);
        assert!(!s.images_only());
        assert!(s.decodes_class(ProductKind::Emwin));
        assert!(!s.decodes_class(ProductKind::Text));
        assert!(!s.decodes_class(ProductKind::Dcs));
        assert!(!s.skips_channel(20) && !s.skips_channel(21) && !s.skips_channel(22));
        assert!(s.skips_channel(0) && s.skips_channel(32));
        assert!(s.keeps_type("emwin-graphic"));
        assert!(!s.keeps_type("emwin-text"));
        assert!(!s.keeps_type("lrit-image"));
        // The original image files alone skip every non-image channel.
        let originals = Selection::of([StoredKind::OriginalImages]);
        assert!(originals.keeps_type("lrit-image"));
        assert_eq!(
            originals.skipped_channels(),
            Selection::IMAGES_ONLY.skipped_channels()
        );
        // Other files keep the EMWIN class (its unknown kinds) and the unknown class.
        let other = Selection::of([StoredKind::Other]);
        assert!(other.decodes_class(ProductKind::Emwin) && other.decodes_class(ProductKind::Other));
        assert!(!other.skips_channel(20));
    }

    #[test]
    fn decode_only_kinds_change_what_is_decoded_and_never_what_is_stored() {
        let plain = Selection::IMAGES_ONLY;
        let s = plain.decoding([StoredKind::EmwinText, StoredKind::Dcs]);
        // What is stored is untouched.
        assert!(s.images_only());
        for (t, k) in PRODUCT_TYPES {
            assert_eq!(s.keeps_type(t), k == StoredKind::Images, "{t}");
        }
        assert!(!s.keeps(StoredKind::Dcs) && !s.keeps(StoredKind::EmwinText));
        assert!(s.decodes(StoredKind::Dcs) && s.decodes_only(StoredKind::Dcs));
        assert!(s.decodes(StoredKind::Images) && !s.decodes_only(StoredKind::Images));
        // The EMWIN and DCS classes and channels are no longer dropped; the others still are.
        assert!(s.decodes_class(ProductKind::Emwin) && s.decodes_class(ProductKind::Dcs));
        assert!(!s.stores_class(ProductKind::Emwin) && !s.stores_class(ProductKind::Dcs));
        assert!(s.stores_class(ProductKind::Image));
        assert!(!s.decodes_class(ProductKind::Text) && !s.decodes_class(ProductKind::Other));
        for vc in [20, 21, 22, 32] {
            assert!(!s.skips_channel(vc), "{vc}");
        }
        assert!(s.skips_channel(0));
        assert_eq!(s.skipped_channels(), 1);
        // Without decode-only kinds the selection equals the plain one.
        assert_eq!(plain.decoding([]), plain);
        // Kinds that are not decodable, or are already stored, are ignored.
        assert_eq!(
            plain.decoding([StoredKind::TextMessages, StoredKind::Other]),
            plain
        );
        let stored = Selection::of([StoredKind::Dcs]).decoding([StoredKind::Dcs]);
        assert!(stored.keeps(StoredKind::Dcs) && !stored.decodes_only(StoredKind::Dcs));
        assert!(stored.stores_class(ProductKind::Dcs));
        // Everything keeps its meaning.
        assert_eq!(
            Selection::EVERYTHING.decoding([StoredKind::Dcs]),
            Selection::EVERYTHING
        );
    }

    #[test]
    fn the_images_cannot_be_removed() {
        assert!(Selection::of([]).keeps(StoredKind::Images));
        assert_eq!(Selection::of([]), Selection::IMAGES_ONLY);
    }

    #[test]
    fn kind_names_are_stable() {
        let names: Vec<_> = StoredKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "images",
                "original-images",
                "emwin-text",
                "emwin-graphics",
                "text-messages",
                "dcs",
                "other"
            ]
        );
    }
}
