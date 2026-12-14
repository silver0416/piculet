use super::*;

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

fn trace(
    end: u64,
    scene: impl Fn(u64) -> (&'static str, u8, u8, bool),
) -> (Vec<(TextChange, String)>, usize) {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let mut deadline = Duration::ZERO;
    let mut events = Vec::new();
    let mut reads = 0;
    for at in (0..end).step_by(25) {
        if ms(at) < deadline {
            continue;
        }
        let (text, background, alpha, portrait_on) = scene(at);
        let pixels = fixture(text, background, alpha, portrait_on);
        let features = Features::from_bgra(WIDTH, HEIGHT, &pixels, thresholds);
        let luma = detector.observe(ms(at), features);
        if detector.ready(ms(at), &luma) {
            reads += 1;
            let read = if alpha < 90 { "" } else { text };
            detector.submitted(ms(at), luma);
            if let Some(event) = detector.recognized(ms(at), read, &line(read)) {
                events.push((event, read.to_owned()));
            }
        }
        deadline = ms(at) + detector.interval();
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
fn normalizes_nfc_and_whitespace_but_keeps_meaningful_changes() {
    let mut detector = Detector::new(Thresholds::default());
    assert_eq!(
        detector.recognized(ms(0), "Cafe\u{301}\t　 9。", &[]),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 0
        }),
    );
    assert_eq!(detector.recognized(ms(500), " Café\n9。  ", &[]), None);
    assert_eq!(
        detector.recognized(ms(1000), "Café 8。", &[]),
        Some(TextChange::Utterance {
            seq: 2,
            revision: 0
        }),
    );
    assert_eq!(
        detector.recognized(ms(1500), "Café 8!", &[]),
        Some(TextChange::Utterance {
            seq: 3,
            revision: 0
        }),
    );
}

#[test]
fn empty_confirmation_needs_two_reads_over_the_interval() {
    let mut detector = Detector::new(Thresholds::default());
    detector.recognized(ms(0), "保留", &[]);
    assert_eq!(detector.recognized(ms(500), "", &[]), None);
    assert_eq!(detector.recognized(ms(749), "", &[]), None);
    assert_eq!(detector.recognized(ms(750), "保留", &[]), None);
    assert_eq!(detector.recognized(ms(1000), "", &[]), None);
    assert_eq!(
        detector.recognized(ms(1250), "", &[]),
        Some(TextChange::Cleared { seq: 1 }),
    );
    assert_eq!(detector.recognized(ms(1500), "", &[]), None);
}

#[test]
fn moving_content_reaches_the_candidate_limit_and_invalidates_old_ocr() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let mut luma = Vec::new();
    for at in (0..=1750).step_by(125) {
        let text = if at / 125 % 2 == 1 { "移動" } else { "" };
        let image = fixture(text, 34, 255, false);
        luma = detector.observe(
            ms(at),
            Features::from_bgra(WIDTH, HEIGHT, &image, thresholds),
        );
        assert_eq!(detector.ready(ms(at), &luma), at == 1750);
    }
    let submitted = detector.submitted(ms(1750), luma);
    assert!(detector.accepts(submitted));
    let image = fixture("下一句", 34, 255, false);
    let luma = detector.observe(
        ms(1875),
        Features::from_bgra(WIDTH, HEIGHT, &image, thresholds),
    );
    assert!(!detector.accepts(submitted));
    assert!(!detector.ready(ms(1875), &luma));
    assert!(detector.ready(ms(2250), &luma));
    detector.reset_visual();
    assert!(!detector.accepts(submitted));
}

#[test]
fn weak_changes_get_a_bounded_fallback_read() {
    let thresholds = Thresholds::default();
    let mut detector = Detector::new(thresholds);
    let build =
        |text| Features::from_bgra(WIDTH, HEIGHT, &fixture(text, 34, 170, false), thresholds);
    let luma = detector.observe(ms(0), build(""));
    detector.submitted(ms(375), luma);
    let dim_text = detector.observe(ms(500), build("暗色字"));
    assert_eq!(detector.interval(), thresholds.idle_interval);
    assert!(!detector.ready(ms(2374), &dim_text));
    assert!(detector.ready(ms(2375), &dim_text));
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
        detector.recognized(ms(0), partial, &[right, blank, left]),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 0
        })
    );
    assert_eq!(
        detector.recognized(ms(2500), complete, &line(complete)),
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
    let boxed = |text: &str, x, y, width, height| OcrLine { text: text.to_owned(), x, y, width, height, score: None };
    assert_eq!(
        detector.recognized(ms(0), partial, &[boxed(partial, 38.0, 23.0, 261.0, 44.0)]),
        Some(TextChange::Utterance { seq: 1, revision: 0 })
    );
    assert_eq!(
        detector.recognized(ms(3000), complete, &[boxed(complete, 36.0, 48.0, 513.0, 33.0)]),
        Some(TextChange::Utterance { seq: 1, revision: 1 })
    );
}

#[test]
fn moved_prefix_is_a_new_sentence() {
    for (dx, dy) in [(0.0, 32.0), (80.0, 0.0)] {
        let mut detector = Detector::new(Thresholds::default());
        detector.recognized(ms(0), "開門", &line("開門"));
        let [mut moved] = line("開門了");
        moved.x += dx;
        moved.y += dy;
        assert_eq!(
            detector.recognized(ms(500), "開門了", &[moved]),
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
    detector.recognized(ms(0), &first.text, std::slice::from_ref(&first));
    assert_eq!(
        detector.recognized(ms(500), &extended.text, std::slice::from_ref(&extended)),
        Some(TextChange::Utterance {
            seq: 1,
            revision: 1
        })
    );
    assert_eq!(
        detector.recognized(ms(1000), &moved.text, std::slice::from_ref(&moved)),
        Some(TextChange::Utterance {
            seq: 2,
            revision: 0
        })
    );
}
