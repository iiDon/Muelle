//! Fork: screen brightness for Quick Settings, one slider per screen.
//!
//! External monitors are set over DDC/CI (the monitor cable), as monitor
//! utilities do. Monitor calls are slow (tens of milliseconds each), so they
//! all run on one worker thread; the UI only reads a cache and queues the
//! latest value, so a drag never stutters.
use std::{
    collections::HashMap,
    sync::{
        Mutex, OnceLock,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
            DISPLAYCONFIG_TARGET_DEVICE_NAME, DestroyPhysicalMonitor, DisplayConfigGetDeviceInfo,
            GetDisplayConfigBufferSizes, GetMonitorBrightness,
            GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
            PHYSICAL_MONITOR, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig, SetMonitorBrightness,
        },
        Foundation::{HANDLE, HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        UI::WindowsAndMessaging::PostMessageW,
    },
    core::BOOL,
};

/// One screen whose brightness can be set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Display {
    /// The monitor's model name (`VG27AQ1A`), or `Display N`.
    pub name: String,
    pub percent: u8,
}

enum Job {
    /// Reads the screens again, then posts `message` to `window`.
    Refresh(Option<(isize, u32)>),
    Set(usize, u8),
}

struct Screen {
    handle: HANDLE,
    min: u32,
    max: u32,
}

static CACHE: Mutex<Vec<Display>> = Mutex::new(Vec::new());
static WORKER: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

/// The screens as last read, left to right. Empty until the first read.
#[must_use]
pub fn displays() -> Vec<Display> {
    CACHE.lock().map(|cache| cache.clone()).unwrap_or_default()
}

/// Reads the screens again in the background; `notify` gets a message
/// posted when done.
pub fn refresh(notify: Option<(isize, u32)>) {
    send(Job::Refresh(notify));
}

/// Sets screen `index` to `percent`. The cache changes at once.
pub fn set(index: usize, percent: u8) {
    if let Ok(mut cache) = CACHE.lock()
        && let Some(display) = cache.get_mut(index)
    {
        display.percent = percent.min(100);
    }
    send(Job::Set(index, percent.min(100)));
}

fn send(job: Job) {
    let sender = WORKER.get_or_init(|| {
        let (sender, receiver) = channel();
        let _ = thread::Builder::new()
            .name("brightness".into())
            .spawn(move || work(&receiver));
        Mutex::new(sender)
    });
    if let Ok(sender) = sender.lock() {
        let _ = sender.send(job);
    }
}

fn work(jobs: &Receiver<Job>) {
    let mut screens: Vec<Screen> = Vec::new();
    while let Ok(first) = jobs.recv() {
        // Only the latest value per screen matters while a slider moves.
        let mut refresh = None;
        let mut wanted = HashMap::new();
        for job in std::iter::once(first).chain(jobs.try_iter()) {
            match job {
                Job::Refresh(notify) => refresh = Some(notify),
                Job::Set(index, percent) => {
                    wanted.insert(index, percent);
                }
            }
        }
        if let Some(notify) = refresh {
            close(&mut screens);
            let (list, found) = read_screens();
            screens = list;
            if let Ok(mut cache) = CACHE.lock() {
                *cache = found;
            }
            if let Some((window, message)) = notify {
                // SAFETY: Posting to a window handle; harmless if it is gone.
                unsafe {
                    let _ = PostMessageW(Some(HWND(window as _)), message, WPARAM(0), LPARAM(0));
                }
            }
        }
        for (index, percent) in wanted {
            if let Some(screen) = screens.get(index) {
                let value = screen.min + (screen.max - screen.min) * u32::from(percent) / 100;
                // SAFETY: A physical monitor handle owned by this thread.
                unsafe {
                    let _ = SetMonitorBrightness(screen.handle, value);
                }
            }
        }
    }
    close(&mut screens);
}

fn close(screens: &mut Vec<Screen>) {
    for screen in screens.drain(..) {
        // SAFETY: Each handle came from GetPhysicalMonitorsFromHMONITOR.
        unsafe {
            let _ = DestroyPhysicalMonitor(screen.handle);
        }
    }
}

/// Every screen that answers a brightness query, left to right.
fn read_screens() -> (Vec<Screen>, Vec<Display>) {
    unsafe extern "system" fn collect(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        list: LPARAM,
    ) -> BOOL {
        // SAFETY: `list` is the Vec below, alive during the enumeration.
        unsafe { (*(list.0 as *mut Vec<HMONITOR>)).push(monitor) };
        BOOL(1)
    }
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: The callback only pushes into `monitors`.
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&raw mut monitors as isize),
        );
    }
    let names = friendly_names();
    let mut found: Vec<(i32, Screen, Display)> = Vec::new();
    for monitor in monitors {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` is a MONITORINFOEXW with its size set.
        if !unsafe { GetMonitorInfoW(monitor, &raw mut info.monitorInfo) }.as_bool() {
            continue;
        }
        let device = wide(&info.szDevice);
        let mut count = 0;
        // SAFETY: Out parameter for a live monitor.
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) }.is_err()
            || count == 0
        {
            continue;
        }
        let mut physical = vec![PHYSICAL_MONITOR::default(); count as usize];
        // SAFETY: The buffer holds `count` entries.
        if unsafe { GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical) }.is_err() {
            continue;
        }
        let mut kept = false;
        for entry in physical {
            let (mut min, mut current, mut max) = (0, 0, 0);
            // SAFETY: A physical monitor handle from the call above.
            let ok = !kept
                && unsafe {
                    GetMonitorBrightness(entry.hPhysicalMonitor, &mut min, &mut current, &mut max)
                } != 0
                && max > min;
            if ok {
                kept = true;
                let percent = ((current.saturating_sub(min)) * 100 / (max - min)).min(100) as u8;
                found.push((
                    info.monitorInfo.rcMonitor.left,
                    Screen {
                        handle: entry.hPhysicalMonitor,
                        min,
                        max,
                    },
                    Display {
                        name: names.get(&device).cloned().unwrap_or_default(),
                        percent,
                    },
                ));
            } else {
                // SAFETY: Not kept; released here.
                unsafe {
                    let _ = DestroyPhysicalMonitor(entry.hPhysicalMonitor);
                }
            }
        }
    }
    found.sort_by_key(|(left, _, _)| *left);
    let mut screens = Vec::new();
    let mut displays = Vec::new();
    for (index, (_, screen, mut display)) in found.into_iter().enumerate() {
        if display.name.is_empty() {
            display.name = format!("Display {}", index + 1);
        }
        screens.push(screen);
        displays.push(display);
    }
    (screens, displays)
}

/// GDI device name (`\\.\DISPLAY1`) to the monitor's model name.
fn friendly_names() -> HashMap<String, String> {
    let mut names = HashMap::new();
    let (mut paths, mut modes) = (0u32, 0u32);
    // SAFETY: Sizes first, then buffers of those sizes.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).is_err() {
            return names;
        }
        let mut path_list = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode_list = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path_list.as_mut_ptr(),
            &mut modes,
            mode_list.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return names;
        }
        for path in path_list.iter().take(paths as usize) {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = path.sourceInfo.adapterId;
            source.header.id = path.sourceInfo.id;
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
            target.header.adapterId = path.targetInfo.adapterId;
            target.header.id = path.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
            {
                let name = wide(&target.monitorFriendlyDeviceName);
                if !name.is_empty() {
                    names.insert(wide(&source.viewGdiDeviceName), name);
                }
            }
        }
    }
    names
}

fn wide(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}
