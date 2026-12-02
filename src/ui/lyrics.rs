//! Lyrics display: previous line dimmed, the current line large (sung words highlighted when the
//! file has word timings), the next lines below.

use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, Label, RichText, Ui};

use super::theme;
use crate::lyrics::Lyrics;

/// `size` is the font size of the current line; `ahead` how many upcoming lines to show.
pub fn view(ui: &mut Ui, lyrics: &Lyrics, ms: i64, size: f32, ahead: usize) {
    let cur = lyrics.index_at(ms);
    let line = |i: usize| lyrics.lines.get(i).map(|l| l.text.as_str());
    // Neighbours skip the empty gap markers.
    let sung = |i: &usize| !lyrics.lines[*i].text.is_empty();
    let dim = |ui: &mut Ui, text: &str, size: f32| {
        ui.add(Label::new(RichText::new(text).size(size).color(theme::TEXT_DIM)).wrap());
    };
    ui.vertical_centered(|ui| {
        let prev = cur.and_then(|c| (0..c).rev().find(sung)).and_then(line);
        dim(ui, prev.unwrap_or(" "), size * 0.6);
        match cur.map(|i| &lyrics.lines[i]).filter(|l| !l.text.is_empty()) {
            Some(l) if !l.words.is_empty() => {
                let mut job = LayoutJob::default();
                for (t, w) in &l.words {
                    let color = if *t <= ms {
                        theme::LYRIC_SUNG
                    } else {
                        theme::TARGET
                    };
                    job.append(
                        w,
                        0.0,
                        TextFormat::simple(FontId::proportional(size), color),
                    );
                }
                ui.add(Label::new(job).wrap());
            }
            l => {
                let text = l.map_or("♪", |l| l.text.as_str());
                ui.add(
                    Label::new(RichText::new(text).size(size).strong().color(theme::TARGET)).wrap(),
                );
            }
        }
        let first_next = cur.map_or(0, |i| i + 1);
        let mut next = (first_next..lyrics.lines.len()).filter(sung);
        for _ in 0..ahead {
            dim(ui, next.next().and_then(line).unwrap_or(" "), size * 0.7);
        }
    });
}
