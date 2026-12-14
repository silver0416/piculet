//! 動畫工具：CSS 曲線（cubic-bezier）、時長表、會記住起點的補間（Tween）。
//!
//! 曲線只用 motion.md 定案的：`--ease-out`、`--ease-spring`，以及 CSS 內建的 ease／ease-in-out／ease-in。
//! 注意：GPUI 的 `AnimationElement` 在 debug 會檢查 easing 結果落在 0..=1，`--ease-spring` 會超過 1，
//! 所以 spring 一律用線性的 `Animation`，在 animator 裡自己套 [`ease_spring`]。

use std::time::{Duration, Instant};

use gpui::Rgba;

use super::theme::{self, reduced_motion};

/// 時長表（motion.md）。
pub const SEG_SLIDE: Duration = Duration::from_millis(240);
pub const SWITCH_KNOB: Duration = Duration::from_millis(220);
pub const SWITCH_TRACK: Duration = Duration::from_millis(180);
pub const PILL_SWITCH: Duration = Duration::from_millis(240);
pub const PILL_BOUNCE: Duration = Duration::from_millis(220);
pub const SKELETON_PULSE: Duration = Duration::from_millis(1300);
pub const SPIN: Duration = Duration::from_millis(900);
pub const POP_FADE: Duration = Duration::from_millis(140);
pub const POP_MOVE: Duration = Duration::from_millis(180);
pub const ENTER: Duration = Duration::from_millis(220);
/// 展開、收合（收合略快）。
pub const EXPAND: Duration = Duration::from_millis(220);
pub const COLLAPSE: Duration = Duration::from_millis(180);
/// 滑過、選中的底色與字色漸變。
pub const HOVER: Duration = Duration::from_millis(130);
/// 錄製快捷鍵時的脈動。
pub const RECORD_PULSE: Duration = Duration::from_millis(1600);

/// CSS `cubic-bezier(x1, y1, x2, y2)`：輸入時間比例 0–1，輸出進度（spring 會短暫超過 1）。
#[derive(Clone, Copy, Debug)]
pub struct CubicBezier {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

impl CubicBezier {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    fn curve(a: f32, b: f32, t: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    }

    fn slope(a: f32, b: f32, t: f32) -> f32 {
        let u = 1.0 - t;
        3.0 * u * u * a + 6.0 * u * t * (b - a) + 3.0 * t * t * (1.0 - b)
    }

    pub fn eval(&self, x: f32) -> f32 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        // 先用牛頓法找 x(t) = x，斜率太小時改用二分法。
        let mut t = x;
        for _ in 0..8 {
            let err = Self::curve(self.x1, self.x2, t) - x;
            if err.abs() < 1e-5 {
                return Self::curve(self.y1, self.y2, t);
            }
            let d = Self::slope(self.x1, self.x2, t);
            if d.abs() < 1e-6 {
                break;
            }
            t -= err / d;
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        t = x;
        for _ in 0..40 {
            let v = Self::curve(self.x1, self.x2, t);
            if (v - x).abs() < 1e-5 {
                break;
            }
            if v < x {
                lo = t;
            } else {
                hi = t;
            }
            t = (lo + hi) / 2.0;
        }
        Self::curve(self.y1, self.y2, t)
    }
}

/// `--ease-out: cubic-bezier(0.2, 0.8, 0.2, 1)`：大多數進場、滑動、縮放。
pub const EASE_OUT: CubicBezier = CubicBezier::new(0.2, 0.8, 0.2, 1.0);
/// `--ease-spring: cubic-bezier(0.34, 1.45, 0.64, 1)`：帶回彈（開關圓點、完成彈動）。
pub const EASE_SPRING: CubicBezier = CubicBezier::new(0.34, 1.45, 0.64, 1.0);
/// CSS `ease`：顏色、淡入淡出。
pub const EASE: CubicBezier = CubicBezier::new(0.25, 0.1, 0.25, 1.0);
/// CSS `ease-in-out`：骨架脈動。
pub const EASE_IN_OUT: CubicBezier = CubicBezier::new(0.42, 0.0, 0.58, 1.0);

pub fn ease_out(t: f32) -> f32 {
    EASE_OUT.eval(t)
}

pub fn ease_spring(t: f32) -> f32 {
    EASE_SPRING.eval(t)
}

pub fn ease(t: f32) -> f32 {
    EASE.eval(t)
}

/// 往返 0 → 1 → 0，每半段各自套 ease-in-out。`phase` 是 0–1 的循環位置。
pub fn wave(phase: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    EASE_IN_OUT.eval(if p < 0.5 { p * 2.0 } else { (1.0 - p) * 2.0 })
}

/// 骨架脈動：亮度 1 ↔ 1.45，1.3s ease-in-out 往返。
pub fn pulse_brightness(phase: f32) -> f32 {
    if reduced_motion() { 1.0 } else { 1.0 + 0.45 * wave(phase) }
}

/// 線性內插。
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn lerp_color(a: Rgba, b: Rgba, t: f32) -> Rgba {
    theme::mix(b, a, t)
}

/// 內插含透明度（[`lerp_color`] 一律不透明）：沒有底色的元件滑過時由透明漸變出來。
pub fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba {
        r: lerp(a.r, b.r, t),
        g: lerp(a.g, b.g, t),
        b: lerp(a.b, b.b, t),
        a: lerp(a.a, b.a, t),
    }
}

/// 時長（減少動態效果時為 0）。
pub fn dur(d: Duration) -> Duration {
    if reduced_motion() { Duration::ZERO } else { d.mul_f32(slow_motion()) }
}

/// 自查用：開發版設 `PICULET_SLOW_MOTION=N` 時動畫放慢 N 倍，才截得到中間影格。
#[cfg(debug_assertions)]
fn slow_motion() -> f32 {
    static FACTOR: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *FACTOR.get_or_init(|| {
        std::env::var("PICULET_SLOW_MOTION").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0f32).clamp(1.0, 100.0)
    })
}

#[cfg(not(debug_assertions))]
fn slow_motion() -> f32 {
    1.0
}

/// 從某一刻起經過的比例（0–1），可加延遲。
pub fn progress(since: Instant, delay: Duration, duration: Duration) -> f32 {
    let duration = dur(duration);
    let elapsed = since.elapsed().saturating_sub(dur(delay));
    if duration.is_zero() {
        return 1.0;
    }
    (elapsed.as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

/// 記住「從哪裡到哪裡、何時開始」的數值補間。目標改變時從目前的位置接著走，不會跳。
#[derive(Clone, Debug)]
pub struct Tween {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    curve: CubicBezier,
}

impl Tween {
    pub fn new(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            start: Instant::now(),
            duration: Duration::ZERO,
            curve: EASE_OUT,
        }
    }

    /// 設定新目標；和目前目標相同時不重新開始。
    pub fn set(&mut self, target: f32, duration: Duration, curve: CubicBezier) {
        if (target - self.to).abs() < f32::EPSILON {
            return;
        }
        self.from = self.value();
        self.to = target;
        self.start = Instant::now();
        self.duration = dur(duration);
        self.curve = curve;
    }

    /// 直接跳到某個值（第一次定位、尺寸改變時不播動畫）。
    pub fn jump(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.duration = Duration::ZERO;
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// 這段動畫會經過的最大值（起點與目標取大；曲線不能超出兩端，例如 [`EASE_OUT`]）；沒在動時就是目標值。
    pub fn extent(&self) -> f32 {
        if self.is_animating() { self.from.max(self.to) } else { self.to }
    }

    pub fn value(&self) -> f32 {
        let t = self.t();
        if t >= 1.0 {
            return self.to;
        }
        lerp(self.from, self.to, self.curve.eval(t))
    }

    fn t(&self) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        (self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32()).min(1.0)
    }

    pub fn is_animating(&self) -> bool {
        self.t() < 1.0
    }
}

/// 顏色補間（狀態膠囊換色）。
#[derive(Clone, Debug)]
pub struct ColorTween {
    from: Rgba,
    to: Rgba,
    start: Instant,
    duration: Duration,
}

impl ColorTween {
    pub fn new(c: Rgba) -> Self {
        Self {
            from: c,
            to: c,
            start: Instant::now(),
            duration: Duration::ZERO,
        }
    }

    pub fn set(&mut self, c: Rgba, duration: Duration) {
        if c == self.to {
            return;
        }
        self.from = self.value();
        self.to = c;
        self.start = Instant::now();
        self.duration = dur(duration);
    }

    pub fn value(&self) -> Rgba {
        if self.duration.is_zero() {
            return self.to;
        }
        let t = (self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32()).min(1.0);
        lerp_color(self.from, self.to, ease(t))
    }

    pub fn is_animating(&self) -> bool {
        !self.duration.is_zero() && self.start.elapsed() < self.duration
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bezier_endpoints() {
        for c in [EASE_OUT, EASE_SPRING, EASE, EASE_IN_OUT] {
            assert_eq!(c.eval(0.0), 0.0);
            assert_eq!(c.eval(1.0), 1.0);
        }
    }

    #[test]
    fn ease_out_is_monotonic_and_bounded() {
        let mut last = 0.0;
        for i in 0..=100 {
            let v = EASE_OUT.eval(i as f32 / 100.0);
            assert!(v >= last - 1e-4);
            assert!((0.0..=1.0001).contains(&v));
            last = v;
        }
    }

    #[test]
    fn spring_overshoots() {
        let max = (0..=100).map(|i| EASE_SPRING.eval(i as f32 / 100.0)).fold(0.0, f32::max);
        assert!(max > 1.05, "spring 應該超過 1：{max}");
    }

    #[test]
    fn ease_in_out_symmetric() {
        assert!((EASE_IN_OUT.eval(0.5) - 0.5).abs() < 1e-3);
    }
}
