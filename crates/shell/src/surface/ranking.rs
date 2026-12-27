//! Each executable keeps one visual as its rank changes. Only rows near the viewport
//! need a drawing surface, but keep every previous rank for rows entering from outside.
use super::Cx;
use crate::ui::Ui;
use crate::views::widgets::{program_row, PROGRAM_ROW};
use smooth_compose::glass::{fade, go, span};
use smooth_compose::Layer;
use smooth_core::Rect;
use smooth_motion::Spring;
use std::collections::HashMap;
use std::time::Duration;
use windows::core::{h, Result};
use windows::UI::Composition::{ContainerVisual, VisualCollection};

#[derive(Default)]
pub(super) struct Rows(HashMap<String, Row>);

struct Row {
    rank: usize,
    layer: Option<Layer>,
}

impl Row {
    fn release(&mut self, kids: &VisualCollection) -> Result<()> {
        if let Some(layer) = self.layer.take() {
            kids.Remove(&layer.visual)?;
        }
        Ok(())
    }
}

impl Rows {
    #[cfg(test)]
    pub(super) fn visual(&self, exe: &str) -> Option<&windows::UI::Composition::SpriteVisual> {
        self.0.get(exe)?.layer.as_ref().map(|layer| &layer.visual)
    }

    pub(super) fn paint(&mut self, cx: &Cx, scroller: &ContainerVisual, area: Rect, scroll: f32, refresh: bool) -> Result<()> {
        let kids = scroller.Children()?;
        let mut old = std::mem::take(&mut self.0);
        let initial = old.is_empty();
        self.0.reserve(cx.st.programs.len());
        let first = (scroll / PROGRAM_ROW).floor() as usize;
        let end = ((scroll + area.h) / PROGRAM_ROW).ceil() as usize;
        let nearby = first.saturating_sub(6)..end + 6;
        let k = cx.scale;
        let y = |i: usize| (i as f32 * PROGRAM_ROW * k).round();
        for (rank, app) in cx.st.programs.iter().enumerate() {
            let (key, row) = old.remove_entry(&app.exe).unwrap_or_else(|| (app.exe.clone(), Row { rank, layer: None }));
            let row = self.0.entry(key).or_insert(row);
            let previous = std::mem::replace(&mut row.rank, rank);
            let leaving = refresh && (first..end).contains(&previous);
            if !nearby.contains(&rank) && !leaving {
                row.release(&kids)?;
                continue;
            }
            let fresh = row.layer.is_none();
            if fresh {
                let layer = cx.gfx.layer()?;
                kids.InsertAtTop(&layer.visual)?;
                row.layer = Some(layer);
            }
            let layer = row.layer.as_ref().unwrap();
            if refresh || fresh || layer.stale() {
                layer.paint(area.w, PROGRAM_ROW, k, |p| {
                    let r = p.area();
                    program_row(&mut Ui::new(p, cx.st, cx.ctx), r, app);
                })?;
            }
            let visual = &layer.visual;
            if previous != rank && !cx.motion.reduced {
                // Start in destination order. Rows entering from far away start just outside the clip.
                let step = rank.saturating_sub(first).min(6);
                let delay = cx.motion.content_in().mul_f32(step as f32 * 0.10);
                let from = y(previous.clamp(first.saturating_sub(1), end));
                // A long jump must not overshoot into the neighbouring row.
                let spring = cx.motion.follow().map(|s| Spring::new(s.omega, 1.0));
                go(visual, h!("Offset.Y"), fresh.then_some(from), y(rank), spring, delay)?;
                // Let the rising row remain legible when two rows pass through each other.
                if rank > previous {
                    let dim = cx.gfx.compositor.CreateScalarKeyFrameAnimation()?;
                    dim.InsertKeyFrame(0.0, 1.0)?;
                    dim.InsertKeyFrame(0.35, 0.32)?;
                    dim.InsertKeyFrame(1.0, 1.0)?;
                    dim.SetDuration(span(cx.motion.content_in().mul_f32(1.6)))?;
                    dim.SetDelayTime(span(delay))?;
                    visual.StartAnimation(h!("Opacity"), &dim)?;
                }
            } else if fresh || previous != rank {
                go(visual, h!("Offset.Y"), None, y(rank), None, Duration::ZERO)?;
                if fresh && refresh && !initial {
                    fade(visual, Some(0.0), 1.0, cx.motion.content_in(), Duration::ZERO)?;
                }
            }
        }
        for mut row in old.into_values() {
            row.release(&kids)?;
        }
        Ok(())
    }
}
