use crate::Image;
use st_ocr::OcrLine;

pub(crate) type Rgb = [u8; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub x: usize,
    pub y: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Bounds {
    pub fn from_line(line: &OcrLine, image: Bitmap<'_>) -> Option<Self> {
        let right = line.x + line.width;
        let bottom = line.y + line.height;
        if ![line.x, line.y, right, bottom]
            .into_iter()
            .all(f32::is_finite)
            || line.width <= 0.0
            || line.height < 6.0
        {
            return None;
        }
        let rect = Self {
            x: (line.x.floor() as usize).min(image.width),
            y: (line.y.floor() as usize).min(image.height),
            right: (right.ceil() as usize).min(image.width),
            bottom: (bottom.ceil() as usize).min(image.height),
        };
        (rect.width() > 0 && rect.height() >= 6).then_some(rect)
    }

    pub fn width(self) -> usize {
        self.right.saturating_sub(self.x)
    }

    pub fn height(self) -> usize {
        self.bottom.saturating_sub(self.y)
    }

    pub fn center_x(self) -> f32 {
        self.x as f32 + self.width() as f32 * 0.5
    }

    pub fn contains(self, x: usize, y: usize) -> bool {
        (self.x..self.right).contains(&x) && (self.y..self.bottom).contains(&y)
    }

    pub fn expand(self, pixels: usize, image: Bitmap<'_>) -> Self {
        Self {
            x: self.x.saturating_sub(pixels),
            y: self.y.saturating_sub(pixels),
            right: self.right.saturating_add(pixels).min(image.width),
            bottom: self.bottom.saturating_add(pixels).min(image.height),
        }
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            x: self.x.min(other.x),
            y: self.y.min(other.y),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn xy(self) -> impl Iterator<Item = (usize, usize)> {
        (self.y..self.bottom).flat_map(move |y| (self.x..self.right).map(move |x| (x, y)))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Bitmap<'a> {
    pub width: usize,
    pub height: usize,
    data: &'a [u8],
}

impl<'a> Bitmap<'a> {
    pub fn new(image: &Image<'a>) -> Option<Self> {
        let (width, height) = (image.width as usize, image.height as usize);
        let len = width.checked_mul(height)?.checked_mul(4)?;
        (len > 0 && len == image.bgra.len()).then_some(Self {
            width,
            height,
            data: image.bgra,
        })
    }

    pub fn rgb(self, x: usize, y: usize) -> Rgb {
        let i = (y * self.width + x) * 4;
        [self.data[i + 2], self.data[i + 1], self.data[i]]
    }
}

pub(crate) fn distance(a: Rgb, b: Rgb) -> u16 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| u16::from(a.abs_diff(b)))
        .sum()
}
