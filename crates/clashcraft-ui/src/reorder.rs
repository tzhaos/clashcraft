//! Smooth macOS SwiftUI-style FLIP spring drag-and-drop reorder controller for 1D lists and 2D grids.
//!
//! Features:
//! - **Pointer-locked floating card**: preserves exact grab offset (never snaps awkwardly to cursor center),
//!   animates pickup elevation (`lift`), and locks cursor to [`CursorIcon::Grabbing`].
//! - **Live neighbor displacement**: sibling items smoothly glide aside using `dt`-independent
//!   critically-damped exponential interpolation relative to the container origin (zero scroll lag).
//! - **Zero-pop drop settle**: on mouse release, the dropped item glides from its release position
//!   into the target slot with zero layout jump; `Escape` cancels cleanly.

use rustc_hash::FxHashMap;

use egui::{
    Color32, Context, CornerRadius, CursorIcon, Frame, Id, Key, Margin, Order, Painter, Pos2, Rect,
    Shadow, Stroke, StrokeKind, Ui, Vec2,
};

use crate::xcode_theme::XcodeTheme;

const SPRING_SPEED: f32 = 22.0;
const LIFT_SPEED: f32 = 16.0;
const SETTLE_EPSILON: f32 = 0.35;

#[derive(Clone, Debug)]
struct ActiveDrag {
    item_key: String,
    from_idx: usize,
    target_idx: usize,
    grab_offset: Vec2,
    lift: f32,
}

#[derive(Clone, Debug, Default)]
struct ReorderMemory {
    active: Option<ActiveDrag>,
    /// Visual offset of each item relative to `slot_rects[0].min` from the previous frame.
    rel_positions: FxHashMap<String, Vec2>,
    last_time: Option<f64>,
    last_container_w: f32,
}

/// Per-frame solved geometry and commit outcome for a reorderable list or grid.
pub struct ReorderFrame {
    pub active_from: Option<usize>,
    pub target_slot: Option<usize>,
    pub lift: f32,
    pub floating_rect: Option<Rect>,
    pub item_rects: Vec<Rect>,
    pub committed_move: Option<(usize, usize)>,
}

/// Maps logical item `idx` to the visual slot index it should occupy while `from` hovers `target`.
#[must_use]
pub const fn displaced_slot_index(idx: usize, from: usize, target: usize) -> usize {
    if idx == from {
        target
    } else if from < target && idx > from && idx <= target {
        idx - 1
    } else if target < from && idx >= target && idx < from {
        idx + 1
    } else {
        idx
    }
}

fn resolve_hover_target(
    slot_rects: &[Rect],
    current_target: usize,
    probe: Pos2,
    is_grid: bool,
) -> usize {
    if slot_rects.is_empty() {
        return 0;
    }
    if is_grid {
        for (idx, r) in slot_rects.iter().enumerate() {
            let trigger = r.shrink2(Vec2::new(r.width() * 0.14, r.height() * 0.16));
            if trigger.contains(probe) {
                return idx;
            }
        }
        current_target.min(slot_rects.len() - 1)
    } else {
        let mut best = current_target.min(slot_rects.len() - 1);
        for (idx, r) in slot_rects.iter().enumerate() {
            let cy = r.center().y;
            if idx < best && probe.y < cy - 3.0 {
                best = idx;
                break;
            } else if idx > best && probe.y > cy + 3.0 {
                best = idx;
            }
        }
        best
    }
}

/// Advances the FLIP spring simulation for a 1D list or 2D grid of `slot_rects`.
pub fn step_reorder(
    ctx: &Context,
    state_id: Id,
    keys: &[String],
    slot_rects: &[Rect],
    started: Option<(usize, Pos2)>,
    is_grid: bool,
) -> ReorderFrame {
    let n = slot_rects.len().min(keys.len());
    if n == 0 {
        return ReorderFrame {
            active_from: None,
            target_slot: None,
            lift: 0.0,
            floating_rect: None,
            item_rects: Vec::new(),
            committed_move: None,
        };
    }

    let origin = slot_rects[0].min;
    let container_w = slot_rects
        .iter()
        .fold(0.0_f32, |acc, r| acc.max(r.max.x - origin.x));
    let now = ctx.input(|i| i.time);
    let pointer_pos = ctx.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()));
    let released = ctx.input(|i| i.pointer.any_released());
    let canceled = ctx.input(|i| i.key_pressed(Key::Escape));

    let mut mem = ctx.data_mut(|d| d.get_temp::<ReorderMemory>(state_id).unwrap_or_default());
    let dt = mem
        .last_time
        .map_or(1.0 / 60.0, |prev| ((now - prev) as f32).clamp(0.001, 0.05));
    mem.last_time = Some(now);

    if (mem.last_container_w - container_w).abs() > 1.5 {
        mem.rel_positions.clear();
        mem.last_container_w = container_w;
    }

    // Start new drag if requested
    if let Some((start_idx, grab_pos)) = started
        && start_idx < n
        && mem.active.is_none()
    {
        mem.active = Some(ActiveDrag {
            item_key: keys[start_idx].clone(),
            from_idx: start_idx,
            target_idx: start_idx,
            grab_offset: grab_pos - slot_rects[start_idx].min,
            lift: 0.15,
        });
    }

    // Validate active drag still matches keys
    if let Some(ref act) = mem.active
        && (act.from_idx >= n || keys[act.from_idx] != act.item_key)
    {
        mem.active = None;
    }

    let mut committed_move = None;
    let mut floating_rect = None;
    let mut lift_val = 0.0;

    if canceled {
        mem.active = None;
    } else if let Some(mut act) = mem.active.take() {
        act.lift = (act.lift + dt * LIFT_SPEED).clamp(0.0, 1.0);
        let slot_size = slot_rects[act.from_idx].size();
        let cur_min = pointer_pos.map_or(slot_rects[act.from_idx].min, |p| p - act.grab_offset);
        let f_rect = if is_grid {
            Rect::from_min_size(cur_min, slot_size)
        } else {
            // In 1D vertical lists, lock X gently (allow subtle 6px horizontal elastic feel)
            let base_x = slot_rects[act.from_idx].min.x;
            let dx = (cur_min.x - base_x).clamp(-6.0, 6.0);
            Rect::from_min_size(Pos2::new(base_x + dx, cur_min.y), slot_size)
        };
        let probe = if is_grid {
            f_rect.center()
        } else {
            Pos2::new(f_rect.center().x, pointer_pos.map_or(f_rect.center().y, |p| p.y))
        };
        act.target_idx = resolve_hover_target(slot_rects, act.target_idx, probe, is_grid);

        if released {
            // Seed FLIP relative position of the dropped item at its exact floating release coords
            // so on the very next frame it glides smoothly into `slot_rects[target_idx]`!
            mem.rel_positions
                .insert(act.item_key.clone(), f_rect.min - origin);
            if act.from_idx != act.target_idx {
                committed_move = Some((act.from_idx, act.target_idx));
            }
        } else {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
            lift_val = act.lift;
            floating_rect = Some(f_rect);
            mem.active = Some(act);
        }
    }

    let active_pair = mem.active.as_ref().map(|a| (a.from_idx, a.target_idx));
    let blend = 1.0 - (-SPRING_SPEED * dt).exp();
    let mut still_moving = mem.active.is_some();
    let mut item_rects = Vec::with_capacity(n);

    for i in 0..n {
        let dest_slot = active_pair.map_or(i, |(from, target)| displaced_slot_index(i, from, target));
        let desired_rel = slot_rects[dest_slot].min - origin;
        let cur_rel = match mem.rel_positions.get(&keys[i]).copied() {
            Some(prev) => {
                let next = prev + (desired_rel - prev) * blend;
                if (next - desired_rel).length() > SETTLE_EPSILON {
                    still_moving = true;
                    next
                } else {
                    desired_rel
                }
            }
            None => desired_rel,
        };
        if active_pair.is_none_or(|(from, _)| from != i) {
            mem.rel_positions.insert(keys[i].clone(), cur_rel);
        }
        item_rects.push(Rect::from_min_size(origin + cur_rel, slot_rects[i].size()));
    }

    // Prune stale keys
    if mem.rel_positions.len() > n + 4 {
        mem.rel_positions.retain(|k, _| keys.iter().any(|live| live == k));
    }
    ctx.data_mut(|d| d.insert_temp(state_id, mem));

    if still_moving {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    ReorderFrame {
        active_from: active_pair.map(|(from, _)| from),
        target_slot: active_pair.map(|(_, target)| target),
        lift: lift_val,
        floating_rect,
        item_rects,
        committed_move,
    }
}

/// Paints the subtle translucent placeholder slot where the dragged card/row will land.
pub fn paint_drop_placeholder(
    painter: &Painter,
    slot_rect: Rect,
    is_grid: bool,
    theme: &XcodeTheme,
) {
    let r = if is_grid {
        slot_rect.shrink(1.0)
    } else {
        slot_rect.shrink2(Vec2::new(6.0, 4.0))
    };
    let radius = if is_grid { 10 } else { 7 };
    painter.rect(
        r,
        CornerRadius::same(radius),
        theme.accent_soft,
        Stroke::new(1.2, theme.accent.gamma_multiply(0.45)),
        StrokeKind::Inside,
    );
}

/// Renders the lifted floating card/row in an elevated foreground `Area` tracking the pointer.
pub fn show_floating_drag_card(
    ctx: &Context,
    id: Id,
    rect: Rect,
    lift: f32,
    radius: u8,
    theme: &XcodeTheme,
    paint_content: impl FnOnce(&mut Ui, Rect),
) {
    let lifted = rect.expand(1.5 * lift);
    let shadow_alpha = ((if theme.is_dark { 135.0 } else { 46.0 }) * lift.clamp(0.25, 1.0)) as u8;
    let shadow = Shadow {
        offset: [0, (6.0 * lift).round() as i8],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(shadow_alpha),
    };
    egui::Area::new(id)
        .order(Order::Tooltip)
        .interactable(false)
        .movable(false)
        .fade_in(false)
        .fixed_pos(lifted.min)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(theme.popover_bg)
                .stroke(Stroke::new(1.3, theme.accent.gamma_multiply(0.85)))
                .corner_radius(CornerRadius::same(radius))
                .shadow(shadow)
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    let (inner_r, _) =
                        ui.allocate_exact_size(lifted.size(), egui::Sense::hover());
                    paint_content(ui, inner_r);
                });
        });
}

#[cfg(test)]
mod tests {
    use super::{displaced_slot_index, resolve_hover_target};
    use egui::{Pos2, Rect, Vec2};

    #[test]
    fn displaced_slot_mapping_shifts_intervening_neighbors_cleanly() {
        // Dragging 0 -> 2 in [0, 1, 2, 3]: item 1 -> slot 0, item 2 -> slot 1, item 3 -> slot 3
        assert_eq!(displaced_slot_index(0, 0, 2), 2);
        assert_eq!(displaced_slot_index(1, 0, 2), 0);
        assert_eq!(displaced_slot_index(2, 0, 2), 1);
        assert_eq!(displaced_slot_index(3, 0, 2), 3);

        // Dragging 3 -> 1 in [0, 1, 2, 3]: item 0 -> slot 0, item 1 -> slot 2, item 2 -> slot 3
        assert_eq!(displaced_slot_index(0, 3, 1), 0);
        assert_eq!(displaced_slot_index(1, 3, 1), 2);
        assert_eq!(displaced_slot_index(2, 3, 1), 3);
        assert_eq!(displaced_slot_index(3, 3, 1), 1);
    }

    #[test]
    fn hover_target_resolves_1d_and_2d_slots_with_hysteresis() {
        let list_slots = vec![
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(300.0, 60.0)),
            Rect::from_min_size(Pos2::new(0.0, 60.0), Vec2::new(300.0, 60.0)),
            Rect::from_min_size(Pos2::new(0.0, 120.0), Vec2::new(300.0, 60.0)),
        ];
        assert_eq!(resolve_hover_target(&list_slots, 0, Pos2::new(50.0, 95.0), false), 1);
        assert_eq!(resolve_hover_target(&list_slots, 1, Pos2::new(50.0, 160.0), false), 2);

        let grid_slots = vec![
            Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(200.0, 100.0)),
            Rect::from_min_size(Pos2::new(212.0, 0.0), Vec2::new(200.0, 100.0)),
        ];
        assert_eq!(resolve_hover_target(&grid_slots, 0, Pos2::new(310.0, 50.0), true), 1);
        // Near edge gap stays on current target (no jitter)
        assert_eq!(resolve_hover_target(&grid_slots, 0, Pos2::new(206.0, 50.0), true), 0);
    }
}
