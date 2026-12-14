use std::{
    cell::{Cell, RefCell},
    io,
};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, WINDOWPOS,
            WINEVENT_OUTOFCONTEXT, WM_MOUSEACTIVATE, WM_NCDESTROY, WM_WINDOWPOSCHANGING,
        },
    },
};

const SUBCLASS_ID: usize = 0x4645_5242;

thread_local! {
    static PANELS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    static FOREGROUND_HOOK: Cell<isize> = const { Cell::new(0) };
}

pub(super) fn prepare(hwnd: HWND) -> io::Result<()> {
    if unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) } == 0 {
        return Err(io::Error::other(
            "could not keep recording controls non-activating",
        ));
    }
    PANELS.with_borrow_mut(|panels| panels.push(hwnd as isize));
    if FOREGROUND_HOOK.get() == 0 {
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        FOREGROUND_HOOK.set(hook as isize);
    }
    Ok(())
}

fn forget(hwnd: HWND) {
    let empty = PANELS.with_borrow_mut(|panels| {
        panels.retain(|panel| *panel != hwnd as isize);
        panels.is_empty()
    });
    let hook = FOREGROUND_HOOK.get();
    if empty && hook != 0 {
        unsafe { UnhookWinEvent(hook as HWINEVENTHOOK) };
        FOREGROUND_HOOK.set(0);
    }
}

fn raise_panels() {
    let panels = PANELS.with_borrow(Clone::clone);
    for hwnd in panels {
        unsafe {
            SetWindowPos(
                hwnd as HWND,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
}

unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    raise_panels();
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return MA_NOACTIVATE as LRESULT;
    }
    if message == WM_WINDOWPOSCHANGING && lparam != 0 {
        let position = unsafe { &mut *(lparam as *mut WINDOWPOS) };
        if position.flags & SWP_NOZORDER == 0 {
            position.hwndInsertAfter = HWND_TOPMOST;
        }
    }
    if message == WM_NCDESTROY {
        forget(hwnd);
        unsafe {
            RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GW_HWNDNEXT, GWL_EXSTYLE, GetWindow, GetWindowLongW,
        HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetWindowPos, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    fn topmost(hwnd: super::HWND) -> bool {
        unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 }
    }

    #[test]
    fn recording_controls_stay_above_other_windows_whatever_asks_to_lower_them() {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        super::prepare(hwnd).unwrap();

        unsafe { SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags) };
        let after_not_topmost = topmost(hwnd);
        unsafe { SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, flags) };
        let after_top = topmost(hwnd);
        unsafe { DestroyWindow(hwnd) };

        assert!(after_not_topmost);
        assert!(after_top);
    }

    fn popup(ex_style: u32) -> super::HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class.as_ptr(),
                std::ptr::null(),
                WS_POPUP,
                0,
                0,
                10,
                10,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        hwnd
    }

    fn above(upper: super::HWND, lower: super::HWND) -> bool {
        let mut next = unsafe { GetWindow(upper, GW_HWNDNEXT) };
        while !next.is_null() {
            if next == lower {
                return true;
            }
            next = unsafe { GetWindow(next, GW_HWNDNEXT) };
        }
        false
    }

    #[test]
    fn recording_controls_come_back_above_a_topmost_window_brought_to_the_front() {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let controls = popup(WS_EX_TOOLWINDOW);
        unsafe { SetWindowPos(controls, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        super::prepare(controls).unwrap();
        let recorded = popup(WS_EX_TOOLWINDOW | WS_EX_TOPMOST);
        unsafe { SetWindowPos(recorded, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        let covered = above(recorded, controls);

        unsafe {
            super::foreground_changed(std::ptr::null_mut(), 0, recorded, 0, 0, 0, 0);
        }
        let raised = above(controls, recorded);
        unsafe {
            DestroyWindow(recorded);
            DestroyWindow(controls);
        }

        assert!(covered);
        assert!(raised);
        assert_eq!(super::FOREGROUND_HOOK.get(), 0);
    }
}
