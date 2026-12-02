//! The pitch plot: note grid, fixed playhead, the target (reference or a take, transposed) as note
//! bars with their in-tune corridor and a marker at the playhead, the raw reference dimmed beneath
//! (solid past / dashed ghost ahead), take contours, the live line coloured by deviation band, and
//! phrase score labels. In tune mode, a tuned take's notes as blocks to move, split and select,
//! over the lines of its scale.

use std::collections::VecDeque;

use egui::{
    Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, WidgetType,
};

use super::session::{Pass, Session};
use super::theme;
use crate::feedback::{Band, IN_TUNE_CENTS, NEAR_CENTS, Note};
use crate::pitch::contour::Contour;
use crate::pitch::live::{BRIDGE_GAP_SECS, BRIDGE_SEMITONES, HOP as LIVE_HOP};
use crate::pitch::live_thread::LivePoint;
use crate::pitch::note::{cents_between, hz_to_midi, note_label};
use crate::pitch::tune::{TuneNote, Tuning};
use crate::project::SourceKind;

/// Playhead position as a fraction of the plot width.
pub const PLAYHEAD_FRAC: f32 = 0.35;
pub const MIN_VISIBLE_SECS: f32 = 2.0;
pub const MAX_VISIBLE_SECS: f32 = 120.0;
/// Visible pitch range limits, in semitones.
pub const MIN_SPAN: f32 = 6.0;
pub const MAX_SPAN: f32 = 48.0;
const GUTTER: f32 = 44.0;
const SCORE_LANE: f32 = 22.0;
const TICK_LANE: f32 = 16.0;
/// Height of a note bar, in semitones.
const BAR_ST: f32 = 0.33;
/// Height of a tune-mode note block, in semitones (and at least this many points).
const BLOCK_ST: f32 = 0.6;
const BLOCK_MIN_PX: f32 = 8.0;
/// What stays of other layers' colours in tune mode.
const TUNE_DIM: f32 = 0.35;

pub struct PlotView {
    pub center: f32,
    /// Manual vertical shift (mouse wheel or drag), in semitones.
    pub shift: f32,
    /// Visible pitch range, in semitones.
    pub span: f32,
    /// Visible time, in seconds.
    pub visible_secs: f32,
    recentering: bool,
    fit_requested: bool,
    drag: Option<Drag>,
}

enum Drag {
    /// Ctrl-drag: transposing the target. Offset at the start, accumulated upward pixels.
    Transpose { start_offset: i32, accum: f32 },
    /// Plain drag: moving the view. Playhead at the start, accumulated horizontal pixels.
    Pan { start_frame: i64, accum_x: f32 },
    /// Tune mode, a drag that started on a note: moving notes (indices) from their targets at
    /// the start, by accumulated semitones.
    MoveNotes {
        notes: Vec<usize>,
        start: Vec<f32>,
        accum: f32,
    },
}

/// Where dragged notes land: snapped to the scale, or to the cent with Shift (`free`).
fn moved_targets(
    notes: &[usize],
    start: &[f32],
    accum: f32,
    tuning: &Tuning,
    free: bool,
) -> Vec<(usize, f32)> {
    notes
        .iter()
        .zip(start)
        .map(|(&i, &t)| {
            let to = t + accum;
            let to = if free {
                (to * 100.0).round() / 100.0
            } else {
                tuning.scale.nearest(to) as f32
            };
            (i, to)
        })
        .collect()
}

impl Default for PlotView {
    fn default() -> Self {
        Self {
            center: 60.0,
            shift: 0.0,
            span: 24.0,
            visible_secs: 10.0,
            recentering: false,
            fit_requested: false,
            drag: None,
        }
    }
}

impl PlotView {
    /// `factor` > 1 shows more time.
    pub fn zoom_time(&mut self, factor: f32) {
        self.visible_secs = (self.visible_secs * factor).clamp(MIN_VISIBLE_SECS, MAX_VISIBLE_SECS);
    }

    /// `factor` > 1 shows more semitones.
    pub fn zoom_pitch(&mut self, factor: f32) {
        self.span = (self.span * factor).clamp(MIN_SPAN, MAX_SPAN);
    }

    /// Fits the pitch range to the target visible on the next frame.
    pub fn request_fit(&mut self) {
        self.fit_requested = true;
    }

    /// Song frames visible around `playhead`.
    pub fn window(&self, playhead: i64, rate: u32) -> (i64, i64) {
        let visible = rate as f32 * self.visible_secs;
        (
            playhead - (visible * PLAYHEAD_FRAC) as i64,
            playhead + (visible * (1.0 - PLAYHEAD_FRAC)) as i64,
        )
    }
}

pub struct PlotInput<'a> {
    pub session: Option<&'a Session>,
    pub pass: &'a Pass,
    pub live: &'a VecDeque<LivePoint>,
    /// Song frame the listener hears now.
    pub playhead: i64,
    pub playing: bool,
    /// Whether clicking or dragging may move the playhead (not while recording).
    pub can_seek: bool,
    pub loop_range: Option<(i64, i64)>,
    /// Wall frame of the newest live point (decides whether the voice is current).
    pub wall_now: i64,
    pub rate: u32,
    pub overlay: Option<String>,
    /// Text alternative for screen readers.
    pub summary: String,
    pub tune: Option<TuneView<'a>>,
}

/// Tune mode: the tuned take whose notes are drawn as editable blocks.
pub struct TuneView<'a> {
    pub take: u32,
    pub tuning: &'a Tuning,
    /// The contour of the take it was tuned from (drawn dimmed and dashed).
    pub orig: &'a Contour,
    pub selected: &'a [usize],
    /// Song frames whose new audio is still being rendered.
    pub rendering: Option<(i64, i64)>,
    /// The last render failed.
    pub render_failed: bool,
}

/// A tune-mode gesture on the plot, for the app to apply.
pub enum TuneAction {
    /// Click on a note (`add` with Ctrl), or on empty space (`None`: clear the selection).
    Select { note: Option<usize>, add: bool },
    /// Notes dropped at new targets.
    Move(Vec<(usize, f32)>),
    /// Double-click on a note.
    Split { note: usize, at: i64 },
}

/// What the user asked for on the plot this frame.
#[derive(Default)]
pub struct PlotResponse {
    /// New guide offset (cents), from a Ctrl-drag.
    pub offset: Option<i32>,
    /// Song frame to move the playhead to, from a click, drag or horizontal scroll.
    pub seek: Option<i64>,
    pub tune: Option<TuneAction>,
}

/// A note's pitch as `E4 −23 ¢` (no cents when within half a cent of the note).
fn pitch_label(midi: f32) -> String {
    let n = midi.round() as i32;
    let cents = ((midi - n as f32) * 100.0).round();
    if cents == 0.0 {
        note_label(n)
    } else {
        format!("{} {:+.0} ¢", note_label(n), cents).replace('-', "−")
    }
}

/// Hover readout of a tune note.
fn note_readout(n: &TuneNote) -> String {
    let mut s = format!(
        "{} → {}\ncenter {:.0} % · drift {:.0} %",
        pitch_label(n.sung),
        pitch_label(n.target),
        n.center * 100.0,
        n.drift * 100.0
    );
    if n.manual {
        s.push_str("\nedited by hand");
    }
    s
}

fn tick_label(frames: i64, rate: f32, tenths: bool) -> String {
    let secs = frames as f32 / rate;
    let m = (secs / 60.0).floor();
    let s = secs - m * 60.0;
    if tenths {
        format!("{m:.0}:{s:04.1}")
    } else {
        format!("{m:.0}:{:02.0}", s.floor())
    }
}

pub fn show(ui: &mut Ui, view: &mut PlotView, input: &PlotInput) -> PlotResponse {
    let mut out = PlotResponse::default();
    let size = ui.available_size().max(Vec2::new(200.0, 160.0));
    let (resp, painter) = ui.allocate_painter(size, Sense::click_and_drag());
    let summary = input.summary.clone();
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, &summary));
    let rect = resp.rect;
    painter.rect_filled(rect, 0.0, theme::BG);

    let area = Rect::from_min_max(
        Pos2::new(rect.left() + GUTTER, rect.top() + TICK_LANE),
        Pos2::new(rect.right(), rect.bottom() - SCORE_LANE),
    );
    let rate = input.rate.max(1) as f32;
    let pps = area.width() / view.visible_secs;
    let playhead_x = area.left() + area.width() * PLAYHEAD_FRAC;
    let x_of = |f: i64| playhead_x + (f - input.playhead) as f32 / rate * pps;
    let frame_at = |x: f32| input.playhead + ((x - playhead_x) / pps * rate) as i64;
    let t0 = frame_at(area.left());
    let t1 = frame_at(area.right());
    let session = input.session;
    // Everything but the tuned take recedes in tune mode.
    let dim = if input.tune.is_some() { TUNE_DIM } else { 1.0 };
    let offset = session.map_or(0.0, |s| s.offset());
    let target = session.and_then(|s| s.target());
    // The reference is drawn transposed only when it is what the singer aims at.
    let guide_is_target = session.is_some_and(|s| s.project.manifest.guide.target_take.is_none());

    // Vertical view: follow the visible target, else the singer.
    // Only a current voice counts (the last half second), not stale points from earlier.
    // Stopped, the plot is frozen: the voice neither moves the view nor draws a line.
    let fresh = input.wall_now - input.rate as i64 / 2;
    let last_live = if input.playing {
        input
            .live
            .iter()
            .rev()
            .take_while(|p| p.wall_frame >= fresh)
            .find_map(|p| p.hz)
            .map(hz_to_midi)
    } else {
        None
    };
    let target_range = target.and_then(|c| {
        c.index_range(t0, t1)
            .filter_map(|i| c.voiced(i))
            .map(|h| hz_to_midi(h) + offset / 100.0)
            .fold(None, |r: Option<(f32, f32)>, m| {
                Some(r.map_or((m, m), |(lo, hi)| (lo.min(m), hi.max(m))))
            })
    });
    if std::mem::take(&mut view.fit_requested)
        && let Some((lo, hi)) = target_range
    {
        view.span = (hi - lo + 4.0).clamp(MIN_SPAN, MAX_SPAN);
        view.center = (lo + hi) / 2.0;
        view.shift = 0.0;
        view.recentering = false;
    }
    // Re-centre with hysteresis: start when the content drifts a quarter span off-centre, then
    // glide until it is within half a semitone.
    if let Some(t) = target_range.map(|(lo, hi)| (lo + hi) / 2.0).or(last_live) {
        let d = t - view.center;
        if d.abs() > view.span * 0.25 {
            view.recentering = true;
        }
        if view.recentering {
            view.center += d * 0.15;
            view.recentering = d.abs() > 0.5;
            ui.ctx().request_repaint();
        }
    }

    // Mouse: wheel moves the pitch view, Ctrl+wheel (or pinch) zooms time, horizontal wheel
    // and drag move through the song while stopped, click jumps, Ctrl+drag transposes.
    let row_h = area.height() / view.span;
    let may_move = input.can_seek && !input.playing;
    if resp.hovered() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta()));
        view.shift += scroll.y / 40.0;
        if zoom != 1.0 {
            view.zoom_time(1.0 / zoom);
        }
        if scroll.x != 0.0 && may_move {
            out.seek = Some(frame_at(playhead_x - scroll.x).max(0));
        }
    }
    // Tune mode: which note block (index) is under a point, by the targets drawn this frame.
    let center_now = view.center + view.shift;
    let tune = input.tune.as_ref();
    let block_half = (BLOCK_ST * row_h).max(BLOCK_MIN_PX) / 2.0;
    let drawn_target = |view_drag: &Option<Drag>, i: usize, free: bool| -> f32 {
        let t = tune.unwrap().tuning;
        if let Some(Drag::MoveNotes {
            notes,
            start,
            accum,
        }) = view_drag
            && let Some(k) = notes.iter().position(|&n| n == i)
        {
            return moved_targets(&notes[k..=k], &start[k..=k], *accum, t, free)[0].1;
        }
        t.notes[i].target
    };
    let note_at = |view_drag: &Option<Drag>, p: Pos2| -> Option<usize> {
        let t = tune?.tuning;
        let f = frame_at(p.x);
        let i = t.note_at(f)?;
        let y = area.center().y - (drawn_target(view_drag, i, false) - center_now) * row_h;
        ((p.y - y).abs() <= block_half + 3.0).then_some(i)
    };
    let (shift_held, ctrl_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
    let pointer = resp.interact_pointer_pos();
    let hit = pointer.and_then(|p| note_at(&view.drag, p));
    if resp.double_clicked() {
        match (hit, tune) {
            (Some(note), Some(_)) => {
                out.tune = Some(TuneAction::Split {
                    note,
                    at: frame_at(pointer.unwrap().x),
                })
            }
            _ => view.shift = 0.0,
        }
    } else if resp.clicked() {
        if tune.is_some() {
            out.tune = Some(TuneAction::Select {
                note: hit,
                add: ctrl_held,
            });
        }
        if hit.is_none()
            && input.can_seek
            && let Some(p) = pointer
        {
            out.seek = Some(frame_at(p.x).max(0));
        }
    }
    let session_offset = session.map(|s| s.project.manifest.guide.offset_cents);
    if resp.drag_started() {
        let origin = ui.input(|i| i.pointer.press_origin());
        let on_note = origin.and_then(|p| note_at(&None, p));
        view.drag = match (on_note, ctrl_held, session_offset) {
            (Some(i), _, _) => {
                let (t, sel) = (tune.unwrap().tuning, tune.unwrap().selected);
                // A drag on a selected note moves the whole selection.
                let notes = if sel.contains(&i) {
                    sel.to_vec()
                } else {
                    vec![i]
                };
                Some(Drag::MoveNotes {
                    start: notes.iter().map(|&n| t.notes[n].target).collect(),
                    notes,
                    accum: 0.0,
                })
            }
            (None, true, Some(start_offset)) => Some(Drag::Transpose {
                start_offset,
                accum: 0.0,
            }),
            _ => Some(Drag::Pan {
                start_frame: input.playhead,
                accum_x: 0.0,
            }),
        };
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        match &mut view.drag {
            Some(Drag::MoveNotes { accum, .. }) => *accum -= d.y / row_h,
            // Snapped to semitones, free with Shift.
            Some(Drag::Transpose {
                start_offset,
                accum,
            }) => {
                *accum -= d.y;
                let cents = *accum / row_h * 100.0;
                let delta = if ui.input(|i| i.modifiers.shift) {
                    cents.round() as i32
                } else {
                    (cents / 100.0).round() as i32 * 100
                };
                out.offset = Some(*start_offset + delta).filter(|&n| Some(n) != session_offset);
            }
            Some(Drag::Pan {
                start_frame,
                accum_x,
            }) => {
                view.shift += d.y / row_h;
                *accum_x += d.x;
                if may_move {
                    out.seek = Some((*start_frame - (*accum_x / pps * rate) as i64).max(0));
                }
            }
            None => {}
        }
    }
    if resp.drag_stopped() {
        if let (
            Some(Drag::MoveNotes {
                notes,
                start,
                accum,
            }),
            Some(t),
        ) = (&view.drag, tune)
        {
            let to = moved_targets(notes, start, *accum, t.tuning, shift_held);
            if to.iter().zip(start).any(|((_, a), b)| a != b) {
                out.tune = Some(TuneAction::Move(to));
            }
        }
        view.drag = None;
    }

    let center = view.center + view.shift;
    let y_of = |midi: f32| area.center().y - (midi - center) * row_h;

    // Loop region.
    if let Some((a, b)) = input.loop_range {
        let r = Rect::from_x_y_ranges(
            x_of(a).max(area.left())..=x_of(b).min(area.right()),
            area.y_range(),
        );
        if r.width() > 0.0 {
            painter.rect_filled(r, 0.0, theme::LOOP);
        }
    }

    // Time ticks.
    let tick_secs = [0.5f32, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0]
        .into_iter()
        .find(|s| s * pps >= 70.0)
        .unwrap_or(120.0);
    let tick = (tick_secs * rate) as i64;
    let mut f = t0.max(0).div_euclid(tick) * tick;
    while f <= t1 {
        let x = x_of(f);
        if x >= area.left() {
            painter.line_segment(
                [Pos2::new(x, area.top() - 4.0), Pos2::new(x, area.top())],
                Stroke::new(1.0, theme::GRID_C),
            );
            painter.text(
                Pos2::new(x + 2.0, rect.top() + 1.0),
                Align2::LEFT_TOP,
                tick_label(f, rate, tick_secs < 1.0),
                FontId::monospace(10.0),
                theme::GRID_LABEL,
            );
        }
        f += tick;
    }

    // Grid.
    let target_now = session
        .and_then(|s| s.target_hz_at(input.playhead))
        .map(hz_to_midi);
    let target_row = target_now.map(|m| m.round() as i32);
    let lo = (center - view.span / 2.0).floor() as i32;
    let hi = (center + view.span / 2.0).ceil() as i32;
    let current_row = last_live.map(|m| m.round() as i32);
    for m in lo..=hi {
        let y = y_of(m as f32);
        if current_row == Some(m) {
            let band = Rect::from_center_size(
                Pos2::new(area.center().x, y),
                Vec2::new(area.width(), row_h),
            );
            painter.rect_filled(band, 0.0, theme::CURRENT_ROW);
        }
        let is_c = m.rem_euclid(12) == 0;
        painter.line_segment(
            [Pos2::new(area.left(), y), Pos2::new(area.right(), y)],
            Stroke::new(1.0, if is_c { theme::GRID_C } else { theme::GRID }),
        );
        if is_c || row_h >= 13.0 || current_row == Some(m) || target_row == Some(m) {
            let color = if current_row == Some(m) {
                theme::PLAYHEAD
            } else if target_row == Some(m) {
                theme::TARGET
            } else {
                theme::GRID_LABEL
            };
            painter.text(
                Pos2::new(rect.left() + 6.0, y),
                Align2::LEFT_CENTER,
                note_label(m),
                FontId::monospace(11.0),
                color,
            );
        }
    }

    // Tune mode: the scale's notes as thin rules behind everything, the tonic heavier.
    if let Some(t) = tune {
        let scale = t.tuning.scale;
        for m in lo..=hi {
            if !scale.contains(m) {
                continue;
            }
            let y = y_of(m as f32);
            let tonic = m.rem_euclid(12) == scale.tonic as i32;
            painter.line_segment(
                [Pos2::new(area.left(), y), Pos2::new(area.right(), y)],
                Stroke::new(
                    if tonic { 2.0 } else { 1.0 },
                    theme::GRID_LABEL.gamma_multiply(if tonic { 0.45 } else { 0.25 }),
                ),
            );
        }
    }

    // Step so that contours are drawn with about one point per pixel.
    let step_for = |c: &Contour| ((rate / pps / c.hop.max(1) as f32).floor() as usize).max(1);

    // The target notes in view, transposed.
    let notes: &[Note] = session.map_or(&[], |s| {
        let a = s.notes.partition_point(|n| n.end <= t0);
        let b = s.notes.partition_point(|n| n.start < t1);
        &s.notes[a..b.max(a)]
    });
    let x_span = |n: &Note| {
        (
            x_of(n.start).max(area.left()),
            x_of(n.end).min(area.right()),
        )
    };

    // The corridor to sing in, around each note: near band, then the in-tune band on top.
    for (half, color) in [
        (NEAR_CENTS, theme::BAND_NEAR),
        (IN_TUNE_CENTS, theme::BAND_IN_TUNE),
    ] {
        for n in notes {
            let m = n.midi + offset / 100.0;
            let (a, b) = x_span(n);
            let r = Rect::from_x_y_ranges(a..=b, y_of(m + half / 100.0)..=y_of(m - half / 100.0));
            painter.rect_filled(r, 0.0, color.gamma_multiply(dim));
        }
    }

    if let Some(s) = session {
        let m = &s.project.manifest;
        // The guide voice row's 👁 (with its pitch tools on; off, the contour shows as always).
        let guide = m.source_mix(SourceKind::Vocals);
        let raw_guide = !guide.pitch_tools || guide.show_contour;
        if let Some(r) = &s.reference {
            if guide_is_target && offset != 0.0 {
                // The melody where it is sung, to harmonise against.
                draw_contour(&painter, r, t0, t1, step_for(r), 0.0, &x_of, &y_of, |_| {
                    ContourStyle::Dashed(theme::MELODY, 1.5)
                });
            }
            // Dimmed under the note bars: the detail (vibrato, scoops) without competing.
            if raw_guide {
                draw_contour(
                    &painter,
                    r,
                    t0,
                    t1,
                    step_for(r),
                    if guide_is_target { offset } else { 0.0 },
                    &x_of,
                    &y_of,
                    |f| {
                        if f <= input.playhead {
                            ContourStyle::Solid(theme::CONTOUR_DIM, 1.0)
                        } else {
                            ContourStyle::Dashed(theme::CONTOUR_DIM_GHOST, 1.0)
                        }
                    },
                );
            }
        }
        // A contour drawn like a take's, named where it first shows.
        let labelled = |c: &Contour, name: &str, color: Color32| {
            draw_contour(&painter, c, t0, t1, step_for(c), 0.0, &x_of, &y_of, |_| {
                ContourStyle::Solid(color, 1.5)
            });
            if let Some(i) = c
                .index_range(t0.max(c.start_frame), t1)
                .find(|&i| c.voiced(i).is_some())
            {
                let p = Pos2::new(x_of(c.frame_of(i)), y_of(hz_to_midi(c.hz[i])) - 10.0);
                painter.text(
                    p,
                    Align2::LEFT_BOTTOM,
                    name,
                    FontId::proportional(11.0),
                    color,
                );
            }
        };
        // The backing's pitch line, with its pitch tools on: neutral, not scored, not a target.
        if let Some(c) = &s.backing_contour
            && m.backing_mix.pitch_tools
            && m.backing_mix.show_contour
        {
            labelled(
                c,
                SourceKind::Backing.name(),
                theme::REFERENCE_GHOST.gamma_multiply(dim),
            );
        }
        let tuned_id = tune.map(|t| t.take);
        for t in s
            .takes
            .iter()
            .filter(|t| t.entry.visible && Some(t.entry.id) != tuned_id)
        {
            let color = theme::take_color(t.entry.id).gamma_multiply(dim);
            labelled(&t.contour, &t.entry.name(), color);
        }
    }

    // Note bars: passed part solid (filled with a ✓ once reached), upcoming part dashed.
    for n in notes {
        let m = n.midi + offset / 100.0;
        let (y0, y1) = (y_of(m + BAR_ST / 2.0), y_of(m - BAR_ST / 2.0));
        let (a, b) = x_span(n);
        let split = x_of(input.playhead).clamp(a, b);
        let reached = input.pass.reached.contains(&n.start);
        if split > a {
            let r = Rect::from_x_y_ranges(a..=split, y0..=y1);
            if reached {
                painter.rect_filled(r, 2.0, theme::BAR_REACHED.gamma_multiply(dim));
            } else {
                painter.rect_stroke(
                    r,
                    2.0,
                    Stroke::new(1.5, theme::BAR.gamma_multiply(dim)),
                    egui::StrokeKind::Inside,
                );
            }
        }
        if b > split {
            let (l, r) = (split, b);
            let pts = [
                Pos2::new(l, y0),
                Pos2::new(r, y0),
                Pos2::new(r, y1),
                Pos2::new(l, y1),
                Pos2::new(l, y0),
            ];
            painter.extend(Shape::dashed_line(
                &pts,
                Stroke::new(1.5, theme::BAR_GHOST.gamma_multiply(dim)),
                5.0,
                3.0,
            ));
        }
        if reached && x_of(n.end) <= area.right() {
            painter.text(
                Pos2::new(x_of(n.end) + 2.0, (y0 + y1) / 2.0),
                Align2::LEFT_CENTER,
                "✓",
                FontId::proportional(13.0),
                theme::BAR_REACHED,
            );
        }
    }

    // Tune mode: the original contour dimmed and dashed, the note blocks at their targets (as
    // dragged), the predicted contour through them, selection outlines and hand-edited dots.
    if let (Some(t), Some(s)) = (tune, session)
        && let Some(take) = s.take_index(t.take).map(|i| &s.takes[i])
    {
        let color = theme::take_color(t.take);
        draw_contour(
            &painter,
            t.orig,
            t0,
            t1,
            step_for(t.orig),
            0.0,
            &x_of,
            &y_of,
            |_| ContourStyle::Dashed(color.gamma_multiply(0.45), 1.0),
        );
        let a = t.tuning.notes.partition_point(|n| n.end <= t0);
        let b = t.tuning.notes.partition_point(|n| n.start < t1);
        for i in a..b.max(a) {
            let n = &t.tuning.notes[i];
            let y = y_of(drawn_target(&view.drag, i, shift_held));
            let r = Rect::from_x_y_ranges(
                x_of(n.start).max(area.left())..=x_of(n.end).min(area.right()),
                y - block_half..=y + block_half,
            );
            painter.rect_filled(r, 3.0, color.gamma_multiply(0.55));
            painter.rect_stroke(r, 3.0, Stroke::new(1.0, color), egui::StrokeKind::Inside);
            if t.selected.contains(&i) {
                painter.rect_stroke(
                    r.expand(2.0),
                    4.0,
                    Stroke::new(2.0, theme::PLAYHEAD),
                    egui::StrokeKind::Outside,
                );
            }
            if n.manual && x_of(n.start) >= area.left() {
                painter.circle_filled(Pos2::new(r.left() + 5.0, y), 2.5, theme::PLAYHEAD);
            }
        }
        draw_contour(
            &painter,
            &take.contour,
            t0,
            t1,
            step_for(&take.contour),
            0.0,
            &x_of,
            &y_of,
            |_| ContourStyle::Solid(color, 2.0),
        );
        // Audio still being rendered: a thin underline under that span.
        if let Some((ra, rb)) = t.rendering {
            let (xa, xb) = (x_of(ra).max(area.left()), x_of(rb).min(area.right()));
            if xb > xa {
                let y = area.bottom() - 2.0;
                painter.line_segment(
                    [Pos2::new(xa, y), Pos2::new(xb, y)],
                    Stroke::new(3.0, if t.render_failed { theme::OFF } else { color }),
                );
            }
        }
    }

    // Live line, ending in a dot while the voice is current. Short dropouts inside a held note
    // are bridged (by wall time, so it looks the same at every speed).
    let bridge = (BRIDGE_GAP_SECS * rate) as i64 + LIVE_HOP as i64;
    // Last voiced point: position, pitch, wall frame, and whether a gap followed it.
    let mut prev: Option<(Pos2, f32, i64, bool)> = None;
    let mut dot: Option<(Pos2, Color32)> = None;
    for p in input.live.iter().filter(|_| input.playing) {
        let Some(at) = p.song_frame else {
            prev = None;
            dot = None;
            continue;
        };
        let x = x_of(at);
        let Some(hz) = p.hz.filter(|_| x >= area.left() && x <= area.right()) else {
            if let Some(pr) = &mut prev {
                pr.3 = true;
            }
            dot = None;
            continue;
        };
        let midi = hz_to_midi(hz);
        let pos = Pos2::new(x, y_of(midi));
        let color = session
            .and_then(|s| s.target_hz_at(at))
            .map_or(theme::LIVE_NEUTRAL, |t| {
                theme::band_color(Band::of(cents_between(hz, t)))
            })
            .gamma_multiply(dim);
        let joins = prev.filter(|&(_, m, wall, gap)| {
            if gap {
                p.wall_frame - wall <= bridge && (midi - m).abs() < BRIDGE_SEMITONES
            } else {
                (midi - m).abs() < 3.0
            }
        });
        if let Some((a, ..)) = joins {
            painter.line_segment([a, pos], Stroke::new(3.0, color));
        } else {
            painter.circle_filled(pos, 1.5, color);
        }
        prev = Some((pos, midi, p.wall_frame, false));
        dot = Some((pos, color));
    }
    if let (Some((pos, color)), Some(_)) = (dot, last_live) {
        painter.circle_filled(pos, 5.0, color);
    }

    // Playhead, with the note to sing now.
    painter.line_segment(
        [
            Pos2::new(playhead_x, area.top()),
            Pos2::new(playhead_x, area.bottom()),
        ],
        Stroke::new(1.5, theme::PLAYHEAD),
    );
    if let Some(m) = target_now {
        let y = y_of(m);
        painter.line_segment(
            [
                Pos2::new(playhead_x - 14.0, y),
                Pos2::new(playhead_x + 14.0, y),
            ],
            Stroke::new(3.0, theme::TARGET),
        );
        painter.text(
            Pos2::new(playhead_x + 18.0, y),
            Align2::LEFT_CENTER,
            note_label(m.round() as i32),
            FontId::monospace(12.0),
            theme::TARGET,
        );
    }

    // Phrase scores: current pass in white, visible takes in their colours.
    if let Some(s) = session {
        let lane_y = rect.bottom() - SCORE_LANE / 2.0;
        for ph in s.phrases.iter().filter(|p| p.end > t0 && p.start < t1) {
            let mut items: Vec<(String, Color32)> = Vec::new();
            if let Some(sc) = input
                .pass
                .scores
                .iter()
                .find(|x| x.phrase == *ph)
                .filter(|x| x.cents.is_finite())
            {
                items.push((format!("{:.0} ¢", sc.cents), theme::PLAYHEAD));
            }
            for t in s.takes.iter().filter(|t| t.entry.visible) {
                if let Some(sc) = t.scores.iter().find(|x| x.phrase == *ph) {
                    items.push((format!("{:.0} ¢", sc.cents), theme::take_color(t.entry.id)));
                }
            }
            let mut x = x_of(ph.start).max(area.left() + 2.0);
            for (text, color) in items {
                let g = painter.layout_no_wrap(text, FontId::monospace(11.0), color);
                let w = g.size().x;
                painter.galley(Pos2::new(x, lane_y - g.size().y / 2.0), g, color);
                x += w + 8.0;
            }
            // Phrase extent marker.
            let (a, b) = (
                x_of(ph.start).max(area.left()),
                x_of(ph.end).min(area.right()),
            );
            painter.line_segment(
                [Pos2::new(a, area.bottom()), Pos2::new(b, area.bottom())],
                Stroke::new(2.0, theme::GRID_C),
            );
        }
    }

    // Tune mode readouts: the target next to the cursor while dragging notes, else the hovered
    // note's pitches and amounts.
    if let Some(t) = tune
        && let Some(p) = resp.hover_pos().or(pointer)
    {
        let text = match &view.drag {
            Some(Drag::MoveNotes {
                notes,
                start,
                accum,
            }) => Some(
                moved_targets(&notes[..1], &start[..1], *accum, t.tuning, shift_held)
                    .first()
                    .map_or(String::new(), |&(_, m)| pitch_label(m)),
            ),
            Some(_) => None,
            None => note_at(&None, p).map(|i| note_readout(&t.tuning.notes[i])),
        };
        if let Some(text) = text {
            let g = painter.layout_no_wrap(text, FontId::proportional(12.0), theme::PLAYHEAD);
            let at = Pos2::new(p.x + 14.0, p.y - g.size().y - 8.0);
            let at = Pos2::new(
                at.x.min(area.right() - g.size().x - 6.0),
                at.y.max(area.top() + 2.0),
            );
            painter.rect_filled(
                Rect::from_min_size(at, g.size()).expand(4.0),
                3.0,
                theme::OVERVIEW_BG,
            );
            painter.galley(at, g, theme::PLAYHEAD);
        }
    }

    if let Some(text) = &input.overlay {
        painter.text(
            area.center(),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(16.0),
            theme::PLAYHEAD,
        );
    }
    out
}

enum ContourStyle {
    Solid(Color32, f32),
    Dashed(Color32, f32),
}

#[allow(clippy::too_many_arguments)]
fn draw_contour(
    painter: &egui::Painter,
    c: &Contour,
    t0: i64,
    t1: i64,
    step: usize,
    offset_cents: f32,
    x_of: &dyn Fn(i64) -> f32,
    y_of: &dyn Fn(f32) -> f32,
    style: impl Fn(i64) -> ContourStyle,
) {
    let flush = |pts: &mut Vec<Pos2>, dashed: bool, color: Color32, w: f32| {
        if pts.len() >= 2 {
            if dashed {
                painter.extend(Shape::dashed_line(pts, Stroke::new(w, color), 6.0, 4.0));
            } else {
                painter.add(Shape::line(std::mem::take(pts), Stroke::new(w, color)));
            }
        }
        pts.clear();
    };
    let mut pts: Vec<Pos2> = Vec::new();
    let mut cur: Option<(bool, Color32, f32)> = None;
    let range = c.index_range(t0, t1);
    let mut i = range.start.saturating_sub(1);
    while i < range.end.min(c.len()) {
        let f = c.frame_of(i);
        let (dashed, color, w) = match style(f) {
            ContourStyle::Solid(c, w) => (false, c, w),
            ContourStyle::Dashed(c, w) => (true, c, w),
        };
        match c.voiced(i) {
            Some(hz) => {
                let p = Pos2::new(x_of(f), y_of(hz_to_midi(hz) + offset_cents / 100.0));
                if let Some((d, col, wd)) = cur.filter(|&(d, _, _)| d != dashed) {
                    // Style changes at the playhead: end this run where the next one starts.
                    pts.push(p);
                    flush(&mut pts, d, col, wd);
                }
                pts.push(p);
                cur = Some((dashed, color, w));
            }
            None => {
                if let Some((d, col, wd)) = cur.take() {
                    flush(&mut pts, d, col, wd);
                }
            }
        }
        i += step;
    }
    if let Some((d, col, wd)) = cur {
        flush(&mut pts, d, col, wd);
    }
}
