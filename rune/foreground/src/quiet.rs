//! `ToastNotificationManagerForUser.NotificationMode`: whether Windows holds back banners and
//! sounds. `ToastNotifier.Setting` still answers "enabled" and `Show` still succeeds then.

#![allow(
    non_snake_case,
    reason = "WinRT COM vtable fields keep their PascalCase names"
)]

use std::ffi::c_void;
use std::ptr;

use rune_core::com::winrt::{RO_INIT_MULTITHREADED, ro_get_activation_factory, ro_initialize};
use rune_core::com::{
    ComInterface, ComPtr, ComResult, Guid, HResult, IInspectable, IInspectableVtbl,
};

/// `ToastNotificationMode.Unrestricted`; the others are priority only and alarms only.
const UNRESTRICTED: i32 = 0;

#[repr(C)]
struct ManagerStatics5Vtbl {
    base: IInspectableVtbl,
    GetDefault: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HResult,
}
struct ManagerStatics5;
// SAFETY: matches `IToastNotificationManagerStatics5` in `Windows.UI.Notifications`.
unsafe impl ComInterface for ManagerStatics5 {
    type Vtbl = ManagerStatics5Vtbl;
    const IID: Guid = Guid::from_u128(0xd6f5f569_d40d_407c_8989_88cab42cfd14);
}

#[repr(C)]
struct ManagerForUser3Vtbl {
    base: IInspectableVtbl,
    NotificationMode: unsafe extern "system" fn(*mut c_void, *mut i32) -> HResult,
    _mode_changed: *const c_void,
    _remove_mode_changed: *const c_void,
}
struct ManagerForUser3;
// SAFETY: matches `IToastNotificationManagerForUser3` in `Windows.UI.Notifications`.
unsafe impl ComInterface for ManagerForUser3 {
    type Vtbl = ManagerForUser3Vtbl;
    const IID: Guid = Guid::from_u128(0x3efcb176_6cc1_56dc_973b_251f7aacb1c5);
}

/// Call off the UI thread: it joins the multithreaded apartment for the call.
pub fn do_not_disturb() -> ComResult<bool> {
    let _apartment = ro_initialize(RO_INIT_MULTITHREADED)?;
    let statics: ComPtr<ManagerStatics5> =
        ro_get_activation_factory("Windows.UI.Notifications.ToastNotificationManager")?;
    let mut raw = ptr::null_mut();
    // SAFETY: `statics` is live and `raw` receives an owned object on success.
    unsafe { (statics.vtbl().GetDefault)(statics.as_raw(), &mut raw) }.ok()?;
    // SAFETY: `raw` is that owned object; every WinRT object is an `IInspectable`.
    let manager: ComPtr<IInspectable> =
        unsafe { ComPtr::from_raw(raw) }.ok_or(HResult::E_POINTER)?;
    let manager: ComPtr<ManagerForUser3> = manager.cast()?;
    let mut mode = UNRESTRICTED;
    // SAFETY: `manager` is live and `mode` is writable.
    unsafe { (manager.vtbl().NotificationMode)(manager.as_raw(), &mut mode) }.ok()?;
    Ok(mode != UNRESTRICTED)
}
