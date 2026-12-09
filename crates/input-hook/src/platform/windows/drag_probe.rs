use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::thread;

use crossbeam_channel::unbounded;
use tracing::{debug, warn};
use windows::Win32::Foundation::{
    COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, POINTL, S_OK, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl,
    OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW,
    HWND_TOPMOST, KillTimer, LWA_ALPHA, MA_NOACTIVATE, MSG, PostMessageW, PostThreadMessageW,
    RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetTimer,
    SetWindowPos, ShowWindow, TranslateMessage, WM_APP, WM_MOUSEACTIVATE, WM_QUIT, WM_TIMER,
    WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, Ref, Result as WinResult, implement, w};

const WM_APP_PROBE_START: u32 = WM_APP + 0x41;
const WM_APP_PROBE_HIDE: u32 = WM_APP + 0x42;
const PROBE_TIMEOUT_TIMER_ID: usize = 1;
const PROBE_TIMEOUT_MS: u32 = 100;
const PROBE_WINDOW_SIZE: i32 = 48;

const OUTCOME_IDLE: u8 = 0;
const OUTCOME_PENDING: u8 = 1;
const OUTCOME_CONFIRMED_FILE: u8 = 2;
const OUTCOME_REJECTED: u8 = 3;

struct ProbeShared {
    session_id: AtomicU64,
    active_probe_session: AtomicU64,
    outcome: AtomicU8,
}

impl ProbeShared {
    fn new() -> Self {
        Self {
            session_id: AtomicU64::new(1),
            active_probe_session: AtomicU64::new(0),
            outcome: AtomicU8::new(OUTCOME_IDLE),
        }
    }
}

thread_local! {
    static PROBE_STATE: RefCell<Option<Arc<ProbeShared>>> = const { RefCell::new(None) };
}

/// Manages a dedicated STA thread hosting a hidden, transparent (`alpha = 1/255`), non-activating
/// Win32 `IDropTarget` window. When a system drag is detected (via `SysDragImage`), the probe
/// flashes under the cursor for a single OLE `DragEnter` callback to ask Windows directly whether
/// the live `IDataObject` carries real files (`CF_HDROP`), then immediately hides itself.
pub(crate) struct WinDragProbe {
    shared: Arc<ProbeShared>,
    hwnd_raw: AtomicIsize,
    thread_id: AtomicU32,
    join_handle: Option<thread::JoinHandle<()>>,
}

impl WinDragProbe {
    pub(crate) fn start() -> Option<Self> {
        let shared = Arc::new(ProbeShared::new());
        let thread_shared = Arc::clone(&shared);
        let (ready_tx, ready_rx) = unbounded::<Result<(isize, u32), String>>();

        let join_handle = match thread::Builder::new()
            .name("rpanel-win-drag-probe".into())
            .spawn(move || run_probe_sta_loop(thread_shared, ready_tx))
        {
            Ok(handle) => handle,
            Err(err) => {
                warn!("failed to spawn Windows OLE drag probe thread: {err}");
                return None;
            }
        };

        match ready_rx.recv() {
            Ok(Ok((hwnd_raw, thread_id))) => {
                debug!(thread_id, "Windows OLE IDropTarget drag probe ready");
                Some(Self {
                    shared,
                    hwnd_raw: AtomicIsize::new(hwnd_raw),
                    thread_id: AtomicU32::new(thread_id),
                    join_handle: Some(join_handle),
                })
            }
            Ok(Err(err)) => {
                warn!("Windows OLE drag probe initialization failed: {err}");
                let _ = join_handle.join();
                None
            }
            Err(_) => {
                warn!("Windows OLE drag probe thread exited before signaling readiness");
                let _ = join_handle.join();
                None
            }
        }
    }

    /// Reset probe state at the start or end of a left-drag session and ensure the probe window
    /// is immediately hidden.
    pub(crate) fn reset_session(&self) {
        self.shared.session_id.fetch_add(1, Ordering::AcqRel);
        self.shared.outcome.store(OUTCOME_IDLE, Ordering::Release);
        let hwnd = self.hwnd_raw.load(Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd as *mut std::ffi::c_void)),
                    WM_APP_PROBE_HIDE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    /// Inspect or trigger a one-shot OLE `CF_HDROP` probe for the current drag session.
    ///
    /// Returns `true` only once Windows OLE `IDropTarget::DragEnter` confirms the dragged
    /// `IDataObject` exposes `CF_HDROP` (real local files/folders).
    pub(crate) fn probe_current_drag(&self) -> bool {
        match self.shared.outcome.load(Ordering::Acquire) {
            OUTCOME_CONFIRMED_FILE => true,
            OUTCOME_PENDING | OUTCOME_REJECTED => false,
            _ => {
                if self
                    .shared
                    .outcome
                    .compare_exchange(
                        OUTCOME_IDLE,
                        OUTCOME_PENDING,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_err()
                {
                    return self.shared.outcome.load(Ordering::Acquire) == OUTCOME_CONFIRMED_FILE;
                }

                let sid = self.shared.session_id.load(Ordering::Acquire);
                self.shared
                    .active_probe_session
                    .store(sid, Ordering::Release);

                let hwnd = self.hwnd_raw.load(Ordering::Acquire);
                if hwnd == 0 {
                    self.shared.outcome.store(OUTCOME_REJECTED, Ordering::Release);
                    return false;
                }

                // Only the low bits of `sid` are needed to guard against stale messages on 32/64-bit.
                let post_res = unsafe {
                    PostMessageW(
                        Some(HWND(hwnd as *mut std::ffi::c_void)),
                        WM_APP_PROBE_START,
                        WPARAM(sid as usize),
                        LPARAM(0),
                    )
                };
                if post_res.is_err() {
                    self.shared.outcome.store(OUTCOME_REJECTED, Ordering::Release);
                }
                false
            }
        }
    }
}

impl Drop for WinDragProbe {
    fn drop(&mut self) {
        self.hwnd_raw.store(0, Ordering::Release);
        let tid = self.thread_id.swap(0, Ordering::AcqRel);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

fn run_probe_sta_loop(
    shared: Arc<ProbeShared>,
    ready_tx: crossbeam_channel::Sender<Result<(isize, u32), String>>,
) {
    // SAFETY: Initialize COM/OLE STA on this dedicated message-pump thread for `RegisterDragDrop`.
    if let Err(err) = unsafe { OleInitialize(None) } {
        let _ = ready_tx.send(Err(format!("OleInitialize failed: {err}")));
        return;
    }

    let tid = unsafe { GetCurrentThreadId() };
    let hinstance = unsafe { GetModuleHandleW(None) }
        .map(HINSTANCE::from)
        .unwrap_or_default();

    let class_name = w!("RPanelDragProbeWnd");
    let brush = HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(probe_wnd_proc),
        hInstance: hinstance,
        hbrBackground: brush,
        lpszClassName: class_name,
        ..Default::default()
    };
    // Registration returns 0 if already registered in this process; CreateWindowExW validates below.
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let hwnd = match unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            PCWSTR::null(),
            WS_POPUP,
            0,
            0,
            PROBE_WINDOW_SIZE,
            PROBE_WINDOW_SIZE,
            None,
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            unsafe { OleUninitialize() };
            let _ = ready_tx.send(Err(format!("CreateWindowExW failed: {err}")));
            return;
        }
    };

    // Alpha = 1/255 (~0.4%): visually invisible while guaranteeing Win32 hit-testing delivers
    // OLE `IDropTarget::DragEnter` (alpha = 0 can be treated as click-through by DWM/user32).
    if let Err(err) = unsafe { SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA) } {
        unsafe {
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
        }
        let _ = ready_tx.send(Err(format!("SetLayeredWindowAttributes failed: {err}")));
        return;
    }

    PROBE_STATE.with(|slot| {
        *slot.borrow_mut() = Some(Arc::clone(&shared));
    });

    let drop_target: IDropTarget = ProbeDropTarget {
        hwnd_raw: hwnd.0 as isize,
        shared,
    }
    .into();

    if let Err(err) = unsafe { RegisterDragDrop(hwnd, &drop_target) } {
        PROBE_STATE.with(|slot| {
            *slot.borrow_mut() = None;
        });
        unsafe {
            let _ = DestroyWindow(hwnd);
            OleUninitialize();
        }
        let _ = ready_tx.send(Err(format!("RegisterDragDrop failed: {err}")));
        return;
    }

    let _ = ready_tx.send(Ok((hwnd.0 as isize, tid)));

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = RevokeDragDrop(hwnd);
        let _ = DestroyWindow(hwnd);
        OleUninitialize();
    }

    PROBE_STATE.with(|slot| {
        *slot.borrow_mut() = None;
    });
    debug!("Windows OLE IDropTarget drag probe stopped");
}

fn hide_probe_window(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), PROBE_TIMEOUT_TIMER_ID);
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

unsafe extern "system" fn probe_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_APP_PROBE_START => {
            let requested_sid = wparam.0 as u64;
            let should_show = PROBE_STATE.with(|slot| {
                let borrow = slot.borrow();
                let Some(shared) = borrow.as_ref() else {
                    return false;
                };
                let current_sid = shared.session_id.load(Ordering::Acquire);
                let active_sid = shared.active_probe_session.load(Ordering::Acquire);
                current_sid as usize == requested_sid as usize
                    && active_sid == current_sid
                    && shared.outcome.load(Ordering::Acquire) == OUTCOME_PENDING
            });

            if should_show {
                let mut pt = POINT::default();
                if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                    let half = PROBE_WINDOW_SIZE / 2;
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            pt.x - half,
                            pt.y - half,
                            PROBE_WINDOW_SIZE,
                            PROBE_WINDOW_SIZE,
                            SWP_NOACTIVATE | SWP_SHOWWINDOW,
                        );
                        let _ = SetTimer(Some(hwnd), PROBE_TIMEOUT_TIMER_ID, PROBE_TIMEOUT_MS, None);
                    }
                } else {
                    PROBE_STATE.with(|slot| {
                        if let Some(shared) = slot.borrow().as_ref() {
                            let _ = shared.outcome.compare_exchange(
                                OUTCOME_PENDING,
                                OUTCOME_REJECTED,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            );
                        }
                    });
                }
            }
            LRESULT(0)
        }
        WM_APP_PROBE_HIDE => {
            hide_probe_window(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PROBE_TIMEOUT_TIMER_ID => {
            hide_probe_window(hwnd);
            PROBE_STATE.with(|slot| {
                if let Some(shared) = slot.borrow().as_ref() {
                    let _ = shared.outcome.compare_exchange(
                        OUTCOME_PENDING,
                        OUTCOME_REJECTED,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    );
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn data_object_has_hdrop(data_obj: &IDataObject) -> bool {
    let fmt = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    unsafe { data_obj.QueryGetData(&fmt) == S_OK }
}

#[implement(IDropTarget)]
struct ProbeDropTarget {
    hwnd_raw: isize,
    shared: Arc<ProbeShared>,
}

impl IDropTarget_Impl for ProbeDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let hwnd = HWND(self.hwnd_raw as *mut std::ffi::c_void);
        hide_probe_window(hwnd);

        let has_files = pdataobj.as_ref().is_some_and(data_object_has_hdrop);

        let current_sid = self.shared.session_id.load(Ordering::Acquire);
        let active_sid = self.shared.active_probe_session.load(Ordering::Acquire);
        if current_sid == active_sid {
            let next = if has_files {
                OUTCOME_CONFIRMED_FILE
            } else {
                OUTCOME_REJECTED
            };
            self.shared.outcome.store(next, Ordering::Release);
        }

        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = if has_files {
                    DROPEFFECT_COPY
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        hide_probe_window(HWND(self.hwnd_raw as *mut std::ffi::c_void));
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = DROPEFFECT_NONE;
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        hide_probe_window(HWND(self.hwnd_raw as *mut std::ffi::c_void));
        Ok(())
    }

    fn Drop(
        &self,
        _pdataobj: Ref<'_, IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        hide_probe_window(HWND(self.hwnd_raw as *mut std::ffi::c_void));
        if !pdweffect.is_null() {
            unsafe {
                *pdweffect = DROPEFFECT_NONE;
            }
        }
        Ok(())
    }
}
