//! 「覆蓋原文」的排版：每一塊譯文用多大的字、在哪裡斷行、色塊要蓋到哪裡。純計算，不碰視窗。
//!
//! 單位一律是實體像素，原點是擷取範圍的左上角（和 [`OverlayBlock`] 一樣）；畫的時候才換成視窗的邏輯像素。
//!
//! 放不下時依序：
//! 1. 往旁邊的空白延伸（到隔壁那一塊或範圍邊緣為止，最多延伸一倍）。原文有好幾行的，先在原本的高度裡換行。
//! 2. 縮字到八成；還差一點就連和隔壁之間留的空隙也用上。
//! 3. 往下面的空白長，用放得下的最大字級，最小到 [`MIN_SCALE`] 與 `min_px`。
//! 4. 還是放不下：延伸到底，最後一行以「…」結尾。不疊到隔壁那一塊上面（那一塊可能還沒譯好，原文要看得到）。
//!
//! 一個英文單字不會拆成兩行：只剩拆開一條路時，寧可縮得比 `min_px` 再小一點（[`WORD_SCALE`]），再不行就截斷。
//!
//! 原文只量得到筆畫多高（`font_px`），英文有沒有大寫、有沒有 g、y 這種往下伸的字母，同樣的字級量出來不一樣高。
//! 所以先照原文有哪些字換算回字級，再把譯文的基線對齊原文的基線；不然同一欄的字會忽大忽小、忽高忽低。
//!
//! 空白只看得到「沒有別的文字」，不知道那裡有沒有按鈕邊框或圖案，所以延伸有上限。

use std::ops::Range;

use crate::state::{OverlayAlign, OverlayBlock};

/// 字最小縮到原文的幾成。
const MIN_SCALE: f32 = 0.6;
/// 還沒往下長之前，字最小縮到原文的幾成。
const NEAR_SCALE: f32 = 0.8;
/// 為了不拆開單字，最小可以縮到 `min_px` 的幾成。
const WORD_SCALE: f32 = 0.8;
/// 每次縮小原文字級的幾成。
const SCALE_STEP: f32 = 0.025;
/// 單行的原文最多延伸到「原本的寬度＋這麼多個字」（或兩倍寬，取大的）。
const EXTEND_EMS: f32 = 6.0;
/// 好幾行的段落通常在框裡：只多延伸一點點。
const PARAGRAPH_EXTEND: f32 = 0.15;
/// 隔壁那一塊之間至少留幾個字寬。
const GAP_EMS: f32 = 0.4;
/// 單行的原文換成好幾行時的行距（字級的倍數）。
const LINE_PITCH: f32 = 1.35;
/// 字的視覺中線離基線多高（字級的倍數）：縮字時中線不動。
const MIDDLE: f32 = 0.37;
/// 對齊在同一欄或同一列、粗細一樣的文字，字級相差在這個比例以內就當成同一種：量到的每塊會差一點，
/// 同一欄的字才不會大小不一。
const SAME_SIZE: f32 = 1.1;
/// 沒有對齊的要更接近才算。
const SAME_SIZE_APART: f32 = 1.03;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    fn of(b: &OverlayBlock) -> Self {
        Self { left: b.x, top: b.y, right: b.x + b.width, bottom: b.y + b.height }
    }

    fn overlaps(&self, o: &Rect) -> bool {
        self.beside(o) && self.above_or_below(o)
    }

    /// 上下有重疊（在同一列）。
    fn beside(&self, o: &Rect) -> bool {
        self.top < o.bottom && o.top < self.bottom
    }

    /// 左右有重疊（在同一欄）。
    fn above_or_below(&self, o: &Rect) -> bool {
        self.left < o.right && o.left < self.right
    }
}

/// 排好的一塊。
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// 第幾塊。
    pub index: usize,
    /// 色塊：一定蓋住整塊原文。
    pub cover: Rect,
    pub size: f32,
    pub lines: Vec<PlacedLine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedLine {
    pub text: String,
    pub x: f32,
    pub baseline: f32,
}

/// 量字：一段文字在某個字級與粗細下，每個字元的左緣離開頭多遠，最後再加整段的寬（長度是字元數＋1）。
pub type Measure<'a> = dyn Fn(&str, f32, bool) -> Vec<f32> + 'a;

/// 排好所有譯好的塊。`area` 是擷取範圍的寬高，`min_px` 是看得清楚的最小字級。
pub fn layout(blocks: &[OverlayBlock], area: (f32, f32), min_px: f32, measure: &Measure) -> Vec<Placed> {
    let sizes = settled_sizes(blocks);
    (0..blocks.len()).filter_map(|i| place(blocks, i, sizes[i], area, min_px, measure)).collect()
}

/// 每一塊原文的字級：由筆畫高度換算，同一種的統一成中間值。
fn settled_sizes(blocks: &[OverlayBlock]) -> Vec<f32> {
    let raw: Vec<f32> = blocks.iter().map(|b| b.font_px / ink(&b.source).height()).collect();
    let baseline = |i: usize| blocks[i].y + blocks[i].height - ink(&blocks[i].source).down * raw[i];
    // 同一欄或同一列的多半是同一種；位置無關的要幾乎一樣大才算。
    let alike = |a: usize, b: usize| {
        let near = raw[a] * 0.3;
        let lined_up = (blocks[a].x - blocks[b].x).abs() <= near || (baseline(a) - baseline(b)).abs() <= near;
        blocks[a].bold == blocks[b].bold && raw[b] <= raw[a] * if lined_up { SAME_SIZE } else { SAME_SIZE_APART }
    };
    let mut order: Vec<usize> = (0..blocks.len()).collect();
    order.sort_by(|a, b| raw[*a].total_cmp(&raw[*b]));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in order {
        // 由小到大：每組的第一個就是最小的，整組的差距不會越接越大。
        let fits = |g: &&mut Vec<usize>| raw[i] <= raw[g[0]] * SAME_SIZE && g.iter().any(|j| alike(*j, i));
        match groups.iter_mut().find(fits) {
            Some(group) => group.push(i),
            None => groups.push(vec![i]),
        }
    }
    let mut sizes = raw.clone();
    for group in groups {
        let middle = raw[group[group.len() / 2]];
        for i in group {
            sizes[i] = middle;
        }
    }
    sizes
}

/// 這一塊能用的空間。
struct Room {
    /// 文字原本的寬，與延伸後、連隔壁的空隙也用上、延伸到底的寬。
    own: f32,
    wide: f32,
    tight: f32,
    full: f32,
    /// 第一行的上緣到下面的障礙物（或範圍下緣）。
    down: f32,
}

fn place(
    blocks: &[OverlayBlock],
    index: usize,
    em: f32,
    area: (f32, f32),
    min_px: f32,
    measure: &Measure,
) -> Option<Placed> {
    let b = &blocks[index];
    let text = b.translation.as_deref()?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || em <= 0.0 {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let edges = measure(&text, em, b.bold);
    if edges.len() != chars.len() + 1 {
        return None;
    }

    let own = Rect::of(b);
    let source = ink(&b.source);
    let target = ink(&text);
    let rows = source_rows(b, em);
    let pad = (em * 0.14).clamp(2.0, 8.0);
    // 原文的筆畫離框多遠：單行直接算，好幾行的用 st-overlay 留的邊。
    let margin = if rows == 1 { (b.height - b.font_px) / 2.0 } else { (b.font_px * 0.09).round() }.clamp(0.0, 4.0);
    let first_baseline = if rows == 1 {
        (own.top + own.bottom) / 2.0 + (source.up - source.down) / 2.0 * em
    } else {
        own.top + margin + source.up * em
    };
    let pitch = if rows == 1 {
        LINE_PITCH
    } else {
        ((b.height - margin * 2.0 - source.height() * em) / (rows - 1) as f32 / em).clamp(1.2, 1.7)
    };
    let room = room(blocks, index, em, rows, margin, pad, area, first_baseline - target.up * em);

    let wrap = |size: f32, width: f32| wrap(&chars, &edges, size / em, width);
    let height = |lines: usize, size: f32| (target.height() + (lines - 1) as f32 * pitch) * size;
    let fits_own = |w: &Wrapped, size: f32| {
        w.lines.len() == 1 || (rows > 1 && height(w.lines.len(), size) <= b.height - margin * 2.0 + em * 0.15)
    };
    let floor = (em * MIN_SCALE).max(min_px).min(em);
    let sizes = |to: f32| {
        let steps = ((em - to) / (em * SCALE_STEP)).floor() as usize;
        (0..=steps).map(move |n| em - n as f32 * em * SCALE_STEP).chain(std::iter::once(to))
    };

    let fit = |to: f32, widths: &[f32]| {
        sizes(to).find_map(|size| {
            let tries = widths.iter().map(|width| (size, wrap(size, *width)));
            tries.into_iter().find(|(size, w)| !w.split && fits_own(w, *size))
        })
    };
    let near_floor = floor.max(em * NEAR_SCALE);
    let near = fit(near_floor, &[room.own, room.wide]).or_else(|| fit(near_floor, &[room.tight]));
    let grown = || {
        sizes(floor)
            .map(|size| (size, wrap(size, room.wide)))
            .find(|(size, w)| !w.split && height(w.lines.len(), *size) <= room.down)
    };
    let tiny = (em * MIN_SCALE).max(min_px * WORD_SCALE).min(em);
    let single_word = || fit(tiny, &[room.tight]);
    let (size, mut lines, cut) = match near.or_else(grown).or_else(single_word) {
        Some((size, w)) => (size, w.lines, false),
        None => {
            let w = wrap(floor, room.full);
            let (size, w) = if w.split { (tiny, wrap(tiny, room.tight)) } else { (floor, w) };
            let fitting = (1..).take_while(|n| height(*n, size) <= room.down).last().unwrap_or(1);
            let max = if w.split { 1 } else { fitting };
            let cut = w.lines.len() > max;
            (size, w.lines.into_iter().take(max).collect(), cut)
        }
    };
    // 置中的標題換成好幾行：各行差不多長，最後一行才不會只剩一個字。
    if b.align == OverlayAlign::Center && lines.len() > 1 && !cut {
        lines = balance(&chars, &edges, size / em, lines);
    }

    let k = size / em;
    let mut texts: Vec<(String, f32)> = lines
        .iter()
        .map(|r| (chars[r.clone()].iter().collect(), (edges[r.end] - edges[r.start]) * k))
        .collect();
    if cut && let (Some(last), Some(range)) = (texts.last_mut(), lines.last()) {
        *last = ellipsize(&chars, &edges, range.clone(), k, room.full.max(room.tight) - size);
        last.1 += size;
    }

    // 縮字時字的中線不動，不是基線不動。
    let mut baseline = first_baseline - (em - size) * MIDDLE;
    let total = height(texts.len(), size);
    if rows > 1 && b.align == OverlayAlign::Center && total < b.height {
        baseline = (own.top + own.bottom - total) / 2.0 + target.up * size;
    }
    let center = (own.left + own.right) / 2.0;
    let placed: Vec<(PlacedLine, f32)> = texts
        .into_iter()
        .enumerate()
        .map(|(n, (text, width))| {
            let x = match b.align {
                OverlayAlign::Start => own.left + margin,
                OverlayAlign::Center => center - width / 2.0,
                OverlayAlign::End => own.right - margin - width,
            };
            let x = x.min(area.0 - width).max(0.0);
            (PlacedLine { text, x, baseline: baseline + n as f32 * pitch * size }, width)
        })
        .collect();

    let mut cover = own;
    for (line, width) in &placed {
        cover.left = cover.left.min(line.x - pad);
        cover.right = cover.right.max(line.x + width + pad);
        cover.top = cover.top.min(line.baseline - target.up * size - pad);
        cover.bottom = cover.bottom.max(line.baseline + target.down * size + pad);
    }
    for other in blocks.iter().enumerate().filter(|(i, _)| *i != index).map(|(_, b)| Rect::of(b)) {
        trim(&mut cover, &own, &other);
    }
    cover.left = cover.left.max(0.0).floor();
    cover.top = cover.top.max(0.0).floor();
    cover.right = cover.right.min(area.0).ceil();
    cover.bottom = cover.bottom.min(area.1).ceil();
    Some(Placed { index, cover, size, lines: placed.into_iter().map(|(line, _)| line).collect() })
}

/// 色塊多出來的邊不蓋到隔壁的原文。
fn trim(cover: &mut Rect, own: &Rect, other: &Rect) {
    if !cover.overlaps(other) || own.overlaps(other) {
        return;
    }
    if other.top >= own.bottom {
        cover.bottom = other.top;
    } else if other.bottom <= own.top {
        cover.top = other.bottom;
    } else if other.left >= own.right {
        cover.right = other.left;
    } else {
        cover.left = other.right;
    }
}

#[allow(clippy::too_many_arguments)]
fn room(
    blocks: &[OverlayBlock],
    index: usize,
    em: f32,
    rows: usize,
    margin: f32,
    pad: f32,
    area: (f32, f32),
    text_top: f32,
) -> Room {
    let b = &blocks[index];
    let own = Rect::of(b);
    let gap = em * GAP_EMS;
    let others = || blocks.iter().enumerate().filter(move |(i, _)| *i != index).map(|(_, b)| (b, Rect::of(b)));
    // 隔壁那一塊也可能往這邊延伸：中間的空白一人一半。
    let base = (b.width - margin * 2.0).max(1.0);
    let extra = |gap: f32, pad: f32| {
        let share = |distance: f32, both: bool| if both { (distance - gap) / 2.0 } else { distance - gap };
        let (mut left, mut right) = (own.left, area.0 - own.right);
        for (o, r) in others().filter(|(_, r)| r.beside(&own)) {
            if r.left >= own.right {
                right = right.min(share(r.left - own.right, o.align != OverlayAlign::Start));
            } else if r.right <= own.left {
                left = left.min(share(own.left - r.right, o.align != OverlayAlign::End));
            }
        }
        let (left, right) = ((left - pad).max(0.0), (right - pad).max(0.0));
        match b.align {
            OverlayAlign::Start => right,
            OverlayAlign::Center => left.min(right) * 2.0,
            OverlayAlign::End => left,
        }
    };
    let most = if rows > 1 { base * PARAGRAPH_EXTEND } else { base.max(em * EXTEND_EMS) };
    let full = base + extra(gap, pad);
    // 兩邊各留一個像素，相鄰的字才不會黏在一起。
    let (wide, tight) = (full.min(base + most), base + extra(2.0, 0.0).min(most));

    let (start, end) = match b.align {
        OverlayAlign::Start => (own.left, own.left + full + margin * 2.0),
        OverlayAlign::Center => {
            let center = (own.left + own.right) / 2.0;
            (center - full / 2.0 - margin, center + full / 2.0 + margin)
        }
        OverlayAlign::End => (own.right - full - margin * 2.0, own.right),
    };
    let column = Rect { left: start, right: end, ..own };
    let below = others()
        .filter(|(_, r)| r.top >= own.bottom && r.above_or_below(&column))
        .map(|(_, r)| r.top - gap / 2.0)
        .fold(area.1, f32::min);
    Room { own: base, wide, tight, full, down: (below - pad - text_top).max(0.0) }
}

/// 筆畫離基線多高、多低（字級的倍數）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ink {
    up: f32,
    down: f32,
}

impl Ink {
    fn height(self) -> f32 {
        self.up + self.down
    }
}

fn ink(text: &str) -> Ink {
    let mut ink = Ink { up: 0.0, down: 0.0 };
    for c in text.chars() {
        let (up, down) = match c {
            c if c.is_whitespace() => continue,
            c if is_cjk(c) => (0.86, 0.09),
            'a' | 'c' | 'e' | 'm' | 'n' | 'o' | 'r' | 's' | 'u' | 'v' | 'w' | 'x' | 'z' => (0.52, 0.0),
            'g' | 'p' | 'q' | 'y' => (0.52, 0.21),
            '.' | '_' | '…' => (0.1, 0.0),
            ',' | ';' => (0.1, 0.15),
            'j' | 'Q' | '(' | ')' | '[' | ']' | '{' | '}' | '|' => (0.73, 0.2),
            _ => (0.73, 0.0),
        };
        ink = Ink { up: ink.up.max(up), down: ink.down.max(down) };
    }
    if ink.up < 0.2 { Ink { up: 0.73, down: 0.0 } } else { ink }
}

/// 這一塊原文有幾行（分塊時算好的）。
fn source_rows(b: &OverlayBlock, _em: f32) -> usize {
    b.lines.max(1) as usize
}

struct Wrapped {
    lines: Vec<Range<usize>>,
    /// 有英文單字被拆成兩行。
    split: bool,
}

/// 斷行：漢字、假名之間都可以斷，英文在空白與連字號斷；標點不落在行首，開頭的括號不落在行尾。
/// GPUI 內建的斷行做不到最後兩項。`edges` 是每個字元的左緣，`k` 是和量的時候的字級比例。
fn wrap(chars: &[char], edges: &[f32], k: f32, width: f32) -> Wrapped {
    let mut out = Wrapped { lines: Vec::new(), split: false };
    let (mut start, mut at) = (0, 0);
    let mut last_break = 0;
    while at < chars.len() {
        let over = (edges[at + 1] - edges[start]) * k > width + 0.5;
        if over && at > start && !chars[at].is_whitespace() {
            let end = if last_break > start {
                last_break
            } else {
                out.split = true;
                at
            };
            out.lines.push(trimmed(chars, start..end));
            start = end;
            while chars.get(start).is_some_and(|c| c.is_whitespace()) {
                start += 1;
            }
            (at, last_break) = (start, start);
            continue;
        }
        if chars.get(at + 1).is_some_and(|next| can_break(chars[at], *next)) {
            last_break = at + 1;
        }
        at += 1;
    }
    if start < chars.len() {
        out.lines.push(trimmed(chars, start..chars.len()));
    }
    out
}

fn trimmed(chars: &[char], mut range: Range<usize>) -> Range<usize> {
    while range.end > range.start && chars[range.end - 1].is_whitespace() {
        range.end -= 1;
    }
    range
}

/// `a` 和 `b` 之間能不能換行。
fn can_break(a: char, b: char) -> bool {
    /// 不落在行首。
    const NOT_FIRST: &str = "，。、；：？！）」』】》〉〕］｝”’…‥・ー々〜～％ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ,.;:?!)]}%";
    /// 不落在行尾。
    const NOT_LAST: &str = "（「『【《〈〔［｛“‘([{$＄￥¥";
    if b.is_whitespace() || NOT_FIRST.contains(b) || NOT_LAST.contains(a) || a == '—' && b == '—' {
        return false;
    }
    a.is_whitespace() || is_cjk(a) || is_cjk(b) || a == '-' && b.is_alphabetic()
}

/// 漢字、假名、諺文與全形標點：字寬是一個字級，字和字之間可以換行。
fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}' | '—')
}

/// 行數不變，把寬度縮到最小。
fn balance(chars: &[char], edges: &[f32], k: f32, lines: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let widest = lines.iter().map(|r| (edges[r.end] - edges[r.start]) * k).fold(0.0, f32::max);
    let (mut low, mut high) = (widest / 2.0, widest);
    let mut best = lines;
    for _ in 0..6 {
        let middle = (low + high) / 2.0;
        let w = wrap(chars, edges, k, middle);
        if !w.split && w.lines.len() == best.len() {
            best = w.lines;
            high = middle;
        } else {
            low = middle;
        }
    }
    best
}

/// 把 `range` 那一行縮到放得下「…」。回傳文字與（不含「…」的）寬度。
fn ellipsize(chars: &[char], edges: &[f32], range: Range<usize>, k: f32, width: f32) -> (String, f32) {
    let fits = |end: &usize| (edges[*end] - edges[range.start]) * k <= width;
    let end = (range.start + 1..=range.end).rev().find(fits).unwrap_or(range.start);
    let end = trimmed(chars, range.start..end).end;
    let mut text: String = chars[range.start..end].iter().collect();
    text.push('…');
    (text, (edges[end] - edges[range.start]) * k)
}

#[cfg(test)]
mod tests {
    use super::{Placed, Rect, ink, is_cjk, layout, settled_sizes};
    use crate::state::{OverlayAlign, OverlayBlock};

    /// 假的字寬：全形一個字級，其他半個。
    fn measure(text: &str, size: f32, _: bool) -> Vec<f32> {
        let mut x = 0.0;
        let mut out = vec![0.0];
        for c in text.chars() {
            x += if is_cjk(c) { size } else { size / 2.0 };
            out.push(x);
        }
        out
    }

    /// 一塊字級 20 的中日文原文（筆畫高 19），高度照 `rows` 行算。
    fn block(x: f32, y: f32, width: f32, rows: usize, source: &str, translation: &str) -> OverlayBlock {
        OverlayBlock {
            x,
            y,
            width,
            height: 23.0 + (rows - 1) as f32 * 30.0,
            background: [0, 0, 0],
            foreground: [255, 255, 255],
            font_px: 19.0,
            bold: false,
            align: OverlayAlign::Start,
            lines: rows as u32,
            source: source.into(),
            translation: Some(translation.into()),
        }
    }

    fn run(blocks: &[OverlayBlock]) -> Vec<Placed> {
        layout(blocks, (800.0, 400.0), 10.0, &measure)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.05
    }

    fn texts(p: &Placed) -> Vec<&str> {
        p.lines.iter().map(|l| l.text.as_str()).collect()
    }

    fn overlap(a: &Rect, b: &OverlayBlock) -> bool {
        a.overlaps(&Rect::of(b))
    }

    #[test]
    fn short_text_keeps_size_and_position() {
        let b = block(100.0, 50.0, 124.0, 1, "こんにちは世", "你好");
        let p = &run(std::slice::from_ref(&b))[0];
        assert!(near(p.size, 20.0));
        assert_eq!(texts(p), ["你好"]);
        // 色塊一定蓋住整塊原文。
        assert!(p.cover.left <= 100.0 && p.cover.right >= 224.0 && p.cover.top <= 50.0 && p.cover.bottom >= 72.0);
    }

    #[test]
    fn untranslated_and_blank_blocks_are_left_alone() {
        let mut b = block(0.0, 0.0, 100.0, 1, "a", " ");
        assert!(run(std::slice::from_ref(&b)).is_empty());
        b.translation = None;
        assert!(run(&[b]).is_empty());
    }

    #[test]
    fn extends_into_the_space_beside_before_shrinking() {
        // 原文 100 寬，譯文 8 個字要 160：右邊有空白就直接延伸，字不縮。
        let p = run(&[block(100.0, 50.0, 100.0, 1, "原文原文", "一二三四五六七八")]);
        assert!(near(p[0].size, 20.0) && p[0].lines.len() == 1);
        // 隔壁有別的文字：不能蓋到它，改成縮字。
        let blocks = [
            block(100.0, 50.0, 124.0, 1, "原文原文", "一二三四五六七八"),
            block(250.0, 50.0, 60.0, 1, "別的", "別的"),
        ];
        let p = run(&blocks);
        assert!(p[0].size < 19.9 && p[0].size >= 15.9, "{}", p[0].size);
        assert_eq!(p[0].lines.len(), 1);
        assert!(!overlap(&p[0].cover, &blocks[1]));
    }

    #[test]
    fn paragraphs_wrap_inside_their_own_height() {
        let p = run(&[block(50.0, 50.0, 204.0, 2, "原文原文原文原文原文原文", "一二三四五六七八九十甲乙丙丁")]);
        assert!(near(p[0].size, 20.0) && p[0].lines.len() == 2);
        assert!((p[0].lines[1].baseline - p[0].lines[0].baseline - 30.0).abs() < 5.0, "行距照原文");
    }

    #[test]
    fn grows_down_when_nothing_else_fits() {
        // 右邊 60 就有東西，下面是空的：換成好幾行往下長。
        let blocks = [
            block(100.0, 50.0, 100.0, 1, "原文原文", "一二三四五六七八九十甲乙丙丁戊己"),
            block(220.0, 50.0, 60.0, 1, "別的", "別的"),
        ];
        let p = run(&blocks);
        assert!(p[0].lines.len() > 1 && p[0].cover.bottom > 80.0);
        assert!(!overlap(&p[0].cover, &blocks[1]));
        assert!(!p[0].lines.last().unwrap().text.ends_with('…'));
    }

    #[test]
    fn never_covers_neighbours_even_when_cut() {
        // 四面都有東西：縮到最小還是放不下，最後以「…」結尾。
        let blocks = [
            block(100.0, 50.0, 60.0, 1, "原文", "一二三四五六七八九十甲乙丙丁戊己庚辛"),
            block(180.0, 50.0, 60.0, 1, "右", "右"),
            block(100.0, 77.0, 60.0, 1, "下", "下"),
        ];
        let p = run(&blocks);
        assert_eq!(p[0].lines.len(), 1);
        assert!(p[0].lines[0].text.ends_with('…'));
        assert!(p[0].size >= 12.0 - 0.05);
        assert!(!overlap(&p[0].cover, &blocks[1]) && !overlap(&p[0].cover, &blocks[2]));
    }

    #[test]
    fn punctuation_never_starts_a_line() {
        for width in 60..220 {
            let b = block(50.0, 50.0, width as f32, 4, "原文", "「一二」，三四（五六）……七八！九十。Hello, world 3.5 ok");
            let mut b = [b];
            b[0].height = 300.0;
            for p in run(&b) {
                for line in &p.lines[1..] {
                    let first = line.text.chars().next().unwrap();
                    assert!(!"，。）」！…,.".contains(first), "寬 {width}：{:?}", texts(&p));
                }
                assert!(p.lines.iter().all(|l| !l.text.ends_with(['（', '「'])), "寬 {width}：{:?}", texts(&p));
            }
        }
    }

    #[test]
    fn english_words_stay_whole() {
        let p = run(&[block(50.0, 50.0, 204.0, 3, "原文", "Press any button to continue the game")]);
        assert!(p[0].lines.len() > 1);
        assert_eq!(texts(&p[0]).join(" "), "Press any button to continue the game");
    }

    #[test]
    fn centered_and_right_aligned_text_stay_on_their_axis() {
        let mut b = block(300.0, 50.0, 100.0, 1, "原文原文", "一二三四五六七八");
        b.align = OverlayAlign::Center;
        let p = run(std::slice::from_ref(&b));
        assert!((p[0].lines[0].x + 80.0 - 350.0).abs() < 0.5);
        b.align = OverlayAlign::End;
        let p = run(&[b]);
        assert!(p[0].lines[0].x + 160.0 <= 400.0 && p[0].cover.left < 300.0);
        // 置中的標題換成兩行：不會只剩一個字。
        let mut title = block(300.0, 50.0, 204.0, 2, "原文原文原文原文", "一二三四五六七八九十甲");
        title.align = OverlayAlign::Center;
        let p = run(&[title]);
        let lengths: Vec<usize> = texts(&p[0]).iter().map(|t| t.chars().count()).collect();
        assert!(lengths.iter().max().unwrap() - lengths.iter().min().unwrap() <= 2, "{lengths:?}");
    }

    #[test]
    fn text_stays_inside_the_captured_area() {
        let mut blocks = [block(700.0, 372.0, 90.0, 1, "原文原文", "一二三四五六七八九十甲乙丙丁戊己庚辛")];
        for align in [OverlayAlign::Start, OverlayAlign::Center, OverlayAlign::End] {
            blocks[0].align = align;
            let c = run(&blocks)[0].cover;
            assert!(c.left >= 0.0 && c.top >= 0.0 && c.right <= 800.0 && c.bottom <= 400.0, "{align:?}：{c:?}");
        }
    }

    #[test]
    fn rows_of_labels_share_one_baseline_and_size() {
        // 同一列基線 100 的兩個英文標籤：一個有往下伸的字母，筆畫比較高。
        let label = |source: &str, em: f32| {
            let i = ink(source);
            let mut b = block(0.0, 100.0 - i.up * em - 3.0, 90.0, 1, source, "標籤");
            b.height = i.height() * em + 6.0;
            b.font_px = i.height() * em;
            b
        };
        let mut blocks = [label("Audio", 20.0), label("Display", 20.8), label("Settings", 32.0)];
        blocks[1].x = 200.0;
        blocks[2].x = 500.0;
        let p = run(&blocks);
        assert_eq!(p[0].size, p[1].size, "量到的字級差一點點：統一");
        assert!((p[0].lines[0].baseline - p[1].lines[0].baseline).abs() < 0.5);
        assert!(near(p[2].size, 32.0));
    }

    #[test]
    fn single_words_shrink_instead_of_breaking() {
        // 「設定」兩個字的位置要放「Settings」：左右都有別的字，下面有空白也不能拆成兩行。
        let mut blocks = [
            block(0.0, 0.0, 42.0, 1, "次へ", "Next"),
            block(60.0, 0.0, 42.0, 1, "設定", "Settings"),
            block(120.0, 0.0, 42.0, 1, "保存", "Save"),
        ];
        for b in &mut blocks {
            b.align = OverlayAlign::Center;
        }
        let p = &layout(&blocks, (800.0, 400.0), 16.0, &measure)[1];
        assert_eq!(texts(p), ["Settings"]);
        assert!(p.size >= 16.0 * 0.8 - 0.05 && p.size < 16.0, "{}", p.size);
        assert!(!overlap(&p.cover, &blocks[0]) && !overlap(&p.cover, &blocks[2]));
        // 再怎麼縮都放不下：截斷，一樣不拆。
        blocks[1].translation = Some("Configuration".into());
        let p = &layout(&blocks, (800.0, 400.0), 16.0, &measure)[1];
        assert!(p.lines.len() == 1 && p.lines[0].text.ends_with('…'), "{:?}", texts(p));
    }

    #[test]
    fn sizes_settle_per_column() {
        // 實際量到的筆畫高：左欄字級 20、右欄 19、說明 16。左右兩欄只差一點，但不是同一種。
        let text = |x: f32, y: f32, ink: f32, source: &str| {
            let mut b = block(x, y, 90.0, 1, source, "標籤");
            (b.height, b.font_px) = (ink + 2.0, ink);
            b
        };
        let sizes = settled_sizes(&[
            text(48.0, 138.0, 20.0, "Gameplay"),
            text(50.0, 250.0, 15.0, "Audio"),
            text(49.0, 306.0, 15.0, "Controls"),
            text(402.0, 126.0, 14.0, "Resolution"),
            text(400.0, 184.0, 14.0, "Window mode"),
            text(401.0, 386.0, 16.0, "Higher settings may reduce performance."),
        ]);
        assert!(sizes[0] == sizes[1] && sizes[1] == sizes[2], "{sizes:?}");
        assert!(sizes[3] == sizes[4] && sizes[3] < sizes[0] && sizes[5] < sizes[3], "{sizes:?}");
    }
}
