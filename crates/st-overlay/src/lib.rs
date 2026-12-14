//! 覆蓋原文用的純計算：分段、取樣顏色、估計字高，以及按編號翻譯的文字格式。

mod geometry;
mod layout;
mod numbered;
mod style;

#[cfg(test)]
mod tests;

pub use numbered::{NumberedParser, numbered};

/// 原始像素，按列排列的 BGRA，無列尾填充。分析忽略 alpha。
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub bgra: &'a [u8],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// 保留給後續的目標語言過濾。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    Han,
    Kana,
    Hangul,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub min_score: f32,
    /// 目前不依此過濾。
    pub target: Option<Script>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            min_score: 0.8,
            target: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// 含少量邊緣的覆蓋範圍，相對於輸入圖片左上角。
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: String,
    pub background: [u8; 3],
    pub foreground: [u8; 3],
    /// 原文筆畫高度，單位為實體像素。
    pub font_px: f32,
    pub bold: bool,
    pub align: Align,
    pub lines: u32,
}

/// 分析水平排列的 OCR 行，回傳依閱讀順序排列的覆蓋區塊。
pub fn analyze(image: &Image<'_>, lines: &[st_ocr::OcrLine], options: &Options) -> Vec<Block> {
    let Some(image) = geometry::Bitmap::new(image) else {
        return Vec::new();
    };
    layout::analyze(image, lines, options)
}
