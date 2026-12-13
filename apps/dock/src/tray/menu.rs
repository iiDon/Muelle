//! Fork: a tray app's menu opens under its icon in Muelle's bar.
//!
//! Apps place their menu by the icon's spot on the (hidden) Windows taskbar,
//! so it used to pop up at the bottom of the screen. Right after an icon is
//! clicked, this watches for the app's new window that appears in the lower
//! half of a screen and moves it under the bar, next to the pointer. It is
//! moved within a few milliseconds of showing, before its own fade-in ends,
//! so it does not visibly jump.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
            MonitorFromWindow,
        },
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetClassNameW, GetCursorPos, GetWindowRect, GetWindowThreadProcessId,
            IsWindowVisible, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
        },
    },
    core::{BOOL, PWSTR},
};

/// How long after the click a menu may still appear.
const WATCH: Duration = Duration::from_millis(1500);
/// After the first move, how long to keep it there if the app moves it back.
const HOLD: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(4);

/// Watches, on its own short-lived thread, for the menu that the tray app
/// `executable` opens, and moves it under the bar.
pub(super) fn follow(executable: Option<PathBuf>) {
    let program = executable.map(|path| key(&path));
    let _ = std::thread::Builder::new()
        .name("tray-menu".into())
        .spawn(move || watch(program.as_deref()));
}

fn watch(program: Option<&str>) {
    let mut cursor = POINT::default();
    // SAFETY: Plain reads of the pointer position.
    if unsafe { GetCursorPos(&mut cursor) }.is_err() {
        return;
    }
    let Some((_, work)) = monitor_at(cursor) else {
        return;
    };
    let before: HashSet<isize> = visible_windows().into_iter().collect();
    let start = Instant::now();
    let mut moved: Vec<(isize, i32, i32)> = Vec::new();
    let mut first_move: Option<Instant> = None;
    loop {
        let now = Instant::now();
        if now - start > WATCH || first_move.is_some_and(|at| now - at > HOLD) {
            break;
        }
        for handle in visible_windows() {
            let hwnd = HWND(handle as _);
            if let Some(&(_, x, y)) = moved.iter().find(|(h, _, _)| *h == handle) {
                // Electron and others place their menu again; keep it here.
                if let Some(rect) = rect_of(hwnd)
                    && (rect.left != x || rect.top != y)
                    && in_lower_half(hwnd, &rect)
                {
                    place(hwnd, x, y);
                }
                continue;
            }
            if before.contains(&handle) {
                continue;
            }
            let Some(rect) = rect_of(hwnd) else { continue };
            if !in_lower_half(hwnd, &rect) || !(is_menu(hwnd) || owned_by(hwnd, program)) {
                continue;
            }
            let width = rect.right - rect.left;
            let x = (cursor.x - 16).clamp(work.left + 4, (work.right - width - 4).max(work.left));
            let y = work.top + 4;
            place(hwnd, x, y);
            moved.push((handle, x, y));
            first_move.get_or_insert(now);
        }
        std::thread::sleep(POLL);
    }
}

fn place(hwnd: HWND, x: i32, y: i32) {
    // SAFETY: Moves a visible top-level window; size, order and focus kept.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn rect_of(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: Read-only query of a window handle.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
}

/// Whether the window sits in the lower half of its screen, where the
/// hidden taskbar would have put a tray menu.
fn in_lower_half(hwnd: HWND, rect: &RECT) -> bool {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Read-only monitor query.
    if !unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
    {
        return false;
    }
    let screen = info.rcMonitor;
    rect.top >= screen.top + (screen.bottom - screen.top) / 2
}

fn monitor_at(point: POINT) -> Option<(RECT, RECT)> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: Read-only monitor query.
    unsafe { GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
        .then_some((info.rcMonitor, info.rcWork))
}

/// A classic Win32 popup menu (`TrackPopupMenu`).
fn is_menu(hwnd: HWND) -> bool {
    let mut class = [0u16; 16];
    // SAFETY: Bounded buffer.
    let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..len]) == "#32768"
}

fn owned_by(hwnd: HWND, program: Option<&str>) -> bool {
    let Some(program) = program else { return false };
    let mut pid = 0;
    // SAFETY: Query-only process handle; closed below.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        result.is_ok()
            && key(Path::new(&String::from_utf16_lossy(
                &buffer[..len as usize],
            ))) == program
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

fn visible_windows() -> Vec<isize> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the Vec below, alive for the whole enumeration.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                (*(list.0 as *mut Vec<isize>)).push(hwnd.0 as isize);
            }
        }
        BOOL(1)
    }
    let mut list = Vec::new();
    // SAFETY: The callback only pushes into `list`.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut list as isize));
    }
    list
}
