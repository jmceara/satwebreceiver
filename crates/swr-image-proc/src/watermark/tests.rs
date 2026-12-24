// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::many_single_char_names, clippy::semicolon_if_nothing_returned)]

use super::*;

fn facts() -> Facts {
    Facts::new(
        [
            ("station", "Estação {time}"),
            ("satellite", "GOES-19"),
            ("time", "2026-12-23 18:00 UTC"),
        ]
        .map(|(a, b)| (a.to_owned(), b.to_owned())),
    )
}

fn profile() -> Profile {
    Profile {
        mode: Mode::Text,
        text: Text {
            content: "SAT".to_owned(),
            font: Font::SoraBold,
            size: 0.0,
            colour: [255, 255, 255],
            opacity: 1.0,
            align: Align::Center,
            wrap: true,
            outline: None,
        },
        shadow: None,
        logo: None,
        placement: Placement {
            x: 0.6,
            y: 0.8,
            width: 0.35,
            height: 0.15,
            anchor: Anchor { column: 2, row: 2 },
            margin: 0.0,
        },
        repeat: None,
    }
}

fn with_logo(mode: Mode, position: LogoPosition) -> (Profile, Logo) {
    let mut p = profile();
    p.mode = mode;
    p.logo = Some(LogoStyle {
        digest: "d".to_owned(),
        scale: 1.0,
        opacity: 1.0,
        position,
        spacing: 0.5,
    });
    // Pure red, opaque on the left half and transparent on the right one.
    let pixels = (0..20 * 20)
        .flat_map(|i| [255, 0, 0, if i % 20 < 10 { 255 } else { 0 }])
        .collect();
    (p, Logo::new(20, 20, pixels).unwrap())
}

fn gray(width: u32, height: u32, bits: u8, value: u16) -> Image {
    Image::new(
        width,
        height,
        bits,
        vec![value; width as usize * height as usize],
    )
    .unwrap()
}

/// The rectangle of the pixels that differ from `value` on any channel: left, top, right, bottom.
fn changed(image: &Image, value: u16) -> Option<(u32, u32, u32, u32)> {
    let (w, c) = (image.width() as usize, usize::from(image.channels()));
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for (i, pixel) in image.samples().chunks_exact(c).enumerate() {
        if pixel.iter().any(|&v| v != value) {
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            let (l, t, r, b) = found.unwrap_or((x, y, x, y));
            found = Some((l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)));
        }
    }
    found
}

fn marked(p: &Profile, logo: Option<&Logo>, image: Image) -> Image {
    Overlay::render(p, &facts(), logo, image.width(), image.height())
        .unwrap()
        .mark(image)
        .unwrap()
}

#[test]
fn the_mark_goes_to_each_corner_and_the_centre_of_the_image() {
    for (column, row) in [(0, 0), (2, 0), (0, 2), (2, 2), (1, 1)] {
        let mut p = profile();
        p.placement = Placement {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            anchor: Anchor { column, row },
            margin: 0.05,
        };
        p.text.size = 0.1;
        let out = marked(&p, None, gray(400, 300, 8, 0));
        let (l, t, r, b) = changed(&out, 0).unwrap();
        // Never in the margin (15 pixels), and against it in the direction of the anchor; the letters
        // are inside the line box, so up to a line of slack is allowed.
        assert!(
            l >= 15 && t >= 15 && r <= 385 && b <= 285,
            "{l} {t} {r} {b}"
        );
        match column {
            0 => assert!(l < 25),
            1 => assert!(l.abs_diff(400 - r) < 8),
            _ => assert!(r > 375),
        }
        match row {
            0 => assert!(t < 35),
            1 => assert!(t.abs_diff(300 - b) < 16),
            _ => assert!(b > 265),
        }
    }
}

#[test]
fn the_same_profile_gives_the_same_place_at_any_resolution() {
    let mut p = profile();
    p.shadow = Some(Shadow {
        offset_x: 0.05,
        offset_y: 0.05,
        blur: 0.1,
        colour: [0, 0, 0],
        opacity: 0.5,
    });
    let small = Overlay::render(&p, &facts(), None, 400, 300)
        .unwrap()
        .bounds();
    let large = Overlay::render(&p, &facts(), None, 1600, 1200)
        .unwrap()
        .bounds();
    for (a, b) in [
        (small.0, large.0),
        (small.1, large.1),
        (small.2, large.2),
        (small.3, large.3),
    ] {
        assert!((a * 4).abs_diff(b) <= 5, "{small:?} {large:?}");
    }
    // Text of a given size, in fractions of the height.
    p.text.size = 0.05;
    let small = Overlay::render(&p, &facts(), None, 400, 300)
        .unwrap()
        .bounds();
    let large = Overlay::render(&p, &facts(), None, 1600, 1200)
        .unwrap()
        .bounds();
    assert!((small.3 * 4).abs_diff(large.3) <= 5);
}

#[test]
fn opacity_scales_the_ink_and_a_transparent_mark_is_refused() {
    let peak = |opacity: f64| {
        let mut p = profile();
        p.text.opacity = opacity;
        let out = marked(&p, None, gray(400, 300, 8, 0));
        *out.samples().iter().max().unwrap()
    };
    assert_eq!(peak(1.0), 255);
    assert!((127..=128).contains(&peak(0.5)));
    let mut p = profile();
    p.text.opacity = 0.0;
    assert_eq!(
        Overlay::render(&p, &facts(), None, 400, 300),
        Err(WatermarkError::NothingToDraw)
    );
    // A text whose only field has no value for this image is an empty mark too.
    p = profile();
    p.text.content = "{channel}".to_owned();
    assert_eq!(
        Overlay::render(&p, &facts(), None, 400, 300),
        Err(WatermarkError::NothingToDraw)
    );
}

#[test]
fn the_outline_and_the_shadow_draw_around_the_letters() {
    // White letters on a mid gray: only an outline or a shadow makes a pixel darker.
    let darker = |p: &Profile| {
        let out = marked(p, None, gray(400, 300, 8, 128));
        out.samples().iter().filter(|&&v| v < 128).count()
    };
    let mut p = profile();
    p.text.size = 0.1;
    assert_eq!(darker(&p), 0);
    p.text.outline = Some(Outline {
        width: 0.05,
        colour: [0, 0, 0],
    });
    let outlined = darker(&p);
    assert!(outlined > 100);
    p.text.outline = Some(Outline {
        width: 0.1,
        colour: [0, 0, 0],
    });
    assert!(darker(&p) > outlined);
    p.text.outline = None;
    let mut shadow = Shadow {
        offset_x: 0.1,
        offset_y: 0.1,
        blur: 0.0,
        colour: [0, 0, 0],
        opacity: 1.0,
    };
    p.shadow = Some(shadow);
    let hard = darker(&p);
    assert!(hard > 100);
    // A blur spreads the shadow over more pixels.
    shadow.blur = 0.3;
    p.shadow = Some(shadow);
    assert!(darker(&p) > hard);
}

#[test]
fn a_logo_keeps_its_alpha_and_its_colour() {
    let (p, logo) = with_logo(Mode::Logo, LogoPosition::Left);
    let out = marked(&p, Some(&logo), gray(400, 300, 8, 100));
    // A mark with colour makes a colour image of a gray one.
    assert_eq!((out.channels(), out.bits()), (3, 8));
    let (l, t, r, b) = changed(&out, 100).unwrap();
    // 45 pixels high (the rectangle); the transparent half is not drawn.
    assert!(
        (b - t).abs_diff(45) <= 1 && (r - l).abs_diff(23) <= 1,
        "{l} {t} {r} {b}"
    );
    let at = |x: u32, y: u32| {
        let i = (y as usize * 400 + x as usize) * 3;
        out.samples()[i..i + 3].to_vec()
    };
    assert_eq!(at(l + 5, t + 20), [255, 0, 0]);
    assert_eq!(at(r + 8, t + 20), [100, 100, 100]);
    // Without its logo the profile draws nothing.
    assert_eq!(
        Overlay::render(&p, &facts(), None, 400, 300),
        Err(WatermarkError::LogoMissing)
    );
}

#[test]
fn the_logo_is_on_the_side_of_the_text_the_profile_says() {
    for position in [
        LogoPosition::Left,
        LogoPosition::Right,
        LogoPosition::Above,
        LogoPosition::Below,
    ] {
        let (p, logo) = with_logo(Mode::TextAndLogo, position);
        let out = marked(&p, Some(&logo), gray(400, 300, 8, 0));
        let (mut red, mut white) = ((0.0, 0.0, 0.0), (0.0, 0.0, 0.0));
        for (i, pixel) in out.samples().as_chunks::<3>().0.iter().enumerate() {
            let (x, y) = ((i % 400) as f64, (i / 400) as f64);
            let sum = match pixel {
                [255, 0, 0] => &mut red,
                [255, 255, 255] => &mut white,
                _ => continue,
            };
            *sum = (sum.0 + x, sum.1 + y, sum.2 + 1.0);
        }
        assert!(red.2 > 50.0 && white.2 > 50.0);
        let (dx, dy) = (
            red.0 / red.2 - white.0 / white.2,
            red.1 / red.2 - white.1 / white.2,
        );
        assert!(
            match position {
                LogoPosition::Left => dx < -10.0,
                LogoPosition::Right => dx > 10.0,
                LogoPosition::Above => dy < -10.0,
                LogoPosition::Below => dy > 10.0,
            },
            "{position:?} {dx} {dy}"
        );
    }
}

#[test]
fn a_mark_larger_than_its_place_is_reduced_and_stays_in_the_image() {
    let mut p = profile();
    p.text.size = 0.9;
    p.text.content = "A long text that cannot fit at this size {satellite}".to_owned();
    p.placement.x = 0.95;
    p.placement.y = 0.99;
    for (w, h) in [(400, 300), (300, 900), (31, 17)] {
        let (x, y, mw, mh) = Overlay::render(&p, &facts(), None, w, h).unwrap().bounds();
        assert!(mw > 0 && mh > 0 && x + mw <= w && y + mh <= h, "{w}x{h}");
        let limit = |fraction: f64, side: u32| (fraction * f64::from(side)).ceil() as u32 + 1;
        if w > 100 {
            assert!(mw <= limit(0.35, w) && mh <= limit(0.15, h));
        }
    }
    // An image of one pixel holds no ink: refused, not passed on without the mark.
    assert_eq!(
        Overlay::render(&p, &facts(), None, 1, 1),
        Err(WatermarkError::NothingToDraw)
    );
}

#[test]
fn every_kind_of_image_keeps_its_shape_and_its_other_pixels() {
    let p = profile();
    // 16-bit and 10-bit grays keep their depth and the ink is the full scale of it.
    for bits in [8_u8, 10, 16] {
        let out = marked(&p, None, gray(400, 300, bits, 40));
        assert_eq!((out.channels(), out.bits()), (1, bits));
        assert_eq!(*out.samples().iter().max().unwrap(), out.max_value());
        assert!(changed(&out, 40).unwrap().0 >= 240);
    }
    // Less than 8 bits cannot hold the edges of a letter: 8 bits.
    let out = marked(&p, None, gray(400, 300, 1, 1));
    assert_eq!((out.channels(), out.bits(), out.samples()[0]), (1, 8, 255));
    let colour = Image::new_color(400, 300, 3, vec![40; 400 * 300 * 3]).unwrap();
    assert_eq!(marked(&p, None, colour).channels(), 3);
    // Over a transparent image the mark is opaque and has its own colour.
    let clear = Image::new_color(400, 300, 4, vec![0; 400 * 300 * 4]).unwrap();
    let out = marked(&p, None, clear);
    assert_eq!(out.channels(), 4);
    assert!(out.samples().as_chunks::<4>().0.contains(&[255; 4]));
    assert!(
        out.samples()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|v| v[3] == 0 || v[0] >= 250)
    );
    // Another size is refused and nothing is written.
    let overlay = Overlay::render(&p, &facts(), None, 400, 300).unwrap();
    assert_eq!(
        overlay.mark(gray(300, 400, 8, 0)).unwrap_err(),
        WatermarkError::Size
    );
}

#[test]
fn a_repeated_mark_covers_the_image() {
    let mut p = profile();
    p.repeat = Some(0.05);
    let out = marked(&p, None, gray(400, 300, 8, 0));
    for (x0, y0) in [(0, 0), (200, 0), (0, 150), (200, 150)] {
        let ink = (y0..y0 + 150)
            .flat_map(|y| (x0..x0 + 200).map(move |x| y * 400 + x))
            .filter(|&i| out.samples()[i] > 0)
            .count();
        assert!(ink > 200, "quarter {x0},{y0}: {ink}");
    }
}

#[test]
fn a_mark_over_the_bound_of_the_layer_is_enlarged_while_it_is_drawn() {
    let mut p = profile();
    p.placement = Placement {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
        anchor: Anchor { column: 1, row: 1 },
        margin: 0.0,
    };
    let small = Overlay::render(&p, &facts(), None, 1200, 500).unwrap();
    let large = Overlay::render(&p, &facts(), None, 6000, 2500).unwrap();
    assert_eq!(small.zoom, 1);
    assert!(large.zoom > 1 && large.layer.len() <= MAX_LAYER_PIXELS);
    let place = |o: &Overlay, k: u32| {
        let (x, y, w, h) = o.bounds();
        [x / k, y / k, w / k, h / k]
    };
    for (a, b) in place(&small, 1).into_iter().zip(place(&large, 5)) {
        assert!(a.abs_diff(b) <= 3);
    }
    // The enlarged ink is the ink of the small one, 25 times.
    let ink = |o: &Overlay, w: usize, h: usize| {
        let mut samples = vec![0_u8; w * h];
        o.blend(&mut samples, 1, 255).unwrap();
        samples.iter().map(|&v| f64::from(v)).sum::<f64>()
    };
    let ratio = ink(&large, 6000, 2500) / ink(&small, 1200, 500);
    assert!((ratio - 25.0).abs() < 0.5, "{ratio}");
}

#[test]
fn the_text_takes_the_allowed_fields_and_nothing_else() {
    let lines = |text: &str| expand(text, &facts());
    // A value is never read as a template.
    assert_eq!(
        lines("{satellite}  {channel} {{x}}\n\n{station}").unwrap(),
        ["GOES-19 {x}", "Estação {time}"]
    );
    for field in FIELDS {
        assert!(expand(&format!("{{{field}}}"), &Facts::default()).is_ok());
        assert!(crate::CAPTION_FIELDS.contains(&field));
    }
    for bad in ["{latitude}", "{id}", "{recipe}", "{}"] {
        assert!(
            matches!(lines(bad), Err(TextError::UnknownField(_))),
            "{bad}"
        );
    }
    for bad in ["{time", "time}"] {
        assert_eq!(lines(bad), Err(TextError::Unbalanced));
    }
}

#[test]
fn the_canonical_text_changes_with_every_visible_parameter_only() {
    let (base, _) = with_logo(Mode::TextAndLogo, LogoPosition::Left);
    let mut all = vec![base.canonical("S")];
    let mut add = |change: &dyn Fn(&mut Profile)| {
        let mut p = base.clone();
        change(&mut p);
        all.push(p.canonical("S"));
    };
    add(&|p| p.mode = Mode::Text);
    add(&|p| p.mode = Mode::Logo);
    add(&|p| p.text.content = "SAT|".to_owned());
    add(&|p| p.text.font = Font::Sora);
    add(&|p| p.text.size = 0.01);
    add(&|p| p.text.colour = [255, 255, 254]);
    add(&|p| p.text.opacity = 0.99);
    add(&|p| p.text.align = Align::Left);
    add(&|p| p.text.wrap = false);
    let outline = Outline {
        width: 0.1,
        colour: [0; 3],
    };
    add(&|p| p.text.outline = Some(outline));
    add(&|p| {
        p.text.outline = Some(Outline {
            width: 0.2,
            ..outline
        })
    });
    add(&|p| {
        p.text.outline = Some(Outline {
            colour: [1; 3],
            ..outline
        })
    });
    let shadow = Shadow {
        offset_x: 0.1,
        offset_y: 0.1,
        blur: 0.1,
        colour: [0; 3],
        opacity: 0.5,
    };
    add(&|p| p.shadow = Some(shadow));
    add(&|p| {
        p.shadow = Some(Shadow {
            offset_x: 0.2,
            ..shadow
        })
    });
    add(&|p| {
        p.shadow = Some(Shadow {
            offset_y: 0.2,
            ..shadow
        })
    });
    add(&|p| {
        p.shadow = Some(Shadow {
            blur: 0.2,
            ..shadow
        })
    });
    add(&|p| {
        p.shadow = Some(Shadow {
            colour: [1; 3],
            ..shadow
        })
    });
    add(&|p| {
        p.shadow = Some(Shadow {
            opacity: 0.6,
            ..shadow
        })
    });
    add(&|p| p.logo.as_mut().unwrap().digest = "e".to_owned());
    add(&|p| p.logo.as_mut().unwrap().scale = 2.0);
    add(&|p| p.logo.as_mut().unwrap().opacity = 0.5);
    add(&|p| p.logo.as_mut().unwrap().position = LogoPosition::Below);
    add(&|p| p.logo.as_mut().unwrap().spacing = 0.6);
    add(&|p| p.placement.x = 0.1);
    add(&|p| p.placement.y = 0.1);
    add(&|p| p.placement.width = 0.1);
    add(&|p| p.placement.height = 0.1);
    add(&|p| p.placement.anchor.column = 0);
    add(&|p| p.placement.anchor.row = 0);
    add(&|p| p.placement.margin = 0.1);
    add(&|p| p.repeat = Some(0.1));
    let distinct: std::collections::BTreeSet<_> = all.iter().collect();
    assert_eq!(distinct.len(), all.len());

    // The station counts only when the text shows it, and a logo only when it is drawn.
    assert_eq!(base.canonical("S"), base.canonical("T"));
    let mut p = profile();
    p.text.content = "{station}".to_owned();
    assert_ne!(p.canonical("S"), p.canonical("T"));
    let without = p.canonical("S");
    p.logo = base.logo.clone();
    assert_eq!(p.canonical("S"), without);
}

#[test]
fn a_logo_over_the_bounds_or_of_another_shape_is_refused() {
    assert!(Logo::new(2, 2, vec![0; 16]).is_some());
    assert!(Logo::new(2, 2, vec![0; 12]).is_none());
    assert!(Logo::new(0, 2, Vec::new()).is_none());
    let side = MAX_LOGO_SIDE + 1;
    assert!(Logo::new(side, 1, vec![0; side as usize * 4]).is_none());
}

/// The rasterizer leaves traces of coverage beside a large letter: an outline that grew them was a
/// box around every letter.
#[test]
fn the_outline_of_a_large_letter_is_as_thin_as_that_of_a_small_one() {
    let mut p = profile();
    p.text.content = "GOES-19 26:0".to_owned();
    p.text.font = Font::JetBrainsMono;
    p.text.outline = Some(Outline {
        width: 0.05,
        colour: [255, 255, 255],
    });
    p.placement.x = 0.0;
    p.placement.width = 1.0;
    p.placement.height = 0.2;
    let covered = |w: u32, h: u32| {
        let out = marked(&p, None, gray(w, h, 8, 0));
        out.samples().iter().filter(|&&v| v > 127).count() as f64
    };
    let ratio = covered(3200, 2400) / covered(400, 300) / 64.0;
    assert!((0.93..1.07).contains(&ratio), "{ratio}");
}
