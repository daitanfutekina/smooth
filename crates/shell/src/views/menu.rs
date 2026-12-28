//! Right-click menus.
use crate::desktops::{Request, WindowEdit};
use crate::search;
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_core::i18n::tr;
use smooth_core::removal::{self, Remove};
use smooth_core::stash::StashKind;
use smooth_core::{rect, Rect};

struct Item {
    glyph: char,
    label: String,
    act: Act,
    bad: bool,
    checked: Option<bool>,
}
const ROW: f32 = 34.0;
const GAP: f32 = 9.0;
/// Marks a line that only says something.
const QUESTION: char = ' ';
/// Leaves the place of the icon empty.
const NONE: char = '\0';

/// Names what the uninstaller belongs to, which may be more than the app that was clicked.
pub fn question(st: &State, id: &str) -> String {
    let name = match st.app(id).map(|a| &a.remove) {
        Some(Remove::Entry(e)) => removal::title(&st.app_name(id), e),
        _ => st.app_name(id),
    };
    tr("Uninstall {}?").replace("{}", &name)
}
fn items(st: &State, monitor: isize, m: &Menu) -> Vec<Option<Item>> {
    let i = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: false, checked: None });
    let bad = |glyph, label: &str, act| Some(Item { glyph, label: label.into(), act, bad: true, checked: None });
    let jump = || {
        let mut task_items = st.jump_actions.iter().map(|action| i(g::WINDOW, &action.title, Act::Jump(action.clone()))).collect::<Vec<_>>();
        if !task_items.is_empty() {
            task_items.push(None);
        }
        task_items
    };
    match m {
        Menu::App(id) => {
            let t = st.tasks.iter().find(|t| t.id == *id);
            let windows = st.windows_on(id, monitor).len();
            let open = windows > 0;
            let game = id.starts_with("steam:");
            let mut v = jump();
            if open && !game {
                v.push(i(g::ADD, tr("New window"), Act::NewWindow(id.clone())));
            } else if !open {
                v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            }
            if !game {
                v.push(i(g::SHIELD, tr("Run as administrator"), Act::Admin(id.clone())));
            }
            v.extend(search::place(st, id).map(|(glyph, label, act)| i(glyph, label, act)));
            if windows > 1 {
                // The way to them without a mouse to hover with.
                v.push(i(g::APPS, tr("All windows"), Act::Windows(id.clone())));
            }
            v.push(None);
            v.push(if t.is_some_and(|t| t.pinned) { i(g::UNPIN, tr("Unpin from the bar"), Act::Unpin(id.clone())) } else { i(g::PIN, tr("Pin to the bar"), Act::Pin(id.clone())) });
            v.push(if st.cfg.bar.icons.contains_key(id) { i(g::RESTART, tr("Original icon"), Act::ResetIcon(id.clone())) } else { i(g::PICTURE, tr("Change icon…"), Act::ChooseIcon(id.clone())) });
            v.push(i(g::HIDE, tr("Hide from the bar"), Act::HideApp(id.clone())));
            if open {
                v.push(None);
                v.push(i(g::CLOSE, if windows > 1 { tr("Close all windows") } else { tr("Close") }, Act::CloseApp(id.clone())));
                // Explorer is also the desktop.
                if !id.eq_ignore_ascii_case(smooth_core::tasks::EXPLORER) {
                    v.push(bad(g::STOP, tr("End task"), Act::EndTask(id.clone())));
                }
            }
            v
        }
        Menu::StartApp(id) => {
            let [run, pins, gone] = search::with_app(st, id);
            let mut v = jump();
            v.push(i(g::WINDOW, tr("Open"), Act::Launch(id.clone())));
            v.extend(run.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            v.push(None);
            v.extend(pins.into_iter().map(|(glyph, label, act)| i(glyph, label, act)));
            if !gone.is_empty() {
                v.push(None);
                v.extend(gone.into_iter().map(|(glyph, label, act)| bad(glyph, label, act)));
            }
            v
        }
        Menu::Uninstall(id) => {
            // The question comes first, right under the pointer, so a second click hits nothing.
            let first = Item { glyph: QUESTION, label: question(st, id), act: Act::None, bad: false, checked: None };
            vec![Some(first), None, bad(g::DELETE, tr("Uninstall"), Act::Uninstall(id.clone())), i(g::CLOSE, tr("Cancel"), Act::None)]
        }
        Menu::OverviewDesktop(desktop) => {
            let mut v = vec![i(g::EDIT, tr("Rename desktop"), Act::EditDesktopName(*desktop))];
            if st.overview.entries.len() > 1 {
                v.push(bad(g::DELETE, tr("Remove"), Act::Desktop(crate::desktops::Request::Remove(*desktop))));
            }
            v
        }
        Menu::Window(h) => {
            let options = &st.window_options;
            let mut v = vec![i(g::LEFT, tr("Snap left"), Act::SnapWindow(*h, false)), i(g::RIGHT, tr("Snap right"), Act::SnapWindow(*h, true))];
            if options.can_move {
                v.push(i(g::SCREEN, tr("Move to desktop"), Act::Open(What::Menu(Menu::MoveWindow(*h, options.destinations.clone())))));
            }
            if let Some(on) = options.pinned_window {
                let act = Act::Desktop(Request::EditWindow(*h, WindowEdit::PinWindow(!on)));
                v.push(Some(Item { glyph: if on { g::CHECK } else { NONE }, label: tr("Show this window on all desktops").into(), act, bad: false, checked: Some(on) }));
            }
            if let Some(on) = options.pinned_app {
                let act = Act::Desktop(Request::EditWindow(*h, WindowEdit::PinApp(!on)));
                v.push(Some(Item { glyph: if on { g::CHECK } else { NONE }, label: tr("Show windows from this app on all desktops").into(), act, bad: false, checked: Some(on) }));
            }
            v.push(None);
            v.push(bad(g::CLOSE, tr("Close"), Act::CloseWindow(*h)));
            v
        }
        Menu::MoveWindow(h, destinations) => {
            let mut v: Vec<_> = destinations.iter().map(|(id, name)| i(g::SCREEN, name, Act::Desktop(Request::EditWindow(*h, WindowEdit::Move(Some(*id)))))).collect();
            v.push(i(g::ADD, tr("New desktop"), Act::Desktop(Request::EditWindow(*h, WindowEdit::Move(None)))));
            v
        }
        Menu::File(path) => {
            vec![i(g::WINDOW, tr("Open"), Act::Url(path.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(path.clone())), i(g::COPY, tr("Copy the path"), Act::Copy(path.clone()))]
        }
        Menu::Bar => {
            let mut v = vec![];
            if st.update.newer().is_some() {
                v = vec![i(g::DOWNLOAD, tr("Update Smooth"), Act::Open(What::Update)), None];
            }
            v.extend([
                i(g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::General))),
                i(g::APPS, tr("What is on the bar"), Act::Open(What::Settings(Page::Bar))),
                i(g::SCREEN, tr("Desktop overview"), Act::Toggle(What::Overview)),
                None,
                i(g::SPEED, tr("Task Manager"), Act::Url("taskmgr.exe".into())),
                i(g::RESTART, tr("Restart Explorer"), Act::RestartExplorer),
                None,
                i(g::CLOSE, tr("Quit"), Act::Quit),
            ]);
            v
        }
        Menu::Language => {
            let now = st.cfg.general.language.as_str();
            let line = |code: &str, label: &str| {
                let chosen = code.to_string();
                let act = Act::Set(std::rc::Rc::new(move |c: &mut smooth_core::config::Config| c.general.language = chosen.clone()));
                i(if now == code { g::CHECK } else { NONE }, label, act)
            };
            let mut v = vec![line(smooth_core::i18n::AUTO, tr("Auto"))];
            v.extend(smooth_core::i18n::locales().iter().map(|l| line(l.code, l.name())));
            v
        }
        Menu::Power => vec![
            i(g::LOCK, tr("Lock"), Act::Session(Session::Lock)),
            i(g::MOON, tr("Sleep"), Act::Session(Session::Sleep)),
            i(g::SIGN_OUT, tr("Sign out"), Act::Session(Session::SignOut)),
            None,
            i(g::RESTART, tr("Restart"), Act::Session(Session::Restart)),
            i(g::POWER, tr("Shut down"), Act::Session(Session::ShutDown)),
        ],
        Menu::Tray(pid, key) => {
            let (glyph, label) = if st.cfg.bar.tray_pins.contains(key) { (g::UNPIN, tr("Unpin from the bar")) } else { (g::PIN, tr("Pin to the bar")) };
            let mut rows = vec![i(glyph, label, super::quick::toggle_pin(key.clone()))];
            if let Some(pid) = pid {
                rows.push(bad(g::STOP, tr("End task"), Act::EndProcess(*pid)));
            }
            rows
        }
        Menu::Stash(id) => {
            let Some(x) = st.stash.items.iter().find(|i| i.id == *id) else { return vec![] };
            let mut v = vec![
                i(g::PASTE, tr("Paste"), Act::Paste(*id)),
                i(g::COPY, tr("Copy"), Act::StashCopy(*id)),
                i(if x.pinned { g::UNPIN } else { g::PIN }, if x.pinned { tr("Unpin") } else { tr("Keep") }, Act::StashPin(*id)),
                None,
            ];
            match &x.kind {
                StashKind::Files(f) => {
                    if let Some(f) = f.first() {
                        v.push(i(g::WINDOW, tr("Open"), Act::Url(f.clone())));
                        v.push(i(g::FOLDER, tr("Show in folder"), Act::Reveal(f.clone())));
                    }
                }
                StashKind::Text(_) if x.link().is_some() => v.extend(x.link().map(|l| i(g::GLOBE, tr("Open link"), Act::Url(l.into())))),
                StashKind::Image(p) => {
                    v.extend([i(g::WINDOW, tr("Open"), Act::Url(p.clone())), i(g::EDIT, tr("Draw on it"), Act::Edit(p.clone())), i(g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()))])
                }
                _ => {}
            }
            if v.last().is_some_and(|l| l.is_some()) {
                v.push(None);
            }
            v.push(bad(g::DELETE, tr("Delete"), Act::StashDelete(*id)));
            v
        }
    }
}

pub fn size(st: &State, sh: &Shared, ctx: Ctx, m: &Menu) -> (f32, f32) {
    let v = items(st, ctx.monitor, m);
    let w = v.iter().flatten().map(|i| sh.measure(&i.label, 13.0, if i.glyph == QUESTION { 600 } else { 400 }, None).0 - if i.glyph == QUESTION { 28.0 } else { 0.0 });
    let limit = if matches!(m, Menu::Window(_)) { 400.0 } else { 320.0 };
    let w = w.fold(120.0, f32::max).min(limit);
    (w.ceil() + 68.0, (height(&v) + 14.0).min(ctx.h - 24.0))
}

fn height(items: &[Option<Item>]) -> f32 {
    items.iter().map(|i| if i.is_some() { ROW } else { GAP }).sum()
}

pub fn draw(ui: &mut Ui, m: &Menu) {
    let a = ui.p.area().inset(7.0, 7.0);
    let rows = items(ui.st, ui.ctx.monitor, m);
    let h = height(&rows);
    if h > a.h + 1.0 {
        ui.out.body = Some((a, h));
    } else {
        draw_rows(ui, a, rows);
    }
}

pub fn body(ui: &mut Ui, m: &Menu) {
    draw_rows(ui, ui.p.area(), items(ui.st, ui.ctx.monitor, m));
}

fn draw_rows(ui: &mut Ui, mut a: Rect, rows: Vec<Option<Item>>) {
    let c = ui.c;
    for i in rows {
        let Some(i) = i else {
            let r = a.cut_top(GAP);
            ui.p.fill(rect(r.x + 8.0, r.cy() - 0.5, r.w - 16.0, 1.0), 0.0, c.line);
            continue;
        };
        let r = a.cut_top(ROW);
        if i.glyph == QUESTION {
            ui.text(&i.label, r.inset(11.0, 0.0), 13.0, 600, c.text);
            continue;
        }
        let spot = ui.spot(r, &i.label, 11.0, i.act);
        if let Some(on) = i.checked {
            spot.role = Role::Toggle(on);
        }
        let mut q = r.inset(11.0, 0.0);
        let col = if i.bad { c.bad } else { c.text };
        let place = q.cut_left(16.0);
        if i.glyph != NONE {
            ui.p.icon(i.glyph, place, 14.0, if i.bad { c.bad } else { c.dim });
        }
        q.cut_left(12.0);
        ui.text(&i.label, q, 13.0, 400, col);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktops::Entry;

    fn state() -> State {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        State::new(Default::default(), look)
    }

    #[test]
    fn desktop_menu_removes_the_selected_desktop_directly() {
        let mut st = state();
        let [first, second] = [0, 1].map(winvd::get_desktop);
        st.overview.entries = vec![Entry { desktop: first, name: "Work".into(), active: true }, Entry { desktop: second, name: "Personal".into(), active: false }];
        let shown = items(&st, 0, &Menu::OverviewDesktop(second));
        assert_eq!(shown.len(), 2);
        assert!(matches!(shown[1].as_ref().unwrap().act, Act::Desktop(Request::Remove(target)) if target == second));

        st.overview.entries.truncate(1);
        let shown = items(&st, 0, &Menu::OverviewDesktop(first));
        assert_eq!(shown.len(), 1);
        assert!(matches!(shown[0].as_ref().unwrap().act, Act::EditDesktopName(target) if target == first));
    }

    #[test]
    fn window_menu_targets_the_selected_window_and_desktop() {
        let mut st = state();
        let desktop = winvd::get_desktop(2);
        st.window_options.destinations = vec![(desktop, "Work".into())];
        st.window_options.can_move = true;
        st.window_options.pinned_window = Some(false);
        st.window_options.pinned_app = Some(true);
        let rows = items(&st, 0, &Menu::Window(42));
        let rows: Vec<_> = rows.iter().flatten().collect();
        assert!(matches!(rows[0].act, Act::SnapWindow(42, false)));
        assert!(matches!(rows[1].act, Act::SnapWindow(42, true)));
        let Act::Open(What::Menu(m @ Menu::MoveWindow(42, _))) = &rows[2].act else { panic!("Move menu missing") };
        let move_rows = items(&st, 0, m);
        assert!(matches!(move_rows[0].as_ref().unwrap().act, Act::Desktop(Request::EditWindow(42, WindowEdit::Move(Some(target)))) if target == desktop));
        assert!(matches!(move_rows[1].as_ref().unwrap().act, Act::Desktop(Request::EditWindow(42, WindowEdit::Move(None)))));
        assert!(matches!(rows[3].act, Act::Desktop(Request::EditWindow(42, WindowEdit::PinWindow(true)))));
        assert_eq!(rows[3].checked, Some(false));
        assert!(matches!(rows[4].act, Act::Desktop(Request::EditWindow(42, WindowEdit::PinApp(false)))));
        assert_eq!(rows[4].checked, Some(true));
        assert!(matches!(rows[5].act, Act::CloseWindow(42)));
    }

    #[test]
    #[ignore = "requires Opera on the interactive Windows desktop"]
    fn opera_private_window_is_available_from_both_app_menus() {
        let (tx, rx) = std::sync::mpsc::channel();
        smooth_platform::util::thread("test jump list", move || {
            let installed = smooth_platform::apps::installed().into_iter().find(|app| app.name.to_lowercase().contains("opera")).unwrap();
            let actions = smooth_platform::jump_list::actions(&[installed.id.clone(), installed.target.clone()]);
            tx.send((installed, actions)).unwrap();
        });
        let (app, actions) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let mut st = state();
        let id = app.id.clone();
        st.apps.push(app);
        st.jump_actions = actions;
        for menu in [Menu::App(id.clone()), Menu::StartApp(id)] {
            let rows = items(&st, 0, &menu);
            assert!(rows.iter().flatten().any(|item| matches!(&item.act, Act::Jump(action) if action.title == "New private window")));
            assert!(rows.iter().flatten().any(|item| matches!(&item.act, Act::Launch(_))));
        }
    }
}
