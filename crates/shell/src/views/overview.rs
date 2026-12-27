//! Window previews and the controls for the real Windows virtual desktops.
use super::switcher::{cell, fit_grid, window_tile};
use crate::desktops::Request;
use crate::state::{Act, Field, Menu, What};
use crate::ui::*;
use smooth_core::{i18n::tr, rect};

const PAD: f32 = 16.0;
const STRIP_ROW: f32 = 52.0;

pub fn size(ctx: Ctx) -> (f32, f32) {
    ((ctx.w * 0.88).min(1040.0), (ctx.h * 0.75).min(590.0))
}

fn desktop_columns(width: f32, count: usize) -> usize {
    ((width / 152.0) as usize).clamp(1, count.max(1))
}

fn window_capacity(width: f32, height: f32) -> usize {
    ((width / 154.0) as usize).clamp(1, 6) * ((height / 106.0) as usize).max(1)
}

pub fn draw(ui: &mut Ui) {
    let c = ui.c;
    let mut area = ui.p.area().inset(PAD, PAD);
    let mut head = area.cut_top(32.0);
    let close = head.cut_right(34.0);
    ui.icon_button(close, g::CLOSE, tr("Close"), Act::Close);
    let overview = &ui.st.overview;
    if overview.unavailable {
        ui.right(tr("Not available"), head.cut_right(140.0), 12.0, 400, c.dim);
    }
    head.cut_right(8.0);
    area.cut_top(8.0);

    if overview.entries.is_empty() {
        area.cut_bottom(STRIP_ROW);
    } else {
        let count = overview.entries.len() + 1;
        let rows = count.div_ceil(desktop_columns(area.w, count)) as f32;
        let strip = area.cut_bottom(STRIP_ROW * rows.min(2.0));
        ui.out.body = Some((strip, STRIP_ROW * rows));
    }
    area.cut_bottom(12.0);

    let rename = overview.renaming.is_some().then(|| area.cut_top(42.0));
    let capacity = window_capacity(area.w, area.h);
    let pages = ui.st.wins.len().div_ceil(capacity).max(1);
    let page = overview.page.min(pages - 1);
    if pages > 1 {
        let next = head.cut_right(30.0);
        if page + 1 < pages {
            ui.icon_button(next, g::RIGHT, tr("Next"), Act::OverviewPage(page + 1));
        }
        ui.center(&format!("{} / {pages}", page + 1), head.cut_right(64.0), 12.0, 400, c.dim);
        let previous = head.cut_right(30.0);
        if page > 0 {
            ui.icon_button(previous, g::LEFT, tr("Previous"), Act::OverviewPage(page - 1));
        }
    }
    ui.text(tr("Desktop overview"), head.inset(4.0, 0.0), 17.0, 600, c.text);

    if let Some(rename) = rename {
        let mut row = rename.inset(4.0, 3.0);
        let cancel = row.cut_right(82.0);
        row.cut_right(6.0);
        let save = row.cut_right(82.0);
        row.cut_right(6.0);
        ui.field(row, Field::DesktopName, tr("Rename desktop"), None, 14.0);
        ui.button(cancel, None, tr("Cancel"), Kind::Normal, Act::CancelDesktopName);
        let act = if overview.pending { Act::None } else { Act::Submit(Field::DesktopName) };
        ui.button(save, None, tr("Save"), if matches!(act, Act::None) { Kind::Normal } else { Kind::Primary }, act);
    }

    let wins = &ui.st.wins[page * capacity..((page + 1) * capacity).min(ui.st.wins.len())];
    if wins.is_empty() {
        ui.empty(area, g::WINDOW, tr("No windows"), "");
        return;
    }
    let (cols, w, h) = fit_grid(wins.len(), (area.w, area.h));
    let left = area.cx() - cols as f32 * w / 2.0;
    let top = area.cy() - wins.len().div_ceil(cols) as f32 * h / 2.0;
    for (i, win) in wins.iter().enumerate() {
        let (x, y) = cell(i, wins.len(), cols);
        window_tile(ui, win, rect(left + x * w, top + y * h, w, h).inset(4.0, 4.0), None, None);
    }
}

pub fn body(ui: &mut Ui) {
    let overview = &ui.st.overview;
    let area = ui.p.area();
    let count = overview.entries.len() + 1;
    let cols = desktop_columns(area.w, count);
    let width = (area.w / cols as f32).min(184.0);
    let left = area.cx() - cols as f32 * width / 2.0;
    let enabled = !overview.pending && !overview.unavailable && overview.renaming.is_none();
    for i in 0..count {
        let (x, y) = cell(i, count, cols);
        let mut r = rect(left + x * width, area.y + y * STRIP_ROW, width, STRIP_ROW).inset(4.0, 4.0);
        if let Some(entry) = overview.entries.get(i) {
            let label = entry.label(i);
            let act = if enabled { Act::Desktop(Request::Switch(entry.desktop)) } else { Act::None };
            let options = r.cut_right(30.0);
            let menu = if enabled { Act::Open(What::Menu(Menu::OverviewDesktop(entry.desktop))) } else { Act::None };
            let spot = ui.button(r, Some(g::SCREEN), &label, if entry.active { Kind::Primary } else { Kind::Normal }, act);
            spot.role = Role::Radio(entry.active);
            spot.tip = Some(label);
            spot.alt = menu.clone();
            ui.icon_button(options, g::MORE, tr("Desktop options"), menu);
        } else {
            let act = if enabled { Act::Desktop(Request::Create) } else { Act::None };
            ui.button(r, Some(g::ADD), tr("New desktop"), Kind::Normal, act);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_cards_wrap_and_leave_room_for_the_new_desktop_button() {
        assert_eq!(desktop_columns(280.0, 3), 1);
        assert_eq!(desktop_columns(640.0, 3), 3);
        let cols = desktop_columns(640.0, 10);
        assert_eq!(cols, 4);
        assert_eq!(cell(9, 10, cols), (2.0, 2.0));
    }

    #[test]
    fn a_full_page_keeps_the_window_preview_bounds_positive() {
        for (w, h) in [(600.0, 220.0), (960.0, 480.0), (300.0, 130.0)] {
            let (cols, tw, th) = fit_grid(window_capacity(w, h), (w, h));
            assert!(cols > 0 && tw > 30.0 && th > 45.0);
        }
    }
}
