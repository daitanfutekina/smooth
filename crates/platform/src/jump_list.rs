//! App-provided commands in the Windows taskbar Jump List.
use crate::util::{take, text};
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Title};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_SHOWNORMAL};

// The documented ICustomDestinationList writes custom lists. This reader shares
// its COM class and lets the shell resolve the app ID and read its own list format.
// ABI: https://github.com/0x5bfa/JumpListManager/blob/master/JumpListManager/COMInterop/IInternalCustomDestinationList.cs
#[interface("507101cd-f6ad-46c8-8e20-eeb9e6bac47f")]
unsafe trait IInternalCustomDestinationList: IUnknown {
    fn set_min_items(&self, count: u32) -> HRESULT;
    fn set_application_id(&self, id: PCWSTR) -> HRESULT;
    fn get_slot_count(&self, count: *mut u32) -> HRESULT;
    fn get_category_count(&self, count: *mut u32) -> HRESULT;
    fn get_category(&self, index: u32, flags: u32, category: *mut Category) -> HRESULT;
    fn delete_category(&self, index: u32, flags: i32) -> HRESULT;
    fn enumerate_category_destinations(&self, index: u32, iid: *const GUID, result: *mut *mut c_void) -> HRESULT;
}

#[repr(C)]
#[derive(Default)]
struct Category {
    kind: u32,
    // A native union holding a pointer or a known category identifier.
    name_or_known: usize,
    items: u32,
    separators: u32,
}

const CUSTOM_CATEGORY: u32 = 0;
const TASKS_CATEGORY: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub title: String,
    target: String,
    arguments: String,
    directory: String,
    show: SHOW_WINDOW_CMD,
}

impl Action {
    pub fn open(&self) -> bool {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(&self.target), &HSTRING::from(&self.arguments), &HSTRING::from(&self.directory), self.show).0 as isize > 32 }
    }
}

/// Try the app's resolved identity before a possible executable-path fallback.
pub fn actions(ids: &[String]) -> Vec<Action> {
    let mut tried = Vec::new();
    for id in ids.iter().filter(|id| !id.is_empty() && !id.starts_with("steam:")) {
        let explicit = unsafe {
            let path = if id.contains(":\\") { id.clone() } else { format!("shell:AppsFolder\\{id}") };
            SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(path), None).ok().and_then(|item| item.GetString(&PKEY_AppUserModel_ID).ok()).map(take).unwrap_or_default()
        };
        for candidate in [id, &explicit] {
            if candidate.is_empty() || tried.iter().any(|prior: &String| prior.eq_ignore_ascii_case(candidate)) {
                continue;
            }
            tried.push(candidate.clone());
            if let Ok(found) = read(candidate) {
                if !found.is_empty() {
                    return found;
                }
            }
        }
    }
    Vec::new()
}

fn read(id: &str) -> Result<Vec<Action>> {
    unsafe {
        let list: IInternalCustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.set_application_id(PCWSTR(HSTRING::from(id).as_ptr())).ok()?;
        let mut count = 0;
        list.get_category_count(&mut count).ok()?;
        let mut tasks = Vec::new();
        let mut destinations = Vec::new();
        for index in 0..count {
            let mut category = Category::default();
            if list.get_category(index, 0, &mut category).is_err() {
                continue;
            }
            let out = match category.kind {
                TASKS_CATEGORY => &mut tasks,
                CUSTOM_CATEGORY => &mut destinations,
                _ => continue,
            };
            let mut collection = std::ptr::null_mut();
            if list.enumerate_category_destinations(index, &IObjectArray::IID, &mut collection).is_err() || collection.is_null() {
                continue;
            }
            let collection = IObjectArray::from_raw(collection);
            for item in 0..collection.GetCount().unwrap_or(0) {
                if let Some(action) = collection.GetAt::<IUnknown>(item).ok().and_then(|object| action(&object)) {
                    out.push(action);
                }
            }
        }
        tasks.extend(destinations);
        Ok(tasks)
    }
}

fn action(object: &IUnknown) -> Option<Action> {
    unsafe {
        if let Ok(link) = object.cast::<IShellLinkW>() {
            let store = object.cast::<IPropertyStore>().ok()?;
            let title = store.GetValue(&PKEY_Title).ok()?.to_string();
            if title.trim().is_empty() {
                return None;
            }
            let mut buf = vec![0; 32768];
            let _ = link.GetPath(&mut buf, std::ptr::null_mut(), 0);
            let mut target = text(&buf);
            if target.is_empty() {
                let pidl = link.GetIDList().ok()?;
                if pidl.is_null() {
                    return None;
                }
                let path = SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING).map(take);
                CoTaskMemFree(Some(pidl.cast()));
                target = path.ok()?;
            }
            buf.fill(0);
            link.GetArguments(&mut buf).ok()?;
            let arguments = text(&buf);
            buf.fill(0);
            let _ = link.GetWorkingDirectory(&mut buf);
            let directory = text(&buf);
            let title = if title.starts_with('@') {
                SHLoadIndirectString(&HSTRING::from(&title), &mut buf, None).ok()?;
                text(&buf)
            } else {
                title
            };
            return Some(Action { title, target, arguments, directory, show: link.GetShowCmd().unwrap_or(SW_SHOWNORMAL) });
        }
        let item = object.cast::<IShellItem>().ok()?;
        let title = item.GetDisplayName(SIGDN_NORMALDISPLAY).map(take).ok()?;
        let target = item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING).map(take).ok()?;
        Some(Action { title, target, arguments: String::new(), directory: String::new(), show: SW_SHOWNORMAL })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    #[test]
    fn shell_link_preserves_its_title_and_arguments() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let target = HSTRING::from(std::env::current_exe().unwrap().as_os_str());
            link.SetPath(&target).unwrap();
            link.SetArguments(w!("--profile \"Two Words\" --private")).unwrap();
            let store: IPropertyStore = link.cast().unwrap();
            store.SetValue(&PKEY_Title, &PROPVARIANT::from("Open private window")).unwrap();
            let item = action(&link.cast().unwrap()).unwrap();
            assert_eq!(item.title, "Open private window");
            assert_eq!(item.arguments, "--profile \"Two Words\" --private");
            assert!(!item.target.is_empty());
        }
    }

    #[test]
    #[ignore = "requires Opera on the interactive Windows desktop"]
    fn installed_opera_provides_a_private_window_task() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap() };
        let mut ids = Vec::new();
        for installed in crate::apps::installed().into_iter().filter(|app| app.name.to_lowercase().contains("opera")) {
            ids.extend([installed.id, installed.target]);
        }
        for win in crate::wins::Lister::default().list().into_iter().filter(|win| win.exe.ends_with("\\opera.exe")) {
            ids.extend([win.aumid, win.exe]);
        }
        let private = actions(&ids).into_iter().find(|a| a.arguments.split_whitespace().any(|arg| matches!(arg, "--private" | "--incognito")));
        assert!(private.is_some(), "Opera private task was absent for known installed or running identities: {ids:?}");
        println!("Opera Jump List command: {}", private.unwrap().title);
    }
}
