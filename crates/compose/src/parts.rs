//! Small things that move on top of painted content. The compositor runs all of them; once
//! started they cost the program nothing. Sizes are physical pixels.
use crate::gfx::{Gfx, Layer};
use crate::glass::{fade, go, put, scale as scale_visual, single, span, ui_color};
use crate::painter::TextStyle;
use smooth_motion::Spring;
use smooth_shapes::color::Color;
use smooth_shapes::{rect, Rect};
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::UI::Composition::*;
use windows_numerics::{Vector2, Vector3};

fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn v3(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}

/// Move a visual to a place, on a spring or at once.
pub fn glide(v: &impl Interface, x: f32, y: f32, on: Option<Spring>) -> Result<()> {
    let v: Visual = v.cast()?;
    match on {
        Some(s) => {
            go(&v, h!("Offset.X"), None, x, Some(s), Duration::ZERO)?;
            go(&v, h!("Offset.Y"), None, y, Some(s), Duration::ZERO)
        }
        None => {
            v.SetOffset(v3(x, y))?;
            put(&v, h!("Offset.X"), x)?;
            put(&v, h!("Offset.Y"), y)
        }
    }
}

/// Let a visual go on up or down as fast as it was pushed, in pixels per second.
pub fn push(v: &impl Interface, y: f32, speed: f32, s: Spring) -> Result<()> {
    let v: CompositionObject = v.cast()?;
    let a = v.Compositor()?.CreateSpringScalarAnimation()?;
    a.SetDampingRatio(s.zeta)?;
    a.SetPeriod(span(s.period()))?;
    a.SetInitialVelocity(speed)?;
    a.SetFinalValue(&single(y)?)?;
    v.StartAnimation(h!("Offset.Y"), &a)
}

/// A rounded outline or highlight that glides from place to place.
pub struct Frame {
    pub visual: ShapeVisual,
    geo: CompositionRoundedRectangleGeometry,
    shape: CompositionSpriteShape,
    line: f32,
    /// Where it stands, and until when it can be seen if it is on its way out.
    at: Cell<Option<(Rect, Option<Instant>)>>,
}

impl Frame {
    /// `line`: thickness of the outline; 0 for a filled highlight.
    pub fn new(gfx: &Gfx, area: (f32, f32), line: f32, col: Color) -> Result<Frame> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(area.0, area.1))?;
        visual.SetOpacity(0.0)?;
        let geo = c.CreateRoundedRectangleGeometry()?;
        let shape = c.CreateSpriteShapeWithGeometry(&geo)?;
        if line > 0.0 {
            shape.SetStrokeThickness(line)?;
        }
        visual.Shapes()?.Append(&shape)?;
        let f = Frame { visual, geo, shape, line, at: Cell::new(None) };
        f.color(gfx, col)?;
        Ok(f)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        if self.line > 0.0 {
            self.shape.SetStrokeBrush(&b)
        } else {
            self.shape.SetFillBrush(&b)
        }
    }
    pub fn at(&self) -> Option<Rect> {
        self.at.get().filter(|a| a.1.is_none()).map(|a| a.0)
    }
    /// The same, or where it is just fading.
    pub fn seen(&self) -> Option<Rect> {
        self.at.get().filter(|a| a.1.is_none_or(|end| Instant::now() < end)).map(|a| a.0)
    }
    /// Glides when it can be seen, otherwise appears in place.
    pub fn go(&self, r: Rect, radius: f32, on: Option<Spring>, time: Duration) -> Result<()> {
        let (was, shown) = (self.seen(), self.at().is_some());
        self.at.set(Some((r, None)));
        if !shown {
            fade(&self.visual, None, 1.0, time, Duration::ZERO)?;
        }
        if was == Some(r) {
            return Ok(());
        }
        let i = self.line / 2.0;
        let a = r.inset(i, i);
        let q = (radius - i).max(0.0).min(a.w / 2.0).min(a.h / 2.0);
        self.geo.SetCornerRadius(v2(q, q))?;
        match on.filter(|_| was.is_some()) {
            Some(k) => self.shape_to(a, k)?,
            None => {
                self.geo.SetOffset(v2(a.x, a.y))?;
                self.geo.SetSize(v2(a.w, a.h))?;
                Self::parts(a).into_iter().try_for_each(|(n, v)| put(&self.geo, n, v))?;
            }
        }
        Ok(())
    }
    fn shape_to(&self, a: Rect, on: Spring) -> Result<()> {
        Self::parts(a).into_iter().try_for_each(|(n, v)| go(&self.geo, n, None, v, Some(on), Duration::ZERO))
    }
    fn parts(a: Rect) -> [(&'static HSTRING, f32); 4] {
        [(h!("Offset.X"), a.x), (h!("Offset.Y"), a.y), (h!("Size.X"), a.w), (h!("Size.Y"), a.h)]
    }
    /// Draw in by `by` under a finger, and out again with 0.
    pub fn squeeze(&self, by: f32, on: Option<Spring>) -> Result<()> {
        let i = self.line / 2.0 + by;
        match (self.at(), on) {
            (Some(r), Some(s)) => self.shape_to(r.inset(i, i), s),
            _ => Ok(()),
        }
    }
    pub fn hide(&self, time: Duration) -> Result<()> {
        self.hide_after(time, Duration::ZERO)
    }
    /// Wait a little before it fades: on the way over the gap to the next place it should not blink.
    pub fn hide_after(&self, time: Duration, wait: Duration) -> Result<()> {
        let Some((r, end)) = self.at.get() else { return Ok(()) };
        let gone = Instant::now() + wait + time;
        if end.is_some_and(|t| t <= gone) {
            return Ok(());
        }
        self.at.set(Some((r, Some(gone))));
        fade(&self.visual, None, 0.0, time, wait)
    }
}

/// Bars that dance to the music.
pub struct Wave {
    pub visual: ShapeVisual,
    props: CompositionPropertySet,
    shapes: Vec<CompositionSpriteShape>,
}
const BAR: [&HSTRING; 5] = [h!("a"), h!("b"), h!("c"), h!("d"), h!("e")];

impl Wave {
    pub fn new(gfx: &Gfx, r: Rect, col: Color) -> Result<Wave> {
        let c = &gfx.compositor;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        let props = c.CreatePropertySet()?;
        let step = r.w / BAR.len() as f32;
        let w = (step * 0.62).round().max(2.0);
        let mut shapes = vec![];
        for (i, n) in BAR.iter().enumerate() {
            props.InsertScalar(n, 0.0)?;
            let geo = c.CreateRoundedRectangleGeometry()?;
            geo.SetCornerRadius(v2(w / 2.0, w / 2.0))?;
            let x = (i as f32 * step + (step - w) / 2.0).round();
            let tall = format!("({w} + ({} - {w}) * p.{n})", r.h);
            for (name, e) in [(h!("Size"), format!("Vector2({w}, {tall})")), (h!("Offset"), format!("Vector2({x}, ({} - {tall}) / 2)", r.h))] {
                let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
                e.SetReferenceParameter(h!("p"), &props)?;
                geo.StartAnimation(name, &e)?;
            }
            let s = c.CreateSpriteShapeWithGeometry(&geo)?;
            visual.Shapes()?.Append(&s)?;
            shapes.push(s);
        }
        let w = Wave { visual, props, shapes };
        w.color(gfx, col)?;
        Ok(w)
    }
    pub fn color(&self, gfx: &Gfx, col: Color) -> Result<()> {
        let b = gfx.compositor.CreateColorBrushWithColor(ui_color(col))?;
        self.shapes.iter().try_for_each(|s| s.SetFillBrush(&b))
    }
    /// Loudness of each bar, 0–1; it is reached in `time`.
    pub fn set(&self, levels: &[f32; 5], time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        for (n, v) in BAR.iter().zip(levels) {
            let a = c.CreateScalarKeyFrameAnimation()?;
            a.InsertKeyFrameWithEasingFunction(1.0, v.clamp(0.0, 1.0), &c.CreateLinearEasingFunction()?)?;
            a.SetDuration(span(time))?;
            self.props.StartAnimation(n, &a)?;
        }
        Ok(())
    }
}

/// A line of text too long for its place, passing by with soft edges.
pub struct Marquee {
    pub visual: SpriteVisual,
    _text: Layer,
    _mask: Layer,
}
impl Marquee {
    /// `rtl`: the text is read from right to left, so it begins there and passes the other way.
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, text: &str, style: TextStyle, rtl: bool) -> Result<Marquee> {
        let c = &gfx.compositor;
        // The edge where it begins lies before the text, so its first letter is whole at rest.
        const SOFT: f32 = 8.0;
        let r = rect(if rtl { r.x } else { r.x - SOFT * scale }, r.y, r.w + SOFT * scale, r.h);
        let one = gfx.shared.measure(text, style.size, style.weight, None).0.ceil() + 36.0;
        let (w, h) = (r.w / scale, r.h / scale);
        let line = gfx.layer()?;
        line.paint(one + w, h, scale, |p| {
            p.mirror(rtl);
            p.text(text, rect(SOFT, 0.0, one, h), style);
            p.text(text, rect(SOFT + one, 0.0, one, h), style);
        })?;
        let mask = gfx.layer()?;
        mask.paint(w, h, scale, |p| {
            let white = Color::WHITE;
            p.mirror(rtl);
            p.fill_gradient(p.area(), 0.0, &[(0.0, white.alpha(0.0)), (SOFT / w, white), (0.9, white), (1.0, white.alpha(0.0))], true)
        })?;
        let b = c.CreateMaskBrush()?;
        b.SetSource(line.brush())?;
        b.SetMask(mask.brush())?;
        let visual = c.CreateSpriteVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetBrush(&b)?;
        // Rest, pass by, rest again.
        let a = c.CreateScalarKeyFrameAnimation()?;
        let linear = c.CreateLinearEasingFunction()?;
        let (rest, go) = (3.0, one / 32.0);
        let away = -(one * scale).round();
        let (from, to) = if rtl { (away, 0.0) } else { (0.0, away) };
        a.InsertKeyFrame(0.0, from)?;
        a.InsertKeyFrame(rest / (rest + go), from)?;
        a.InsertKeyFrameWithEasingFunction(1.0, to, &linear)?;
        a.SetDuration(span(Duration::from_secs_f32(rest + go)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        line.brush().StartAnimation(h!("Offset.X"), &a)?;
        Ok(Marquee { visual, _text: line, _mask: mask })
    }
}

/// One line of text that gives way to the next: the old one rises and fades while the new one comes up into its place.
pub struct Verse {
    pub visual: ContainerVisual,
    line: Option<Layer>,
    /// The one on its way out, kept until the next takes its turn.
    gone: Option<Layer>,
}
impl Verse {
    pub fn new(gfx: &Gfx, r: Rect) -> Result<Verse> {
        let c = &gfx.compositor;
        let visual = c.CreateContainerVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        Ok(Verse { visual, line: None, gone: None })
    }
    /// `on` and `time` are the way it moves and fades; without a spring the text is simply replaced. `rtl`: as `Painter::mirror`.
    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, gfx: &Rc<Gfx>, scale: f32, text: &str, style: TextStyle, rtl: bool, on: Option<Spring>, time: Duration) -> Result<()> {
        let size = self.visual.Size()?;
        let kids = self.visual.Children()?;
        let new = gfx.layer()?;
        new.paint(size.X / scale, size.Y / scale, scale, |p| {
            p.mirror(rtl);
            p.text(text, p.area(), style)
        })?;
        if let Some(old) = self.gone.take() {
            kids.Remove(&old.visual)?;
        }
        let far = (size.Y * 0.7).round();
        let moves = on.filter(|_| self.line.is_some());
        if let Some(old) = self.line.take() {
            if moves.is_some() {
                go(&old.visual, h!("Offset.Y"), None, -far, moves, Duration::ZERO)?;
                fade(&old.visual, None, 0.0, time, Duration::ZERO)?;
                self.gone = Some(old);
            } else {
                kids.Remove(&old.visual)?;
            }
        }
        kids.InsertAtTop(&new.visual)?;
        if moves.is_some() {
            go(&new.visual, h!("Offset.Y"), Some(far), 0.0, moves, Duration::ZERO)?;
            fade(&new.visual, Some(0.0), 1.0, time, Duration::ZERO)?;
        }
        self.line = Some(new);
        Ok(())
    }
}

/// Let a strip of scrolled content fade out at the edges of its view instead of being cut off.
/// `scroller` moves the strips, `y` is the strip's place on it, `view` and `total` are heights.
pub fn soft_edges(gfx: &Gfx, strip: &Layer, scroller: &Visual, y: f32, view: f32, total: f32, soft: f32) -> Result<()> {
    let c = &gfx.compositor;
    let g = c.CreateLinearGradientBrush()?;
    g.SetMappingMode(CompositionMappingMode::Absolute)?;
    g.SetStartPoint(v2(0.0, 0.0))?;
    g.SetEndPoint(v2(0.0, view))?;
    let expr = |e: String| -> Result<ExpressionAnimation> {
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(e))?;
        e.SetReferenceParameter(h!("s"), scroller)?;
        Ok(e)
    };
    // Nothing fades at an end that has been reached.
    let top = format!("Clamp(-s.Offset.Y, 0, {soft}) / {view}");
    let bottom = format!("1 - Clamp({total} - {view} + s.Offset.Y, 0, {soft}) / {view}");
    for (a, at) in [(0.0, None), (1.0, Some(top)), (1.0, Some(bottom)), (0.0, None)] {
        let last = g.ColorStops()?.Size()? == 3;
        let s = c.CreateColorGradientStopWithOffsetAndColor(last as u8 as f32, ui_color(Color::WHITE.alpha(a)))?;
        if let Some(e) = at {
            s.StartAnimation(h!("Offset"), &expr(e)?)?;
        }
        g.ColorStops()?.Append(&s)?;
    }
    g.StartAnimation(h!("Offset"), &expr(format!("Vector2(0, -s.Offset.Y - {y})"))?)?;
    let b = c.CreateMaskBrush()?;
    b.SetSource(strip.brush())?;
    b.SetMask(&g)?;
    strip.visual.SetBrush(&b)
}

/// The blinking line in a text field.
pub struct Caret {
    pub visual: SpriteVisual,
}
impl Caret {
    pub fn new(gfx: &Gfx, col: Color) -> Result<Caret> {
        let visual = gfx.compositor.CreateSpriteVisual()?;
        visual.SetBrush(&gfx.compositor.CreateColorBrushWithColor(ui_color(col))?)?;
        Ok(Caret { visual })
    }
    /// Every move starts the blink over, so it is always visible while typing.
    pub fn place(&self, r: Rect) -> Result<()> {
        self.visual.SetOffset(v3(r.x.round(), r.y.round()))?;
        self.visual.SetSize(v2(r.w.max(1.0).round(), r.h.round()))?;
        let c = self.visual.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        let step = c.CreateStepEasingFunctionWithStepCount(1)?;
        a.InsertKeyFrame(0.0, 1.0)?;
        a.InsertKeyFrameWithEasingFunction(0.5, 0.0, &step)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 1.0, &step)?;
        a.SetDuration(span(Duration::from_millis(1060)))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        self.visual.StartAnimation(h!("Opacity"), &a)
    }
}

/// How far the pointer reaches: icons near it grow. One per bar.
pub struct Lens {
    pub props: CompositionPropertySet,
}
impl Lens {
    pub fn new(gfx: &Gfx) -> Result<Lens> {
        let props = gfx.compositor.CreatePropertySet()?;
        props.InsertScalar(h!("x"), 0.0)?;
        props.InsertScalar(h!("k"), 0.0)?;
        Ok(Lens { props })
    }
    /// Let a visual centred at `x` (in the lens' coordinates) grow up to `max` times. `down`: the icons stand below each
    /// other, and `x` is a height.
    pub fn attach(&self, v: &Visual, reach: f32, max: f32, down: bool) -> Result<()> {
        let c = v.Compositor()?;
        let d = if down { 'Y' } else { 'X' };
        let near = format!("Max(0, 1 - Abs(this.Target.Offset.{d} + this.Target.Size.{d} / 2 - l.x) / r)");
        let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(format!("Vector3(1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1 + l.k * m * {near} * {near} * (3 - 2 * {near}), 1)")))?;
        e.SetReferenceParameter(h!("l"), &self.props)?;
        e.SetScalarParameter(h!("r"), reach)?;
        e.SetScalarParameter(h!("m"), max - 1.0)?;
        v.StartAnimation(h!("Scale"), &e)
    }
    pub fn follow(&self, x: f32) -> Result<()> {
        self.props.InsertScalar(h!("x"), x)
    }
    /// 1 while the pointer is over the bar, 0 otherwise.
    pub fn strength(&self, k: f32, time: Duration) -> Result<()> {
        let c = self.props.Compositor()?;
        let a = c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrame(1.0, k)?;
        a.SetDuration(span(time.max(Duration::from_millis(1))))?;
        self.props.StartAnimation(h!("k"), &a)
    }
}


/// Timing and layout metrics for one syllable/word in a karaoke lyric line.
#[derive(Clone, Debug, PartialEq)]
pub struct KaraokeWord {
    pub text: String,
    /// Start/end X in logical pixels along the line.
    pub x0: f32,
    pub x1: f32,
    /// Start/end seconds relative to `t = 0` (adjusted by `playback_rate`). May be negative.
    pub start_s: f32,
    pub end_s: f32,
    /// Syllable duration in seconds (adjusted by `playback_rate`), used for AMLL long-tone emphasis.
    pub dur_s: f32,
    pub is_last: bool,
}

/// Specification for a full lyric row (main karaoke line + optional translation/sub line)
/// using SPW Island's AMLL per-word lift/long-tone float and spring row transitions.
#[derive(Clone, Debug, PartialEq)]
pub struct KaraokeSpec {
    /// Changes whenever the visual must rebuild (line switch, seek, play/pause, theme).
    pub key: u64,
    /// Changes only when switching to a different lyric line (drives vertical spring transition).
    pub line_key: u64,
    pub text: String,
    pub style: TextStyle,
    pub highlight: Color,
    /// Optional secondary line (translation or track info) gliding together with the main line.
    pub sub_text: Option<String>,
    pub sub_style: Option<TextStyle>,
    /// Per-word cells; empty for line-synced LRC.
    pub words: Vec<KaraokeWord>,
    /// Initial active X in logical px at `t = 0` (for horizontal auto-scroll).
    pub start_x: f32,
    /// Scroll keyframes `(time_secs, active_x_logical_px)`.
    pub scroll_keyframes: Vec<(f32, f32)>,
    pub playing: bool,
    pub reduced_motion: bool,
}

/// AMLL underdamped springs from SPW Island (`stiffness = 76, damping = sqrt(76) * 1.44`
/// and `stiffness = 90, damping = 18` at `1.45x` time scale).
const LYRIC_Y_SPRING: Spring = Spring::new(12.64, 0.72);
const LYRIC_SCALE_SPRING: Spring = Spring::new(13.76, 0.95);
const LYRIC_FADE: Duration = Duration::from_millis(200);
/// Maximum per-word compositor visuals before falling back to single-layer sweep.
const MAX_WORD_VISUALS: usize = 48;

/// Word-by-word karaoke lyric row driven by Windows.UI.Composition keyframes and springs.
pub struct Karaoke {
    pub visual: ContainerVisual,
    row: ContainerVisual,
    _layers: Vec<Layer>,
}

impl Karaoke {
    pub fn new(gfx: &Rc<Gfx>, r: Rect, scale: f32, spec: &KaraokeSpec) -> Result<Karaoke> {
        let c = &gfx.compositor;
        let (view_w, view_h) = ((r.w / scale).max(1.0), (r.h / scale).max(1.0));
        let has_sub = spec.sub_text.as_deref().is_some_and(|s| !s.is_empty()) && spec.sub_style.is_some();
        let main_y = if has_sub { 3.0 } else { ((view_h - 20.0) / 2.0).max(0.0) };
        let main_h = 20.0f32.min(view_h);
        let sub_y = 21.0f32;
        let sub_h = (view_h - sub_y).max(14.0);

        let text_w = spec
            .words
            .last()
            .map(|w| w.x1)
            .unwrap_or_else(|| gfx.shared.measure(&spec.text, spec.style.size, spec.style.weight, None).0)
            .ceil()
            + 4.0;
        let layer_w = text_w.max(view_w);
        let max_scroll = ((text_w - view_w) * scale).max(0.0);
        // SPW Island horizontal anchor: keep the active word around 65% of the viewport width.
        let scroll_offset = |x_logical: f32| -> f32 {
            if max_scroll <= 0.5 {
                0.0
            } else {
                -((x_logical * scale - r.w * 0.65).clamp(0.0, max_scroll))
            }
        };

        let mut layers: Vec<Layer> = Vec::new();
        let track = c.CreateContainerVisual()?;
        track.SetSize(v2(layer_w * scale, (main_h + 6.0) * scale))?;
        let init_scroll = scroll_offset(spec.start_x);
        track.SetOffset(v3(init_scroll, (main_y - 2.0) * scale))?;

        let feather = (spec.style.size * 0.50 * scale).max(3.0);
        let lift_px = -(spec.style.size * 0.095 * scale);
        let lit_style = TextStyle { color: spec.highlight, ..spec.style };

        if !spec.words.is_empty() && spec.words.len() <= MAX_WORD_VISUALS {
            let amll_ease = c.CreateCubicBezierEasingFunction(v2(0.0, 0.0), v2(0.58, 1.0))?;
            let rise_ease = c.CreateCubicBezierEasingFunction(v2(0.2, 0.4), v2(0.58, 1.0))?;
            let fall_ease = c.CreateCubicBezierEasingFunction(v2(0.3, 0.0), v2(0.58, 1.0))?;
            let linear = c.CreateLinearEasingFunction()?;

            for w in &spec.words {
                let word_w = (w.x1 - w.x0).max(1.0);
                let pad_x = 2.0f32;
                let cell_w = word_w + pad_x * 2.0;
                let cell_h = main_h + 4.0;

                let word_box = c.CreateContainerVisual()?;
                word_box.SetSize(v2(cell_w * scale, cell_h * scale))?;
                word_box.SetCenterPoint(v3(cell_w * scale * 0.5, cell_h * scale * 0.5))?;

                let already_sung = w.end_s <= 0.0;
                let not_started = w.start_s > 0.0;
                let base_y = 2.0 * scale;
                let final_y = if spec.reduced_motion { base_y } else { base_y + lift_px };

                if already_sung {
                    let lit = gfx.layer()?;
                    lit.paint(cell_w, cell_h, scale, |p| {
                        p.text(&w.text, rect(pad_x, 2.0, word_w + 2.0, main_h), lit_style);
                    })?;
                    word_box.Children()?.InsertAtTop(&lit.visual)?;
                    word_box.SetOffset(v3((w.x0 - pad_x) * scale, final_y))?;
                    layers.push(lit);
                } else {
                    let base = gfx.layer()?;
                    base.paint(cell_w, cell_h, scale, |p| {
                        p.text(&w.text, rect(pad_x, 2.0, word_w + 2.0, main_h), spec.style);
                    })?;
                    word_box.Children()?.InsertAtBottom(&base.visual)?;
                    layers.push(base);

                    if spec.playing || !not_started {
                        let lit = gfx.layer()?;
                        lit.paint(cell_w, cell_h, scale, |p| {
                            p.text(&w.text, rect(pad_x, 2.0, word_w + 2.0, main_h), lit_style);
                        })?;

                        let grad = c.CreateLinearGradientBrush()?;
                        grad.SetMappingMode(CompositionMappingMode::Absolute)?;
                        grad.SetStartPoint(v2(0.0, 0.0))?;
                        grad.SetEndPoint(v2(feather, 0.0))?;
                        let s0 = c.CreateColorGradientStopWithOffsetAndColor(0.0, ui_color(Color::WHITE))?;
                        let s1 = c.CreateColorGradientStopWithOffsetAndColor(1.0, ui_color(Color::WHITE.alpha(0.0)))?;
                        grad.ColorStops()?.Append(&s0)?;
                        grad.ColorStops()?.Append(&s1)?;

                        let left_edge = pad_x * scale - feather;
                        let right_edge = (pad_x + word_w) * scale;
                        let frac0 = if not_started {
                            0.0
                        } else {
                            ((-w.start_s) / (w.end_s - w.start_s).max(0.001)).clamp(0.0, 1.0)
                        };
                        let cur_offset = left_edge + frac0 * (right_edge - left_edge);
                        grad.SetOffset(v2(cur_offset, 0.0))?;

                        let mb = c.CreateMaskBrush()?;
                        mb.SetSource(lit.brush())?;
                        mb.SetMask(&grad)?;
                        let lit_vis = c.CreateSpriteVisual()?;
                        lit_vis.SetSize(v2(cell_w * scale, cell_h * scale))?;
                        lit_vis.SetBrush(&mb)?;
                        word_box.Children()?.InsertAtTop(&lit_vis)?;
                        layers.push(lit);

                        if spec.playing {
                            let delay_s = w.start_s.max(0.0);
                            let rem_s = (w.end_s - delay_s).max(0.016);
                            let sweep = c.CreateScalarKeyFrameAnimation()?;
                            sweep.InsertKeyFrame(0.0, cur_offset)?;
                            sweep.InsertKeyFrameWithEasingFunction(1.0, right_edge, &linear)?;
                            sweep.SetDuration(span(Duration::from_secs_f32(rem_s)))?;
                            if delay_s > 0.001 {
                                sweep.SetDelayTime(span(Duration::from_secs_f32(delay_s)))?;
                                sweep.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
                            }
                            grad.StartAnimation(h!("Offset.X"), &sweep)?;
                        }
                    }

                    // Per-word AMLL lift & long-tone float/scale emphasis.
                    let cur_y = if spec.reduced_motion || not_started {
                        base_y
                    } else {
                        let p = ((-w.start_s) / w.dur_s.max(0.36)).clamp(0.0, 1.0);
                        base_y + lift_px * p
                    };
                    word_box.SetOffset(v3((w.x0 - pad_x) * scale, cur_y))?;

                    if spec.playing && !spec.reduced_motion {
                        let delay_s = w.start_s.max(0.0);
                        let motion_dur = w.dur_s.max(0.36);
                        let elapsed_s = (-w.start_s).max(0.0);
                        let rem_motion = (motion_dur - elapsed_s).max(0.06);
                        let long_tone = w.dur_s >= 0.9 || (w.is_last && w.dur_s >= 0.7);

                        let y_anim = c.CreateScalarKeyFrameAnimation()?;
                        y_anim.InsertKeyFrame(0.0, cur_y)?;
                        if long_tone && elapsed_s < motion_dur * 0.45 {
                            let ratio = (w.dur_s / 2.0).min(1.5);
                            let amount = (ratio.sqrt() * 0.65 * if w.is_last { 1.35 } else { 1.0 }).min(1.0);
                            let peak_y = base_y + lift_px * (1.0 + 0.6 * amount);
                            y_anim.InsertKeyFrameWithEasingFunction(0.45, peak_y, &rise_ease)?;
                            y_anim.InsertKeyFrameWithEasingFunction(1.0, final_y, &fall_ease)?;

                            let peak_scale = 1.0 + 0.065 * amount;
                            for prop in [h!("Scale.X"), h!("Scale.Y")] {
                                let sa = c.CreateScalarKeyFrameAnimation()?;
                                sa.InsertKeyFrame(0.0, 1.0)?;
                                sa.InsertKeyFrameWithEasingFunction(0.45, peak_scale, &rise_ease)?;
                                sa.InsertKeyFrameWithEasingFunction(1.0, 1.0, &fall_ease)?;
                                sa.SetDuration(span(Duration::from_secs_f32(rem_motion)))?;
                                if delay_s > 0.001 {
                                    sa.SetDelayTime(span(Duration::from_secs_f32(delay_s)))?;
                                    sa.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
                                }
                                word_box.StartAnimation(prop, &sa)?;
                            }
                        } else {
                            y_anim.InsertKeyFrameWithEasingFunction(1.0, final_y, &amll_ease)?;
                        }
                        y_anim.SetDuration(span(Duration::from_secs_f32(rem_motion)))?;
                        if delay_s > 0.001 {
                            y_anim.SetDelayTime(span(Duration::from_secs_f32(delay_s)))?;
                            y_anim.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
                        }
                        word_box.StartAnimation(h!("Offset.Y"), &y_anim)?;
                    }
                }
                track.Children()?.InsertAtTop(&word_box)?;
            }
        } else {
            // Line-synced LRC (no word timing) or unusually dense line (>48 words): crisp full line.
            let line_layer = gfx.layer()?;
            let draw_style = if spec.words.is_empty() { lit_style } else { spec.style };
            line_layer.paint(layer_w, main_h + 4.0, scale, |p| {
                p.text(&spec.text, rect(0.0, 2.0, layer_w, main_h), draw_style);
            })?;
            track.Children()?.InsertAtTop(&line_layer.visual)?;
            layers.push(line_layer);
        }

        // Smooth horizontal scroll following the active word (or gentle pan for overflowing LRC).
        if spec.playing && max_scroll > 0.5 && !spec.scroll_keyframes.is_empty() {
            let total = spec.scroll_keyframes.last().map(|k| k.0).unwrap_or(0.0);
            if total > 0.005 {
                let glide_ease = c.CreateCubicBezierEasingFunction(v2(0.25, 0.1), v2(0.25, 1.0))?;
                let scroll_anim = c.CreateScalarKeyFrameAnimation()?;
                scroll_anim.InsertKeyFrame(0.0, init_scroll)?;
                let mut last_norm = 0.0f32;
                for &(t, x) in &spec.scroll_keyframes {
                    let norm = (t / total).clamp(0.0, 1.0);
                    if norm <= last_norm + 1e-4 && norm < 1.0 {
                        continue;
                    }
                    let norm = if norm <= last_norm { (last_norm + 1e-4).min(1.0) } else { norm };
                    last_norm = norm;
                    scroll_anim.InsertKeyFrameWithEasingFunction(norm, scroll_offset(x), &glide_ease)?;
                }
                scroll_anim.SetDuration(span(Duration::from_secs_f32(total)))?;
                track.StartAnimation(h!("Offset.X"), &scroll_anim)?;
            }
        }

        let row = c.CreateContainerVisual()?;
        row.SetSize(v2(r.w, r.h))?;
        row.SetCenterPoint(v3(r.w * 0.5, r.h * 0.5))?;
        row.Children()?.InsertAtTop(&track)?;

        if let (Some(sub), Some(sub_style)) = (spec.sub_text.as_deref().filter(|s| !s.is_empty()), spec.sub_style) {
            let sub_layer = gfx.layer()?;
            sub_layer.paint(view_w, sub_h, scale, |p| {
                p.text(sub, rect(0.0, 0.0, view_w, sub_h), sub_style);
            })?;
            sub_layer.visual.SetOffset(v3(0.0, sub_y * scale))?;
            row.Children()?.InsertAtTop(&sub_layer.visual)?;
            layers.push(sub_layer);
        }

        let visual = c.CreateContainerVisual()?;
        visual.SetSize(v2(r.w, r.h))?;
        visual.SetOffset(v3(r.x, r.y))?;
        visual.SetClip(&c.CreateInsetClip()?)?;
        visual.Children()?.InsertAtTop(&row)?;

        Ok(Karaoke { visual, row, _layers: layers })
    }

    /// SPW Island incoming row transition: rises from below with AMLL underdamped spring + scale 0.97→1.0 + fade.
    pub fn enter(&self, scale: f32, reduced: bool) -> Result<()> {
        if reduced {
            return Ok(());
        }
        let h = self.visual.Size().map_or(14.0 * scale, |s| s.Y);
        let travel = (h * 0.55).min(14.0 * scale);
        go(&self.row, h!("Offset.Y"), Some(travel), 0.0, Some(LYRIC_Y_SPRING), Duration::ZERO)?;
        scale_visual(&self.row, Some(0.97), 1.0, Some(LYRIC_SCALE_SPRING), Duration::ZERO)?;
        fade(&self.row, Some(0.0), 1.0, LYRIC_FADE, Duration::ZERO)
    }

    /// SPW Island exiting row transition: glides upward out of the pill + scale 1.0→0.97 + fade out.
    pub fn exit(&self, scale: f32, reduced: bool) -> Result<Duration> {
        if reduced {
            return Ok(Duration::ZERO);
        }
        let h = self.visual.Size().map_or(14.0 * scale, |s| s.Y);
        let travel = (h * 0.55).min(14.0 * scale);
        go(&self.row, h!("Offset.Y"), None, -travel, Some(LYRIC_Y_SPRING), Duration::ZERO)?;
        scale_visual(&self.row, None, 0.97, Some(LYRIC_SCALE_SPRING), Duration::ZERO)?;
        fade(&self.row, None, 0.0, LYRIC_FADE, Duration::ZERO)?;
        Ok(Duration::from_millis(240))
    }
}
