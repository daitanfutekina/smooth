//! Virtual desktop requests run on their own worker because they call into Explorer.
use crate::app::App;
use crate::jobs::{Link, Msg};
use crate::state::{Field, What};
use crate::views::topic;
use smooth_core::{edit::TextBox, i18n::tr};
use std::sync::mpsc::{channel, Sender};
use windows_vd::Win32::Foundation::HWND;
use winvd::Desktop;

#[derive(Clone, Debug)]
pub struct Entry {
    pub desktop: Desktop,
    pub name: String,
    pub active: bool,
}

impl Entry {
    pub fn label(&self, index: usize) -> String {
        if self.name.is_empty() {
            tr("Desktop {}").replace("{}", &(index + 1).to_string())
        } else {
            self.name.clone()
        }
    }
}

#[derive(Clone)]
pub enum Request {
    List,
    Create,
    Switch(Desktop),
    Rename(Desktop, String),
    Remove(Desktop),
    WindowOptions(isize),
    EditWindow(isize, WindowEdit),
}

#[derive(Clone, Debug)]
pub enum WindowEdit {
    Move(Option<Desktop>),
    PinWindow(bool),
    PinApp(bool),
}

#[derive(Default)]
pub struct WindowOptions {
    pub destinations: Vec<(Desktop, String)>,
    pub pinned_window: Option<bool>,
    pub pinned_app: Option<bool>,
    pub can_move: bool,
}

pub enum Reply {
    Listed(Vec<Entry>),
    Switched { same_desktop: bool },
    EditFailed,
    Unavailable,
    WindowOptions(WindowOptions),
    WindowEdited(Result<Option<Vec<Entry>>, winvd::Error>),
}

#[derive(Default)]
pub struct Overview {
    pub entries: Vec<Entry>,
    pub pending: bool,
    pub unavailable: bool,
    pub page: usize,
    pub renaming: Option<Desktop>,
    ticket: u64,
}

impl Overview {
    fn begin(&mut self, request: &Request) -> Option<u64> {
        if matches!(request, Request::List) {
            self.entries.clear();
            self.page = 0;
            self.renaming = None;
        } else if self.pending || self.unavailable {
            return None;
        }
        self.ticket += 1;
        self.pending = true;
        self.unavailable = false;
        Some(self.ticket)
    }

    fn finish(&mut self, ticket: u64, reply: Reply) -> Option<bool> {
        if ticket != self.ticket {
            return None;
        }
        self.pending = false;
        match reply {
            Reply::Listed(entries) => self.entries = entries,
            Reply::Switched { same_desktop } => return Some(same_desktop),
            Reply::EditFailed => {}
            Reply::Unavailable => self.unavailable = true,
            Reply::WindowOptions(_) | Reply::WindowEdited(_) => {}
        }
        None
    }
}

fn list() -> Result<Vec<Entry>, winvd::Error> {
    let active = winvd::get_current_desktop()?.get_id()?;
    winvd::get_desktops()?
        .into_iter()
        .map(|desktop| {
            let id = desktop.get_id()?;
            Ok(Entry { desktop: winvd::get_desktop(id), name: desktop.get_name().unwrap_or_default(), active: id == active })
        })
        .collect()
}

fn fallback(desktops: &[Desktop], target: Desktop) -> Option<Desktop> {
    let index = desktops.iter().position(|desktop| *desktop == target)?;
    if index > 0 { desktops.get(index - 1) } else { desktops.get(1) }.copied()
}

fn window_options(h: isize) -> WindowOptions {
    let hwnd = HWND(h as _);
    let pinned_window = winvd::is_pinned_window(hwnd).ok();
    let pinned_app = winvd::is_pinned_app(hwnd).ok();
    let mut options = WindowOptions { pinned_window, pinned_app, ..Default::default() };
    if pinned_window == Some(true) || pinned_app == Some(true) {
        return options;
    }
    if let (Ok(entries), Ok(home)) = (list(), winvd::get_desktop_by_window(hwnd)) {
        options.can_move = entries.iter().any(|entry| entry.desktop == home);
        if options.can_move {
            options.destinations = entries.iter().enumerate().filter(|(_, entry)| entry.desktop != home).map(|(i, entry)| (entry.desktop, entry.label(i))).collect();
        }
    }
    options
}

fn edit_window(h: isize, edit: WindowEdit) -> Result<(), winvd::Error> {
    let hwnd = HWND(h as _);
    match edit {
        WindowEdit::Move(Some(desktop)) => winvd::move_window_to_desktop(desktop, &hwnd),
        WindowEdit::Move(None) => {
            let home = winvd::get_desktop_by_window(hwnd)?;
            let desktop = winvd::create_desktop()?;
            let moved = winvd::move_window_to_desktop(desktop, &hwnd);
            if moved.is_err() {
                let _ = winvd::remove_desktop(desktop, home);
            }
            moved
        }
        WindowEdit::PinWindow(true) => winvd::pin_window(hwnd),
        WindowEdit::PinWindow(false) => winvd::unpin_window(hwnd),
        WindowEdit::PinApp(true) => winvd::pin_app(hwnd),
        WindowEdit::PinApp(false) => winvd::unpin_app(hwnd),
    }
}

fn perform(request: Request) -> Result<Reply, winvd::Error> {
    match request {
        Request::List => list().map(Reply::Listed),
        Request::Create => {
            winvd::create_desktop()?;
            list().map(Reply::Listed)
        }
        Request::Switch(desktop) => {
            let same_desktop = desktop.get_id()? == winvd::get_current_desktop()?.get_id()?;
            if !same_desktop {
                winvd::switch_desktop(desktop)?;
            }
            Ok(Reply::Switched { same_desktop })
        }
        Request::Rename(desktop, name) => {
            desktop.set_name(&name)?;
            list().map(Reply::Listed)
        }
        Request::Remove(desktop) => {
            let desktops = list()?.into_iter().map(|entry| entry.desktop).collect::<Vec<_>>();
            let next = fallback(&desktops, desktop).ok_or(winvd::Error::DesktopNotFound)?;
            winvd::remove_desktop(desktop, next)?;
            list().map(Reply::Listed)
        }
        Request::WindowOptions(h) => Ok(Reply::WindowOptions(window_options(h))),
        Request::EditWindow(h, edit) => Ok(Reply::WindowEdited(edit_window(h, edit).map(|()| list().ok()))),
    }
}

pub fn worker(link: &Link) -> Sender<(u64, Request)> {
    let (tx, rx) = channel();
    let link = link.clone();
    smooth_platform::util::thread("desktops", move || {
        while let Ok((ticket, request)) = rx.recv() {
            let editing = matches!(request, Request::Rename(..) | Request::Remove(_));
            let reply = perform(request).unwrap_or_else(|e| {
                eprintln!("Virtual desktop overview: {e:?}");
                if editing {
                    Reply::EditFailed
                } else {
                    Reply::Unavailable
                }
            });
            link.send(Msg::Desktops(ticket, reply));
        }
    });
    tx
}

impl App {
    pub fn edit_desktop_name(&mut self, desktop: Desktop) {
        if self.panel() != Some(&What::Overview) || self.st.overview.pending {
            return;
        }
        let overview = &mut self.st.overview;
        let Some((index, entry)) = overview.entries.iter().enumerate().find(|(_, entry)| entry.desktop == desktop) else { return };
        let mut draft = TextBox::new(&entry.label(index));
        draft.select_all();
        overview.renaming = Some(desktop);
        self.st.drafts.insert(Field::DesktopName, draft);
        self.set_field(Some(Field::DesktopName));
        self.dirty |= topic::VIEW;
    }

    pub fn cancel_desktop_name(&mut self) {
        self.st.overview.renaming = None;
        self.set_field(None);
        self.st.drafts.remove(&Field::DesktopName);
        self.dirty |= topic::VIEW;
    }

    pub fn desktop_request(&mut self, request: Request) {
        if let Request::EditWindow(h, _) = request {
            if self.st.wins.iter().any(|w| w.hwnd == h) && self.to.desktops.send((0, request)).is_err() {
                self.say(tr("Desktop overview"), tr("That did not work"));
            }
            return;
        }
        if self.panel() == Some(&What::Overview) {
            if let Some(ticket) = self.st.overview.begin(&request) {
                if self.to.desktops.send((ticket, request)).is_err() {
                    self.st.overview.finish(ticket, Reply::Unavailable);
                }
                self.dirty |= topic::VIEW;
            }
        }
    }

    pub fn window_desktop_edited(&mut self, result: Result<Option<Vec<Entry>>, winvd::Error>) {
        match result {
            Ok(Some(entries)) if self.panel() == Some(&What::Overview) && !self.st.overview.pending => self.st.overview.entries = entries,
            Err(e) => {
                eprintln!("Virtual desktop window: {e:?}");
                self.say(tr("Desktop overview"), tr("That did not work"));
            }
            _ => {}
        }
        self.windows();
        self.dirty |= topic::VIEW;
    }

    pub fn desktops_answered(&mut self, ticket: u64, reply: Reply) {
        if self.panel() == Some(&What::Overview) && ticket == self.st.overview.ticket {
            if matches!(reply, Reply::EditFailed) {
                self.say(tr("Desktop overview"), tr("That did not work"));
            } else if matches!(reply, Reply::Listed(_)) && self.st.overview.renaming.is_some() {
                self.cancel_desktop_name();
            }
            if let Some(same_desktop) = self.st.overview.finish(ticket, reply) {
                self.close(same_desktop);
                self.windows();
            }
            self.dirty |= topic::VIEW;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_ignores_stale_results_and_prevents_double_clicking_create() {
        let mut overview = Overview::default();
        let first = overview.begin(&Request::List).unwrap();
        let reopened = overview.begin(&Request::List).unwrap();
        assert!(overview.finish(first, Reply::Switched { same_desktop: false }).is_none());
        assert!(overview.pending);
        assert!(overview.begin(&Request::Create).is_none());
        overview.finish(reopened, Reply::Listed(vec![]));
        let create = overview.begin(&Request::Create).unwrap();
        assert!(overview.begin(&Request::Create).is_none());
        overview.finish(create, Reply::Unavailable);
        assert!(overview.unavailable);
        assert!(overview.begin(&Request::Create).is_none());
        overview.begin(&Request::List).unwrap();
        assert!(!overview.unavailable);
    }

    #[test]
    fn removal_falls_back_to_a_neighbor_and_protects_the_last_desktop() {
        let [a, b, c, missing] = [0, 1, 2, 3].map(winvd::get_desktop);
        assert_eq!(fallback(&[a, b, c], a), Some(b));
        assert_eq!(fallback(&[a, b, c], b), Some(a));
        assert_eq!(fallback(&[a, b, c], c), Some(b));
        assert_eq!(fallback(&[a, b, c], missing), None);
        assert_eq!(fallback(&[a], a), None);
    }

    #[test]
    fn failed_rename_keeps_the_editor_available_for_retry() {
        let desktop = winvd::get_desktop(0);
        let mut overview = Overview { renaming: Some(desktop), ..Default::default() };
        let rename = Request::Rename(desktop, "Focus".into());
        let ticket = overview.begin(&rename).unwrap();
        assert!(overview.begin(&rename).is_none());
        overview.finish(ticket, Reply::EditFailed);
        assert_eq!(overview.renaming, Some(desktop));
        assert!(overview.begin(&rename).is_some());
    }

    #[test]
    #[ignore = "requires Windows Explorer and creates a temporary virtual desktop and window"]
    fn moves_and_pins_a_temporary_window_using_windows_desktops() {
        use windows::core::w;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        use windows::Win32::UI::WindowsAndMessaging::*;

        let home = winvd::get_current_desktop().unwrap();
        let window = unsafe {
            SetCurrentProcessExplicitAppUserModelID(w!("Smooth.Overview.WindowTest")).unwrap();
            let w = CreateWindowExW(WS_EX_APPWINDOW, w!("STATIC"), w!("Smooth overview temporary test"), WS_OVERLAPPEDWINDOW, 16, 16, 240, 100, None, None, None, None).unwrap();
            let _ = ShowWindow(w, SW_SHOWNOACTIVATE);
            w
        };
        let test_desktop = winvd::create_desktop().unwrap();
        let h = window.0 as isize;
        let hwnd = HWND(window.0);
        let result = || -> winvd::Result<_> {
            let options = window_options(h);
            let has_destination = options.can_move && options.destinations.iter().any(|(id, _)| *id == test_desktop);
            edit_window(h, WindowEdit::Move(Some(test_desktop)))?;
            let moved = winvd::is_window_on_desktop(test_desktop, hwnd)?;
            edit_window(h, WindowEdit::Move(Some(home)))?;
            edit_window(h, WindowEdit::PinWindow(true))?;
            let pinned = window_options(h);
            edit_window(h, WindowEdit::PinWindow(false))?;
            edit_window(h, WindowEdit::PinApp(true))?;
            let pinned_app = window_options(h);
            edit_window(h, WindowEdit::PinApp(false))?;
            Ok((has_destination, moved, pinned, pinned_app))
        };
        let verified = result();
        if verified.is_err() {
            let _ = edit_window(h, WindowEdit::PinWindow(false));
            let _ = edit_window(h, WindowEdit::PinApp(false));
        }
        unsafe { DestroyWindow(window).unwrap() };
        winvd::remove_desktop(test_desktop, home).unwrap();

        let (has_destination, moved, pinned, pinned_app) = verified.unwrap();
        assert!(has_destination && moved);
        assert_eq!(pinned.pinned_window, Some(true));
        assert!(!pinned.can_move);
        assert_eq!(pinned_app.pinned_app, Some(true));
        assert!(!pinned_app.can_move);
        assert_eq!(winvd::get_current_desktop().unwrap(), home);
    }

    #[test]
    #[ignore = "requires the interactive Windows desktop and creates a temporary virtual desktop"]
    fn renames_and_removes_a_temporary_windows_desktop() {
        let before = list().unwrap();
        let original = before.iter().find(|entry| entry.active).unwrap().desktop;
        let created = winvd::create_desktop().unwrap();
        let temp = winvd::get_desktop(created.get_id().unwrap());
        assert!(!before.iter().any(|entry| entry.desktop == temp));

        let renamed = perform(Request::Rename(temp, "Smooth temporary test".into()));
        let removed = perform(Request::Remove(temp));
        if removed.is_err() && list().is_ok_and(|entries| entries.iter().any(|entry| entry.desktop == temp)) {
            winvd::remove_desktop(temp, original).unwrap();
        }
        assert!(matches!(renamed.unwrap(), Reply::Listed(entries) if entries.iter().any(|entry| entry.desktop == temp && entry.name == "Smooth temporary test")));
        assert!(matches!(removed.unwrap(), Reply::Listed(entries) if !entries.iter().any(|entry| entry.desktop == temp)));
        let after = list().unwrap();
        assert_eq!(before.len(), after.len());
        for (before, after) in before.iter().zip(&after) {
            assert_eq!(before.desktop, after.desktop);
            assert_eq!(before.name, after.name);
            assert_eq!(before.active, after.active);
        }
    }
}
