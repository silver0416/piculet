use crate::geometry::{Bounds, Rgb, distance};
use crate::style::contrast;
use crate::*;
use st_ocr::OcrLine;

const LIGHT: Rgb = [238, 231, 213];
const DARK: Rgb = [23, 31, 47];

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize, color: Rgb) -> Self {
        let pixels = [color[2], color[1], color[0], 91].repeat(width * height);
        Self {
            width,
            height,
            pixels,
        }
    }

    fn pixel(&mut self, x: usize, y: usize, color: Rgb) {
        let at = (y * self.width + x) * 4;
        self.pixels[at..at + 3].copy_from_slice(&[color[2], color[1], color[0]]);
    }

    fn fill(&mut self, rect: Bounds, color: Rgb) {
        for (x, y) in rect.xy() {
            self.pixel(x, y, color);
        }
    }

    fn text(&mut self, x: usize, y: usize, text: &str, scale: usize, color: Rgb) -> Bounds {
        let mut ink = Bounds {
            x: self.width,
            y: self.height,
            right: 0,
            bottom: 0,
        };
        for (index, ch) in text.chars().enumerate() {
            for (row, bits) in glyph(ch).into_iter().enumerate() {
                for column in 0..5 {
                    if bits & (16 >> column) == 0 {
                        continue;
                    }
                    let (x, y) = (x + (index * 6 + column) * scale, y + row * scale);
                    let dot = Bounds {
                        x,
                        y,
                        right: x + scale,
                        bottom: y + scale,
                    };
                    self.fill(dot, color);
                    ink = ink.union(dot);
                }
            }
        }
        ink
    }

    fn image(&self) -> Image<'_> {
        Image {
            width: self.width as u32,
            height: self.height as u32,
            bgra: &self.pixels,
        }
    }
}

fn glyph(ch: char) -> [u8; 7] {
    match ch {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 14],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [31, 4, 4, 4, 4, 4, 31],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],
        _ => [0; 7],
    }
}

fn rect(x: usize, y: usize, right: usize, bottom: usize) -> Bounds {
    Bounds {
        x,
        y,
        right,
        bottom,
    }
}

fn ocr(text: &str, ink: Bounds, score: Option<f32>) -> OcrLine {
    OcrLine {
        text: text.to_owned(),
        x: ink.x as f32 - 2.0,
        y: ink.y as f32 - 2.0,
        width: ink.width() as f32 + 4.0,
        height: ink.height() as f32 + 4.0,
        score,
    }
}

fn text_width(text: &str, scale: usize) -> usize {
    (text.chars().count() * 6 - 1) * scale
}

struct Truth {
    text: String,
    ink: Bounds,
    font_px: f32,
    background: Rgb,
    foreground: Rgb,
    lines: u32,
}

impl Truth {
    fn new(text: &str, ink: Bounds, background: Rgb, foreground: Rgb) -> Self {
        Self {
            text: text.into(),
            ink,
            font_px: ink.height() as f32,
            background,
            foreground,
            lines: 1,
        }
    }
}

struct Scene {
    name: &'static str,
    canvas: Canvas,
    lines: Vec<OcrLine>,
    expected: Vec<Truth>,
}

fn dialogue() -> Scene {
    let background = [36, 47, 64];
    let mut canvas = Canvas::new(700, 184, DARK);
    canvas.fill(rect(20, 20, 680, 164), background);
    let (first, second) = (
        "WAIT FOR ME BEYOND THE BRIDGE",
        "I WILL RETURN WHEN IT IS SAFE",
    );
    let a = canvas.text(42, 50, first, 3, LIGHT);
    let b = canvas.text(42, 87, second, 3, LIGHT);
    let lines = vec![ocr(second, b, Some(0.96)), ocr(first, a, None)];
    let mut expected = Truth::new(&format!("{first} {second}"), a.union(b), background, LIGHT);
    expected.lines = 2;
    expected.font_px = a.height() as f32;
    Scene {
        name: "dialogue",
        canvas,
        lines,
        expected: vec![expected],
    }
}

fn menu() -> Scene {
    let background = [42, 49, 69];
    let mut canvas = Canvas::new(650, 280, background);
    let entries = [
        ("SETTINGS", (650 - text_width("SETTINGS", 6)) / 2, 10, 6),
        ("DISPLAY", 46, 89, 3),
        ("AUDIO", 46, 133, 3),
        ("CONTROLS", 46, 177, 3),
        ("KEYBOARD", 389, 89, 3),
        ("LANGUAGE", 389, 133, 3),
        ("EXIT", 389, 177, 3),
    ];
    let mut lines = Vec::new();
    let mut expected = Vec::new();
    for (text, x, y, scale) in entries {
        let ink = canvas.text(x, y, text, scale, LIGHT);
        lines.push(ocr(text, ink, Some(0.95)));
        expected.push(Truth::new(text, ink, background, LIGHT));
    }
    lines.reverse();
    Scene {
        name: "menu",
        canvas,
        lines,
        expected,
    }
}

fn title(gradient: bool) -> Scene {
    let mut canvas = Canvas::new(660, 180, DARK);
    let text = "THE LAST LIGHTHOUSE";
    let scale = 4;
    let (x, y) = ((canvas.width - text_width(text, scale)) / 2, 65);
    let mut background = DARK;
    if gradient {
        for y in 0..canvas.height {
            let shade = (y / 14) as u8;
            let color = [41 + shade, 59 + shade, 73 + shade];
            for x in 0..canvas.width {
                canvas.pixel(x, y, color);
            }
        }
        let shade = ((y + 14) / 14) as u8;
        background = [41 + shade, 59 + shade, 73 + shade];
    }
    let ink = canvas.text(x, y, text, scale, LIGHT);
    let lines = if gradient {
        vec![ocr(text, ink, None)]
    } else {
        // The model found two overlapping spans. Both contain the word LAST.
        let left = rect(x, y, x + text_width("THE LAST", scale), ink.bottom);
        let right = rect(x + 4 * 6 * scale, y, ink.right, ink.bottom);
        vec![
            ocr("LAST LIGHTHOUSE", right, Some(0.9)),
            ocr("THE LAST", left, Some(0.99)),
        ]
    };
    Scene {
        name: if gradient { "gradient" } else { "title" },
        canvas,
        lines,
        expected: vec![Truth::new(text, ink, background, LIGHT)],
    }
}

fn bubble() -> Scene {
    let background = [245, 239, 219];
    let foreground = [21, 16, 15];
    let mut canvas = Canvas::new(520, 195, [79, 87, 104]);
    canvas.fill(rect(70, 30, 464, 156), foreground);
    canvas.fill(rect(74, 34, 460, 152), background);
    let text = "SHALL WE GO";
    let ink = canvas.text(93, 69, text, 3, foreground);
    let mut line = ocr(text, ink, None);
    // Loose OCR bounds intentionally contain the bubble's black left rule.
    line.width += line.x - 70.0;
    line.x = 70.0;
    Scene {
        name: "bubble",
        canvas,
        lines: vec![line],
        expected: vec![Truth::new(text, ink, background, foreground)],
    }
}

fn scenes() -> [Scene; 5] {
    [dialogue(), menu(), title(false), title(true), bubble()]
}

#[derive(Default)]
struct Errors {
    edges: f32,
    background: u16,
    foreground: u16,
    height: f32,
}

fn metrics(block: &Block, truth: &Truth) -> Errors {
    let pad = (truth.font_px * 0.09).round().clamp(1.0, 4.0);
    let errors = [
        block.x - (truth.ink.x as f32 - pad),
        block.y - (truth.ink.y as f32 - pad),
        block.x + block.width - (truth.ink.right as f32 + pad),
        block.y + block.height - (truth.ink.bottom as f32 + pad),
    ];
    Errors {
        edges: errors.into_iter().map(f32::abs).fold(0.0, f32::max),
        background: distance(block.background, truth.background),
        foreground: distance(block.foreground, truth.foreground),
        height: (block.font_px / truth.font_px - 1.0).abs() * 100.0,
    }
}

#[test]
fn measures_position_colors_and_height_on_five_generated_scenes() {
    for scene in scenes() {
        let blocks = analyze(&scene.canvas.image(), &scene.lines, &Options::default());
        assert_eq!(
            blocks.len(),
            scene.expected.len(),
            "{}: {blocks:?}",
            scene.name
        );
        let mut peak = Errors::default();
        let mut heights = 0.0;
        for (block, truth) in blocks.iter().zip(&scene.expected) {
            assert_eq!(block.text, truth.text, "{}", scene.name);
            assert_eq!(block.lines, truth.lines, "{}", scene.name);
            let error = metrics(block, truth);
            peak.edges = peak.edges.max(error.edges);
            peak.background = peak.background.max(error.background);
            peak.foreground = peak.foreground.max(error.foreground);
            heights += error.height;
        }
        let height = heights / blocks.len() as f32;
        eprintln!(
            "{}: {} blocks, bounds max {:.1} px, background max L1 {}, foreground max L1 {}, font height avg {:.1}%",
            scene.name,
            blocks.len(),
            peak.edges,
            peak.background,
            peak.foreground,
            height
        );
        assert!(
            peak.edges <= 4.0 && peak.background <= 8 && peak.foreground <= 8 && height <= 5.0,
            "{}",
            scene.name
        );
        if matches!(scene.name, "title" | "gradient") {
            assert_eq!(blocks[0].align, Align::Center);
        }
    }
}

#[test]
fn renderer_coordinates_are_clamped_and_invalid_ocr_is_filtered() {
    let mut canvas = Canvas::new(160, 80, DARK);
    let ink = canvas.text(0, 0, "OPEN", 2, LIGHT);
    let mut lines = vec![ocr("OPEN", ink, Some(0.8))];
    lines.extend(["", "１２３", "––!?§", "Ⅲ"].map(|text| ocr(text, ink, None)));
    lines.push(ocr("Too uncertain", ink, Some(0.79)));
    lines.push(ocr("Bad confidence", ink, Some(f32::NAN)));
    lines.push(OcrLine {
        height: 5.0,
        ..ocr("Too short", ink, None)
    });
    lines.push(OcrLine {
        x: f32::INFINITY,
        ..ocr("Nonfinite", ink, None)
    });
    let blocks = analyze(&canvas.image(), &lines, &Options::default());
    assert_eq!(blocks.len(), 1);
    assert_eq!((blocks[0].x, blocks[0].y), (0.0, 0.0));
    assert_eq!(blocks[0].text, "OPEN");

    let invalid = Image {
        width: 10,
        height: 10,
        bgra: &[0; 20],
    };
    assert!(analyze(&invalid, &lines, &Options::default()).is_empty());
}

#[test]
fn same_row_joins_cjk_without_inserting_spaces() {
    let mut canvas = Canvas::new(370, 120, DARK);
    let first = canvas.text(42, 42, "AB", 3, LIGHT);
    let next = canvas.text(first.right + 3, 42, "CD", 3, LIGHT);
    let lines = [ocr("夜明", first, None), ocr("け前", next, None)];
    let blocks = analyze(&canvas.image(), &lines, &Options::default());
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].text, "夜明け前");
    assert_eq!(blocks[0].lines, 1);
}

#[test]
fn uses_center_alignment_for_paragraphs_and_separates_different_styles() {
    let mut canvas = Canvas::new(700, 220, DARK);
    let texts = [
        "WAIT FOR ME AT THE OLD BRIDGE",
        "WE CAN LEAVE WHEN IT IS SAFE",
        "I WILL RETURN WHEN I CAN",
    ];
    let lines = texts
        .into_iter()
        .zip([LIGHT, LIGHT, [221, 163, 78]])
        .zip([30, 65, 100])
        .map(|((text, color), y)| {
            let x = (canvas.width - text_width(text, 3)) / 2;
            ocr(text, canvas.text(x, y, text, 3, color), Some(0.95))
        })
        .collect::<Vec<_>>();
    let blocks = analyze(&canvas.image(), &lines, &Options::default());
    assert_eq!(blocks.len(), 2);
    assert_eq!(blocks[0].lines, 2);
    assert_eq!(blocks[0].align, Align::Center);
    assert_eq!(blocks[1].text, texts[2]);
}

#[test]
fn thick_strokes_and_right_alignment_are_detected() {
    let mut canvas = Canvas::new(290, 140, [69, 75, 96]);
    canvas.fill(rect(50, 25, 240, 105), DARK);
    let thin = canvas.text(60, 46, "II", 2, LIGHT);
    let heavy = rect(207, 50, 223, 71);
    canvas.fill(rect(207, 50, 211, 71), LIGHT);
    canvas.fill(rect(219, 50, 223, 71), LIGHT);
    canvas.fill(rect(211, 58, 219, 63), LIGHT);
    let blocks = analyze(
        &canvas.image(),
        &[ocr("II", thin, None), ocr("H", heavy, None)],
        &Options::default(),
    );
    assert_eq!(blocks.len(), 2);
    assert!(!blocks[0].bold);
    assert!(blocks[1].bold);
    assert_eq!(blocks[1].align, Align::End);
}

#[test]
fn low_contrast_uses_near_black_or_near_white_for_all_neutral_backgrounds() {
    let mut canvas = Canvas::new(350, 110, [145; 3]);
    let ink = canvas.text(40, 45, "GRAY", 3, [131; 3]);
    let blocks = analyze(
        &canvas.image(),
        &[ocr("GRAY", ink, None)],
        &Options::default(),
    );
    assert_eq!(blocks.len(), 1);
    assert_ne!(blocks[0].foreground, [131; 3]);
    let replacement = blocks[0].foreground;
    assert!(contrast(blocks[0].background, replacement) >= 4.5);
    for grey in 0..=255 {
        let shade = [grey; 3];
        let replacement = crate::style::legible(shade, shade, false);
        assert!(!matches!(replacement, [0, 0, 0] | [255, 255, 255]));
        assert!(contrast(shade, replacement) >= 4.5);
    }
    // 白字配藍色按鈕（對比約 4.1）：大字保留原色，小字才換。
    let (blue, white) = ([58, 120, 220], [255, 255, 255]);
    assert!((3.0..4.5).contains(&contrast(blue, white)));
    assert_eq!(crate::style::legible(blue, white, true), white);
    assert_ne!(crate::style::legible(blue, white, false), white);
    assert!(crate::style::is_large(19.5, true) && crate::style::is_large(18.0, false));
    assert!(!crate::style::is_large(13.0, true) && !crate::style::is_large(17.0, false));
}

#[test]
fn prompt_uses_one_based_ids_and_folds_lines_into_spaces() {
    let scene = dialogue();
    let mut blocks = analyze(&scene.canvas.image(), &scene.lines, &Options::default());
    blocks[0].text = " 跨\n\n行\r\n文字\t ".into();
    let mut next = blocks[0].clone();
    next.text = "保留[括號]".into();
    blocks.push(next);
    assert_eq!(numbered(&blocks), "[1] 跨 行 文字\n[2] 保留[括號]");
}

#[cfg(windows)]
#[test]
#[ignore = "requires a Windows OCR language or an installed PaddleOCR model in ST_OCR_TEST_MODELS"]
fn generated_scenes_with_real_local_ocr() {
    use std::sync::{Arc, atomic::AtomicBool};
    let languages = st_ocr::windows_languages();
    let selected = languages
        .iter()
        .find(|language| language.tag.starts_with("en"))
        .or_else(|| {
            languages
                .iter()
                .find(|language| language.tag.starts_with("ja"))
        })
        .or_else(|| languages.first())
        .map(|language| language.tag.clone());
    let mut engines = Vec::new();
    if let Some(language) = selected {
        engines.push(st_ocr::Engine::Windows {
            language: Some(language),
        });
    }
    if let Some(models_dir) = std::env::var_os("ST_OCR_TEST_MODELS").map(std::path::PathBuf::from)
        && st_ocr::paddle_models::is_installed(&models_dir)
    {
        engines.push(st_ocr::Engine::Paddle { models_dir });
    }
    assert!(!engines.is_empty(), "no local OCR engine is available");
    for engine in engines {
        for scene in scenes() {
            let output = st_ocr::recognize(
                st_ocr::BgraImage {
                    width: scene.canvas.width as u32,
                    height: scene.canvas.height as u32,
                    data: scene.canvas.pixels.clone(),
                },
                &engine,
                Arc::new(AtomicBool::new(false)),
            )
            .unwrap();
            let blocks = analyze(&scene.canvas.image(), &output.lines, &Options::default());
            let mut hits = 0;
            let mut peak = Errors::default();
            let mut heights = 0.0;
            let mut missing = Vec::new();
            for truth in &scene.expected {
                let x = truth.ink.center_x();
                let y = truth.ink.y as f32 + truth.font_px / 2.0;
                let Some(block) = blocks.iter().find(|block| {
                    x >= block.x
                        && x <= block.x + block.width
                        && y >= block.y
                        && y <= block.y + block.height
                }) else {
                    missing.push(truth.text.as_str());
                    continue;
                };
                hits += 1;
                let error = metrics(block, truth);
                peak.edges = peak.edges.max(error.edges);
                peak.background = peak.background.max(error.background);
                peak.foreground = peak.foreground.max(error.foreground);
                heights += error.height;
            }
            let engine_name = output.language.as_deref().unwrap_or("PaddleOCR");
            eprintln!(
                "{engine_name} {}: OCR {} lines, {} blocks, {hits}/{} covered, missing {missing:?}; bounds max {:.1} px, background max L1 {}, foreground max L1 {}, font height avg {:.1}%",
                scene.name,
                output.lines.len(),
                blocks.len(),
                scene.expected.len(),
                peak.edges,
                peak.background,
                peak.foreground,
                heights / hits.max(1) as f32,
            );
            assert!(
                hits > 0 && missing.len() <= 1,
                "{engine_name} {}: {:?} {blocks:?}",
                scene.name,
                output.lines
            );
        }
    }
}
