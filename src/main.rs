#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::io::Read;
use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DEFAULT_GUI_FONT, GetDC, GetStockObject,
    ReleaseDC, SRCCOPY, StretchDIBits,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, EnumWindows, FindWindowExW, FindWindowW, GetClientRect, GetCursorPos,
    GetMessageW, GetSystemMetrics, IDI_APPLICATION, IsWindow, LoadIconW, MB_ICONERROR,
    MB_ICONINFORMATION, MB_OK, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, PeekMessageW,
    PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SendMessageTimeoutW, SendMessageW, SetForegroundWindow,
    SetParent, SetWindowPos, SetWindowTextW, ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    TrackPopupMenu, TranslateMessage, WM_CLOSE, WM_COMMAND, WM_CREATE, WM_DESTROY,
    WM_ERASEBKGND, WM_LBUTTONUP, WM_RBUTTONUP, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD,
    WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const SS_LEFT: u32 = 0;
const BS_PUSHBUTTON: u32 = 0;

const ID_PICK: usize = 101;
const ID_START: usize = 102;
const ID_STOP: usize = 103;
const ID_TRAY_OPEN: usize = 201;
const ID_TRAY_STOP: usize = 202;
const ID_TRAY_EXIT: usize = 203;

const WM_TRAY: u32 = 0x8001; // WM_APP + 1
const WM_RESTART: u32 = 0x8002; // WM_APP + 2

const REPO: &str = "famgua-gif/video-wallpaper";
const VERSION: &str = env!("CARGO_PKG_VERSION");

static VIDEO: Mutex<String> = Mutex::new(String::new());
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static LABEL_FILE: AtomicIsize = AtomicIsize::new(0);
static LABEL_STATUS: AtomicIsize = AtomicIsize::new(0);
static RESTART: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// auto update (checks GitHub releases, replaces exe, restarts)
// ---------------------------------------------------------------------------

fn json_field<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\"");
    let i = body.find(&pat)?;
    let rest = &body[i + pat.len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(&rest[..end])
}

fn json_exe_url(body: &str) -> Option<String> {
    let mut rest = body;
    while let Some(i) = rest.find("\"browser_download_url\"") {
        let after = &rest[i + "\"browser_download_url\"".len()..];
        let Some(colon) = after.find(':') else { break };
        let after = after[colon + 1..].trim_start();
        if let Some(after) = after.strip_prefix('"') {
            if let Some(end) = after.find('"') {
                let url = &after[..end];
                if url.ends_with(".exe") {
                    return Some(url.to_string());
                }
            }
        }
        rest = &rest[i + 1..];
    }
    None
}

fn ver_nums(v: &str) -> Vec<u32> {
    v.trim_start_matches('v')
        .split(|c| c == '-' || c == '+')
        .next()
        .unwrap_or("")
        .split('.')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

fn is_newer(latest: &str, current: &str) -> bool {
    let a = ver_nums(latest);
    let b = ver_nums(current);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    latest.trim_start_matches('v') != current
}

fn spawn_updater(hwnd: HWND) {
    let hwnd_addr = hwnd as isize;
    std::thread::spawn(move || unsafe {
        let hwnd = hwnd_addr as HWND;
        let api = format!("https://api.github.com/repos/{REPO}/releases");
        let out = match Command::new("curl")
            .args(["-sL", "--max-time", "15", "-A", "video-wallpaper-updater", &api])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            Ok(o) => o,
            Err(_) => return,
        };
        if !out.status.success() {
            return;
        }
        let body = String::from_utf8_lossy(&out.stdout);
        let Some(tag) = json_field(&body, "tag_name") else { return };
        let Some(url) = json_exe_url(&body) else { return };
        if !is_newer(tag, VERSION) {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        let tmp = exe.with_extension("new.exe");
        let _ = std::fs::remove_file(&tmp);
        let ok = Command::new("curl")
            .args(["-sL", "--max-time", "180", "-A", "video-wallpaper-updater", "-o"])
            .arg(&tmp)
            .arg(&url)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok || std::fs::metadata(&tmp).map(|m| m.len() < 50_000).unwrap_or(true) {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        let old = exe.with_extension("old.exe");
        let _ = std::fs::remove_file(&old);
        if std::fs::rename(&exe, &old).is_err() {
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        if std::fs::rename(&tmp, &exe).is_err() {
            let _ = std::fs::rename(&old, &exe);
            let _ = std::fs::remove_file(&tmp);
            return;
        }
        PostMessageW(hwnd, WM_RESTART, 0, 0);
    });
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// wallpaper mode
// ---------------------------------------------------------------------------

unsafe extern "system" fn wp_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_DESTROY => 0, // window can be destroyed with its WorkerW on explorer restart; loop recreates it
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn find_defview_host(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let defview = FindWindowExW(hwnd, null_mut(), windows_sys::w!("SHELLDLL_DefView"), null());
    if !defview.is_null() {
        *(lparam as *mut HWND) = hwnd;
        return 0;
    }
    1
}

unsafe fn desktop_parent() -> HWND {
    let progman = FindWindowW(windows_sys::w!("Progman"), null());
    if !progman.is_null() {
        let mut res: usize = 0;
        SendMessageTimeoutW(progman, 0x052C, 0xD, 0x1, 0, 1000, &mut res);
    }
    let mut host: HWND = null_mut();
    EnumWindows(Some(find_defview_host), &mut host as *mut HWND as LPARAM);
    if host.is_null() {
        return progman;
    }
    // Classic layout: DefView sits in a WorkerW and the desktop wallpaper layer is the
    // following WorkerW. Newer layout: DefView lives directly in the host itself.
    let worker = FindWindowExW(null_mut(), host, windows_sys::w!("WorkerW"), null());
    if !worker.is_null() {
        worker
    } else {
        host
    }
}

unsafe fn blit(hwnd: HWND, pixels: &[u8], w: i32, h: i32) {
    let hdc = GetDC(hwnd);
    if hdc.is_null() {
        return;
    }
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    let mut bmi: BITMAPINFO = zeroed();
    bmi.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..zeroed()
    };
    StretchDIBits(
        hdc,
        0,
        0,
        rc.right,
        rc.bottom,
        0,
        0,
        w,
        h,
        pixels.as_ptr() as *const c_void,
        &bmi,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
    ReleaseDC(hwnd, hdc);
}

unsafe fn pump_messages() -> bool {
    let mut msg: MSG = zeroed();
    while PeekMessageW(&mut msg, null_mut(), 0, 0, 1) != 0 {
        if msg.message == 0x0012 {
            return false; // WM_QUIT
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    true
}

unsafe fn create_wallpaper_window(w: i32, h: i32) -> HWND {
    let hinst = GetModuleHandleW(null());
    let wc: WNDCLASSW = WNDCLASSW {
        lpfnWndProc: Some(wp_wndproc),
        hInstance: hinst,
        lpszClassName: windows_sys::w!("RustVideoWallpaper"),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        windows_sys::w!("RustVideoWallpaper"),
        windows_sys::w!("Video Wallpaper"),
        WS_POPUP | WS_VISIBLE,
        0,
        0,
        w,
        h,
        null_mut(),
        null_mut(),
        hinst,
        null(),
    );
    if hwnd.is_null() {
        return hwnd;
    }
    let parent = desktop_parent();
    if !parent.is_null() {
        SetParent(hwnd, parent);
        // Bottom of the sibling z-order so desktop icons/DefView always draw above the video.
        SetWindowPos(
            hwnd,
            1isize as HWND,
            0,
            0,
            w,
            h,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    hwnd
}

fn run_wallpaper(video: String) {
    let max_frames: u64 = std::env::var("VW_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(u64::MAX);

    let (w, h, mut hwnd) = unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYSCREEN).max(1);
        let hwnd = create_wallpaper_window(w, h);
        if hwnd.is_null() {
            return;
        }
        (w, h, hwnd)
    };

    // Decode at native screen resolution, cover-cropped so there are no bars.
    let vf = format!(
        "scale={w}:{h}:force_original_aspect_ratio=increase:flags=fast_bilinear,crop={w}:{h}"
    );
    let mut child = match Command::new("ffmpeg")
        .args([
            "-loglevel",
            "quiet",
            "-nostdin",
            "-stream_loop",
            "-1",
            "-re",
            "-hwaccel",
            "d3d11va",
            "-threads",
            "2",
            "-i",
            &video,
            "-an",
            "-vf",
            &vf,
            "-r",
            "30",
            "-filter_threads",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    let mut stdout = child.stdout.take().expect("stdout pipe");
    let frame_len = (w as usize) * (h as usize) * 4;
    let mut buf = vec![0u8; frame_len];
    let mut frames: u64 = 0;

    while frames < max_frames {
        let mut filled = 0usize;
        while filled < frame_len {
            match stdout.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(_) => break,
            }
        }
        if filled < frame_len {
            break;
        }
        unsafe {
            if !pump_messages() {
                break;
            }
            if IsWindow(hwnd) == 0 {
                hwnd = create_wallpaper_window(w, h);
                if hwnd.is_null() {
                    break;
                }
            }
            blit(hwnd, &buf, w, h);
        }
        frames += 1;
    }

    let _ = child.kill();
    let _ = child.wait();
}

// ---------------------------------------------------------------------------
// gui + tray mode
// ---------------------------------------------------------------------------

unsafe fn make_ctrl(
    parent: HWND,
    id: usize,
    class: windows_sys::core::PCWSTR,
    text: windows_sys::core::PCWSTR,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> HWND {
    let ctrl = CreateWindowExW(
        0,
        class,
        text,
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        id as *mut c_void,
        GetModuleHandleW(null()),
        null(),
    );
    let font = GetStockObject(DEFAULT_GUI_FONT);
    SendMessageW(ctrl, WM_SETFONT, font as WPARAM, 1);
    ctrl
}

unsafe fn set_text(handle: &AtomicIsize, text: &str) {
    let h = handle.load(Ordering::Relaxed) as HWND;
    if !h.is_null() {
        let w = wide(text);
        SetWindowTextW(h, w.as_ptr());
    }
}

fn stop_child() {
    if let Some(mut c) = CHILD.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

unsafe fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = zeroed();
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = LoadIconW(GetModuleHandleW(null()), IDI_APPLICATION);
    for (i, c) in "Video Wallpaper".encode_utf16().enumerate() {
        nid.szTip[i] = c;
    }
    nid
}

unsafe fn show_gui(hwnd: HWND) {
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn pick_video(owner: HWND) -> Option<String> {
    let filter: Vec<u16> = "Video\0*.mp4;*.mkv;*.webm;*.mov;*.gif;*.avi\0Semua File\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut file_buf = vec![0u16; 1024];
    let mut ofn: OPENFILENAMEW = zeroed();
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.lpstrTitle = windows_sys::w!("Pilih Video Wallpaper");
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut ofn) == 0 {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&file_buf[..len]))
}

unsafe fn start_wallpaper(hwnd: HWND) {
    let path = VIDEO.lock().unwrap().clone();
    if path.is_empty() {
        MessageBoxW(
            hwnd,
            windows_sys::w!("Pilih video dulu sebelum menjalankan."),
            windows_sys::w!("Video Wallpaper"),
            MB_OK | MB_ICONINFORMATION,
        );
        return;
    }
    stop_child();
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(_) => return,
    };
    match Command::new(exe)
        .arg("--wallpaper")
        .arg(&path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    {
        Ok(c) => {
            *CHILD.lock().unwrap() = Some(c);
            let name = Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| path.clone());
            set_text(&LABEL_STATUS, &format!("Status: berjalan — {name}"));
            ShowWindow(hwnd, SW_HIDE);
        }
        Err(_) => {
            MessageBoxW(
                hwnd,
                windows_sys::w!("Gagal menjalankan wallpaper."),
                windows_sys::w!("Video Wallpaper"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
}

unsafe fn tray_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN, windows_sys::w!("Buka"));
    AppendMenuW(menu, MF_STRING, ID_TRAY_STOP, windows_sys::w!("Stop"));
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, windows_sys::w!("Keluar"));
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    ) as usize;
    PostMessageW(hwnd, 0, 0, 0); // WM_NULL
    DestroyMenu(menu);
    match cmd {
        ID_TRAY_OPEN => show_gui(hwnd),
        ID_TRAY_STOP => {
            stop_child();
            set_text(&LABEL_STATUS, "Status: berhenti");
        }
        ID_TRAY_EXIT => {
            DestroyWindow(hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn gui_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            make_ctrl(hwnd, 0, windows_sys::w!("STATIC"), windows_sys::w!("Video:"), SS_LEFT, 20, 22, 60, 20);
            let file = make_ctrl(
                hwnd,
                104,
                windows_sys::w!("STATIC"),
                windows_sys::w!("Belum ada video dipilih"),
                SS_LEFT,
                80,
                18,
                410,
                44,
            );
            LABEL_FILE.store(file as isize, Ordering::Relaxed);
            make_ctrl(
                hwnd,
                ID_PICK,
                windows_sys::w!("BUTTON"),
                windows_sys::w!("Pilih Video..."),
                BS_PUSHBUTTON | WS_TABSTOP,
                20,
                74,
                130,
                30,
            );
            make_ctrl(
                hwnd,
                ID_START,
                windows_sys::w!("BUTTON"),
                windows_sys::w!("Jalankan"),
                BS_PUSHBUTTON | WS_TABSTOP,
                162,
                74,
                100,
                30,
            );
            make_ctrl(
                hwnd,
                ID_STOP,
                windows_sys::w!("BUTTON"),
                windows_sys::w!("Stop"),
                BS_PUSHBUTTON | WS_TABSTOP,
                274,
                74,
                80,
                30,
            );
            let status = make_ctrl(
                hwnd,
                105,
                windows_sys::w!("STATIC"),
                windows_sys::w!("Status: berhenti"),
                SS_LEFT,
                20,
                128,
                470,
                24,
            );
            LABEL_STATUS.store(status as isize, Ordering::Relaxed);

            let nid = tray_data(hwnd);
            Shell_NotifyIconW(NIM_ADD, &nid);
            0
        }
        WM_COMMAND => {
            if (wp >> 16) as u32 == 0 {
                match (wp & 0xffff) as usize {
                    ID_PICK => {
                        if let Some(path) = pick_video(hwnd) {
                            let w = wide(&path);
                            let h = LABEL_FILE.load(Ordering::Relaxed) as HWND;
                            if !h.is_null() {
                                SetWindowTextW(h, w.as_ptr());
                            }
                            *VIDEO.lock().unwrap() = path;
                        }
                    }
                    ID_START => start_wallpaper(hwnd),
                    ID_STOP => {
                        stop_child();
                        set_text(&LABEL_STATUS, "Status: berhenti");
                    }
                    _ => {}
                }
            }
            0
        }
        WM_RESTART => {
            RESTART.store(true, Ordering::Relaxed);
            DestroyWindow(hwnd);
            0
        }
        WM_CLOSE => {
            // X hides to tray; wallpaper keeps running until "Keluar".
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_TRAY => {
            match (lp as usize & 0xffff) as u32 {
                WM_LBUTTONUP => show_gui(hwnd),
                WM_RBUTTONUP => tray_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            stop_child();
            let nid = tray_data(hwnd);
            Shell_NotifyIconW(NIM_DELETE, &nid);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn run_gui() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("old.exe"));
    }
    unsafe {
        let class = windows_sys::w!("RustVideoWallpaperGui");
        let existing = FindWindowW(class, null());
        if !existing.is_null() {
            show_gui(existing);
            return;
        }
        let hinst = GetModuleHandleW(null());
        let wc: WNDCLASSW = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(gui_wndproc),
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as *const u16),
            hbrBackground: 6isize as _,
            lpszClassName: class,
            ..zeroed()
        };
        RegisterClassW(&wc);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let w = 520;
        let h = 210;
        let hwnd = CreateWindowExW(
            0,
            class,
            windows_sys::w!("Video Wallpaper"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            (sw - w) / 2,
            (sh - h) / 2,
            w,
            h,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        spawn_updater(hwnd);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if RESTART.load(Ordering::Relaxed) {
            if let Ok(exe) = std::env::current_exe() {
                let _ = Command::new(exe).spawn();
            }
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--wallpaper") => {
            if let Some(video) = args.next() {
                run_wallpaper(video);
            }
        }
        _ => run_gui(),
    }
}
