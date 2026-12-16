use super::*;
use st_ocr::OcrLine;

const WIDTH: u32 = 384;
const HEIGHT: u32 = 80;
const FIRST: &str = "夜が明ける前に、橋の向こうで待っていて。";
const SECOND: &str = "合図が聞こえたら先に進もう。";
const PAUSED: &str = "這一扇門只能從另一側打開。";

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn prefix(text: &str, chars: usize) -> &str {
    &text[..text
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(byte, _)| byte)]
}

fn fixture(text: &str, background: u8, alpha: u8, portrait_on: bool) -> Vec<u8> {
    const MARGIN: u32 = 32;
    let desktop_width = WIDTH + 2 * MARGIN;
    let mut desktop = Vec::with_capacity((desktop_width * HEIGHT * 4) as usize);
    for y in 0..HEIGHT {
        for x in 0..desktop_width {
            let portrait = x < MARGIN && (10..65).contains(&y);
            let value = if portrait && portrait_on {
                245
            } else {
                background + ((x / 13 + y / 11) % 3) as u8
            };
            desktop.extend_from_slice(&[value, value, value, 255]);
        }
    }
    for (index, letter) in text.chars().enumerate() {
        let left = MARGIN as usize + 16 + index * 14;
        let pattern = (letter as u32).wrapping_mul(0x9e3779b9);
        for dy in 0..23 {
            for dx in 0..11 {
                let row = (dy / 4) * 3;
                let bit = (pattern >> (row + dx / 4)) & 1;
                if bit != 0 || dx < 2 {
                    let offset = ((23 + dy) * desktop_width as usize + left + dx) * 4;
                    let base = u16::from(desktop[offset]);
                    let intensity =
                        ((base * (255 - u16::from(alpha)) + 255 * u16::from(alpha)) / 255) as u8;
                    desktop[offset..offset + 3].fill(intensity);
                }
            }
        }
    }
    let x = MARGIN as usize * 4;
    desktop
        .chunks_exact(desktop_width as usize * 4)
        .flat_map(|row| row[x..x + WIDTH as usize * 4].iter().copied())
        .collect()
}

fn line(text: &str) -> [OcrLine; 1] {
    [OcrLine {
        text: text.to_owned(),
        x: 16.0,
        y: 23.0,
        width: text.chars().count() as f32 * 14.0,
        height: 23.0,
        score: None,
    }]
}

fn ocr(text: &str, lines: &[OcrLine]) -> OcrOutput {
    OcrOutput {
        text: text.to_owned(),
        lines: lines.to_vec(),
        language: None,
        elapsed: Duration::ZERO,
    }
}

fn recognize(
    detector: &mut Detector,
    at: Duration,
    text: &str,
    lines: &[OcrLine],
) -> Option<TextChange> {
    detector
        .recognized(at, ocr(text, lines), false, Duration::ZERO)
        .map(|(change, _)| change)
}

#[test]
fn a_typo_or_punctuation_jitter_does_not_replace_the_subtitle() {
    let mut detector = Detector::new(Thresholds::default());
    let subtitle = "夜が明ける前に、橋の向こうで待っていて。";
    assert!(recognize(&mut detector, ms(0), subtitle, &line(subtitle)).is_some());
    for text in [
        "夜が明ける前に，橋の向こうで待っていて！",
        "夜が明ける前に、橋の向こうで待っていで。",
    ] {
        assert_eq!(
            recognize(&mut detector, ms(500), text, &line(text)),
            None,
            "{text}"
        );
    }
}

fn moving_background(text: &str, phase: u8) -> Vec<u8> {
    let mut image = fixture(text, 34, 255, false);
    for row in image
        .as_chunks_mut::<{ WIDTH as usize * 4 }>()
        .0
        .iter_mut()
        .skip(69)
    {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let value = if (x / 4 + usize::from(phase)) % 2 == 0 {
                32
            } else {
                245
            };
            pixel[..3].fill(value);
        }
    }
    image
}

#[test]
fn outside_motion_does_not_delay_the_next_subtitle() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let build = |text, phase| {
        Features::from_bgra(WIDTH, HEIGHT, &moving_background(text, phase), thresholds)
    };
    let luma = detector.observe(ms(0), build(FIRST, 0));
    detector.submitted(ms(0), luma, ReadCause::Settled);
    recognize(&mut detector, ms(0), FIRST, &line(FIRST));
    for at in (125..=875).step_by(125) {
        let text = if at < 500 { FIRST } else { SECOND };
        let luma = detector.observe(ms(at), build(text, (at / 125 % 2) as u8));
        let cause = detector.ready(ms(at), &luma);
        assert_eq!(cause, (at == 500).then_some(ReadCause::Settled), "{at} ms");
        if let Some(cause) = cause {
            detector.submitted(ms(at), luma, cause);
            let (change, output) = detector
                .recognized(ms(at), ocr(text, &line(text)), false, Duration::ZERO)
                .unwrap();
            assert_eq!((change, output.text), utterance(2, 0, SECOND));
        }
    }
}

#[test]
fn twelve_seconds_of_outside_motion_only_reads_once_per_second() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let mut reads = Vec::new();
    let mut pending = None;
    for at in (0..=12_125).step_by(125) {
        let pixels = moving_background(FIRST, (at / 125 % 2) as u8);
        let luma = detector.observe(
            ms(at),
            Features::from_bgra(WIDTH, HEIGHT, &pixels, thresholds),
        );
        if let Some((sample_time, stamp)) = pending.take() {
            assert!(detector.accepts(stamp), "outside movement during OCR");
            assert!(
                detector
                    .recognized(sample_time, ocr(FIRST, &line(FIRST)), false, Duration::ZERO)
                    .is_none()
            );
        }
        if at == 0 {
            detector.submitted(ms(at), luma, ReadCause::Settled);
            assert!(recognize(&mut detector, ms(at), FIRST, &line(FIRST)).is_some());
        } else if let Some(cause) = detector.ready(ms(at), &luma) {
            assert_eq!(cause, ReadCause::Probe);
            reads.push(at);
            let stamp = detector.submitted(ms(at), luma, cause);
            pending = Some((ms(at), stamp));
        }
    }
    assert_eq!(
        reads,
        (1..=12).map(|second| second * 1000).collect::<Vec<_>>()
    );
}

#[test]
fn a_probe_can_find_a_new_subtitle_outside_the_old_band() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let build =
        |phase| Features::from_bgra(WIDTH, HEIGHT, &moving_background(FIRST, phase), thresholds);
    let luma = detector.observe(ms(0), build(0));
    detector.submitted(ms(0), luma, ReadCause::Settled);
    recognize(&mut detector, ms(0), FIRST, &line(FIRST));

    let [mut moved] = line(SECOND);
    moved.y = 72.0;
    let luma = detector.observe(ms(125), build(1));
    assert_eq!(detector.ready(ms(999), &luma), None);
    let cause = detector.ready(ms(1000), &luma).unwrap();
    assert_eq!(cause, ReadCause::Probe);
    detector.submitted(ms(1000), luma, cause);
    let (change, output) = detector
        .recognized(ms(1000), ocr(SECOND, &[moved]), false, Duration::ZERO)
        .unwrap();
    assert_eq!((change, output.text), utterance(2, 0, SECOND));
}

#[test]
fn low_confidence_lines_are_removed_before_comparison_and_delivery() {
    let mut detector = Detector::new(Thresholds::default());
    let [mut noise] = line("guess");
    noise.y = 3.0;
    noise.score = Some(0.59);
    let [subtitle] = line(FIRST);
    let noisy = ocr("guess\nignored", &[noise.clone(), subtitle.clone()]);
    let (change, output) = detector
        .recognized(ms(0), noisy.clone(), false, Duration::ZERO)
        .unwrap();
    assert_eq!((change, output.text), utterance(1, 0, FIRST));
    assert_eq!(output.lines, vec![subtitle]);
    assert_eq!(recognize(&mut detector, ms(500), FIRST, &line(FIRST)), None);
    assert!(
        detector
            .recognized(ms(1000), noisy, false, Duration::ZERO)
            .is_none()
    );

    let [mut borderline] = line(SECOND);
    borderline.score = Some(0.60);
    let (_, output) = detector
        .recognized(
            ms(1500),
            ocr("guess\nwrong order", &[noise.clone(), borderline.clone()]),
            false,
            Duration::ZERO,
        )
        .unwrap();
    assert_eq!(output.text, SECOND);
    assert_eq!(output.lines, vec![borderline]);

    assert_eq!(
        recognize(&mut detector, ms(2000), "guess", &[noise.clone()]),
        None
    );
    assert_eq!(
        recognize(&mut detector, ms(2250), "guess", &[noise]),
        Some(TextChange::Cleared { seq: 2 })
    );
}

#[test]
fn typewriter_prefix_tolerates_a_typo_and_then_keeps_the_displayed_key() {
    let mut detector = Detector::new(Thresholds::default());
    for (at, text, revision) in [
        (0, "橋の向こう", 0),
        (500, "穚の向こうで待って", 1),
        (1000, "橋の向こうで待っていて。", 2),
    ] {
        assert_eq!(
            recognize(&mut detector, ms(at), text, &line(text)),
            Some(TextChange::Utterance { seq: 1, revision }),
        );
    }
    let close = "穚の向こうで待っていで。";
    assert_eq!(
        recognize(&mut detector, ms(1500), close, &line(close)),
        None
    );
    let drifted = "穚の向こラで待っていで。";
    assert_eq!(
        recognize(&mut detector, ms(2000), drifted, &line(drifted)),
        Some(TextChange::Utterance {
            seq: 2,
            revision: 0
        }),
    );
}

#[test]
fn a_window_read_does_not_need_a_second_identical_ocr_result() {
    let mut detector = Detector::new(Thresholds::default());
    let (change, result) = detector
        .recognized(ms(375), ocr(SECOND, &line(SECOND)), false, Duration::ZERO)
        .unwrap();
    assert_eq!((change, result.text), utterance(1, 0, SECOND));
}

#[test]
fn motion_confirmation_restarts_when_the_reading_changes() {
    let mut detector = Detector::new(Thresholds::default());
    let waiting = ms(125);
    let first = "この先の橋は壊れているらしい一";
    assert!(
        detector
            .recognized(ms(375), ocr(first, &line(first)), false, waiting)
            .is_none()
    );
    assert!(
        detector
            .recognized(ms(500), ocr(SECOND, &line(SECOND)), false, waiting)
            .is_none()
    );
    let (event, output) = detector
        .recognized(ms(625), ocr(SECOND, &line(SECOND)), false, waiting)
        .unwrap();
    assert_eq!((event, output.text), utterance(1, 0, SECOND));
}

#[test]
fn an_unsettled_gain_can_reach_the_typing_wait_limit() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let mut features =
        Features::from_bgra(WIDTH, HEIGHT, &fixture(FIRST, 34, 255, false), thresholds);
    features.mostly_stable = false;
    detector.observe(ms(375), features);
    let mut more = Features::from_bgra(WIDTH, HEIGHT, &fixture(SECOND, 34, 255, false), thresholds);
    more.mostly_stable = false;
    let luma = detector.observe(ms(500), more);
    assert_eq!(
        detector.ready(ms(375) + thresholds.max_wait - ms(1), &luma),
        None
    );
    assert_eq!(
        detector.ready(ms(375) + thresholds.max_wait, &luma),
        Some(ReadCause::MaxWait)
    );
}

fn trace(
    end: u64,
    scene: impl Fn(u64) -> (&'static str, u8, u8, bool),
) -> (Vec<(TextChange, String)>, usize) {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let mut history = crate::stability::History::new();
    let mut events = Vec::new();
    let mut reads = 0;
    for at in (0..end).step_by(125) {
        let (text, background, alpha, portrait_on) = scene(at);
        let pixels = fixture(text, background, alpha, portrait_on);
        use st_ocr::BgraImage;
        use std::sync::Arc;
        history.push(
            ms(at),
            Arc::new(BgraImage {
                width: WIDTH,
                height: HEIGHT,
                data: pixels,
            }),
            thresholds.settle,
        );
        if !history.ready(thresholds.settle, thresholds.active_interval) {
            continue;
        }
        let features = Features::stable(WIDTH, HEIGHT, &history.view(), thresholds);
        let luma = detector.observe(ms(at), features);
        if let Some(cause) = detector.ready(ms(at), &luma) {
            reads += 1;
            let read = if alpha < 90 { "" } else { text };
            detector.submitted(ms(at), luma, cause);
            if let Some((event, output)) =
                detector.recognized(ms(at), ocr(read, &line(read)), false, Duration::ZERO)
            {
                events.push((event, output.text));
            }
        }
    }
    (events, reads)
}

fn utterance(seq: u64, revision: u32, text: &str) -> (TextChange, String) {
    (TextChange::Utterance { seq, revision }, text.to_owned())
}

fn cleared(seq: u64) -> (TextChange, String) {
    (TextChange::Cleared { seq }, String::new())
}

#[test]
fn typing_cut_fades_flicker_and_reappearance_match_the_script() {
    let (events, _) = trace(11_000, |at| {
        let (text, alpha) = match at {
            0..600 => ("", 0),
            600..2900 => (prefix(FIRST, 1 + ((at - 600) / 55) as usize), 255),
            2900..4650 => (SECOND, 255),
            4650..5200 => (SECOND, (255 * (5200 - at) / 550) as u8),
            5200..5700 => ("", 0),
            5700..6725 => ("開ける", (255 * (at - 5700) / 450).min(255) as u8),
            6725..7800 => ("開けない", 255),
            7800..9150 => ("", 0),
            _ => ("開ける", 255),
        };
        let brightness = if (2900..5200).contains(&at) && at / 100 % 2 == 1 {
            58
        } else {
            34
        };
        (text, brightness, alpha, at / 125 % 2 == 1)
    });
    assert_eq!(
        events,
        [
            utterance(1, 0, FIRST),
            utterance(2, 0, SECOND),
            cleared(2),
            utterance(3, 0, "開ける"),
            utterance(4, 0, "開けない"),
            cleared(4),
            utterance(5, 0, "開ける"),
        ]
    );
}

#[test]
fn a_long_typing_pause_produces_one_partial_then_a_revision() {
    let (events, _) = trace(4500, |at| {
        let text = match at {
            0..500 => "",
            500..1325 => prefix(PAUSED, 4),
            _ => prefix(PAUSED, 5 + ((at - 1325) / 85) as usize),
        };
        (text, 34, 255, false)
    });
    assert_eq!(
        events,
        [utterance(1, 0, prefix(PAUSED, 4)), utterance(1, 1, PAUSED)]
    );
}

#[test]
fn flicker_outside_the_crop_and_uniform_brightness_do_not_repeat_ocr() {
    let (events, reads) = trace(5500, |at| {
        let brightness = if at / 500 % 2 == 1 { 62 } else { 34 };
        ("背景不影響同一句", brightness, 255, at / 125 % 2 == 1)
    });
    assert_eq!(events, [utterance(1, 0, "背景不影響同一句")]);
    assert_eq!(reads, 1);
}

#[test]
fn repeated_text_after_confirmed_blank_starts_a_new_event() {
    let (events, _) = trace(6200, |at| {
        let text = if (1900..4000).contains(&at) {
            ""
        } else {
            "再見。"
        };
        (text, 34, 255, false)
    });
    assert_eq!(
        events,
        [
            utterance(1, 0, "再見。"),
            cleared(1),
            utterance(2, 0, "再見。")
        ]
    );
}

#[test]
fn normalizes_ocr_text_without_geometry_and_keeps_meaningful_changes() {
    let mut detector = Detector::new(Thresholds::default());
    assert_eq!(
        recognize(&mut detector, ms(0), "Cafe\u{301}\t　 9。", &[]),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 0
        }),
    );
    assert_eq!(recognize(&mut detector, ms(500), " Café\n9。  ", &[]), None);
    assert_eq!(
        recognize(&mut detector, ms(1000), "Café 8。", &[]),
        Some(TextChange::Utterance {
            seq: 2,
            revision: 0
        }),
    );
    assert_eq!(recognize(&mut detector, ms(1500), "ＣＡＦé 8!", &[]), None);
}

#[test]
fn empty_confirmation_needs_two_reads_over_the_interval() {
    let mut detector = Detector::new(Thresholds::default());
    recognize(&mut detector, ms(0), "保留", &[]);
    assert_eq!(recognize(&mut detector, ms(500), "", &[]), None);
    assert_eq!(recognize(&mut detector, ms(749), "", &[]), None);
    assert_eq!(recognize(&mut detector, ms(750), "保留", &[]), None);
    assert_eq!(recognize(&mut detector, ms(1000), "", &[]), None);
    assert_eq!(
        recognize(&mut detector, ms(1250), "", &[]),
        Some(TextChange::Cleared { seq: 1 }),
    );
    assert_eq!(recognize(&mut detector, ms(1500), "", &[]), None);
}

#[test]
fn a_stable_image_result_survives_later_samples_but_not_a_capture_reset() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let frame =
        |text| Features::from_bgra(WIDTH, HEIGHT, &fixture(text, 34, 255, false), thresholds);
    let luma = detector.observe(ms(375), frame(FIRST));
    let stamp = detector.submitted(ms(375), luma, ReadCause::Settled);
    detector.observe(ms(500), frame(SECOND));
    assert!(detector.accepts(stamp));
    detector.reset_visual();
    assert!(!detector.accepts(stamp));
}

#[test]
fn weak_changes_get_a_bounded_fallback_read() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let build =
        |text| Features::from_bgra(WIDTH, HEIGHT, &fixture(text, 34, 170, false), thresholds);
    let luma = detector.observe(ms(0), build(""));
    detector.submitted(ms(375), luma, ReadCause::Settled);
    let dim_text = detector.observe(ms(500), build("暗色字"));
    assert_eq!(detector.ready(ms(2374), &dim_text), None);
    assert_eq!(
        detector.ready(ms(2375), &dim_text),
        Some(ReadCause::Settled)
    );
}

#[test]
fn split_partial_uses_the_left_edge_even_when_the_right_fragment_is_higher() {
    let mut detector = Detector::new(Thresholds::default());
    let partial = "待って、何か聞";
    let complete = "待って、何か聞こえませんか ?";
    let [left] = line("待って、");
    let [mut right] = line("何か聞");
    right.x += 54.0;
    right.y -= 0.5;
    let [mut blank] = line("\u{3000}");
    blank.x = -120.0;
    blank.y = -120.0;
    assert_eq!(
        recognize(&mut detector, ms(0), partial, &[right, blank, left]),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 0
        })
    );
    assert_eq!(
        recognize(&mut detector, ms(2500), complete, &line(complete)),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 1
        })
    );
}

#[test]
fn a_short_partial_with_a_taller_box_is_still_completed_in_place() {
    // 實機量到的框（Windows OCR、Meiryo 22pt）：半句 (38, 23, 261×44)，補完後 (36, 48, 513×33)。
    let mut detector = Detector::new(Thresholds::default());
    let partial = "待って、何か聞";
    let complete = "待って、何か聞こえませんか ?";
    let boxed = |text: &str, x, y, width, height| OcrLine {
        text: text.to_owned(),
        x,
        y,
        width,
        height,
        score: None,
    };
    assert_eq!(
        recognize(
            &mut detector,
            ms(0),
            partial,
            &[boxed(partial, 38.0, 23.0, 261.0, 44.0)]
        ),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 0
        })
    );
    assert_eq!(
        recognize(
            &mut detector,
            ms(3000),
            complete,
            &[boxed(complete, 36.0, 48.0, 513.0, 33.0)]
        ),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 1
        })
    );
}

#[test]
fn moved_prefix_is_a_new_sentence() {
    for (dx, dy) in [(0.0, 32.0), (80.0, 0.0)] {
        let mut detector = Detector::new(Thresholds::default());
        recognize(&mut detector, ms(0), "開門", &line("開門"));
        let [mut moved] = line("開門了");
        moved.x += dx;
        moved.y += dy;
        assert_eq!(
            recognize(&mut detector, ms(500), "開門了", &[moved]),
            Some(TextChange::Utterance {
                seq: 2,
                revision: 0
            })
        );
    }
}

#[test]
fn taller_text_allows_more_anchor_drift_but_moving_a_line_still_starts_a_new_sentence() {
    let mut detector = Detector::new(Thresholds::default());
    let [mut first] = line("開門");
    first.height = 48.0;
    let mut extended = first.clone();
    extended.text = "開門了".into();
    extended.x += 20.0;
    let mut moved = extended.clone();
    moved.text = "開門了嗎".into();
    moved.y += 48.0;
    recognize(
        &mut detector,
        ms(0),
        &first.text,
        std::slice::from_ref(&first),
    );
    assert_eq!(
        recognize(
            &mut detector,
            ms(500),
            &extended.text,
            std::slice::from_ref(&extended)
        ),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 1
        })
    );
    assert_eq!(
        recognize(
            &mut detector,
            ms(1000),
            &moved.text,
            std::slice::from_ref(&moved)
        ),
        Some(TextChange::Utterance {
            seq: 2,
            revision: 0
        })
    );
}
