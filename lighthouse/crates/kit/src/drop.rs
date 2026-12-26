//! Files dragged onto a window from Explorer or anywhere else.
use std::cell::Cell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::HDROP;

/// What the window hears about files being dragged.
pub enum Drag {
    /// Files are over the window, at this pixel.
    Over(i32, i32),
    Left,
    Dropped(i32, i32, Vec<String>),
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    files: Cell<bool>,
    tell: Box<dyn Fn(HWND, Drag)>,
}
const FILES: FORMATETC = FORMATETC { cfFormat: CF_HDROP.0, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };

impl Target {
    fn at(&self, p: &POINTL) -> (i32, i32) {
        let mut p = POINT { x: p.x, y: p.y };
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        (p.x, p.y)
    }
    fn effect(&self, e: *mut DROPEFFECT) {
        unsafe { *e = if self.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE } }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.files.set(d.as_ref().is_some_and(|d| unsafe { d.QueryGetData(&FILES) }.is_ok()));
        self.DragOver(MODIFIERKEYS_FLAGS(0), p, e)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e);
        if self.files.get() {
            let (x, y) = self.at(p);
            (self.tell)(self.hwnd, Drag::Over(x, y));
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        (self.tell)(self.hwnd, Drag::Left);
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e);
        (self.tell)(self.hwnd, Drag::Left);
        let (x, y) = self.at(p);
        if let Some(d) = d.as_ref() {
            unsafe {
                let mut m = d.GetData(&FILES)?;
                let list = lh_os::clipboard::dropped(HDROP(m.u.hGlobal.0));
                ReleaseStgMedium(&mut m);
                (self.tell)(self.hwnd, Drag::Dropped(x, y, list));
            }
        }
        Ok(())
    }
}
pub fn accept(hwnd: HWND, tell: impl Fn(HWND, Drag) + 'static) {
    let t: IDropTarget = Target { hwnd, files: Cell::new(false), tell: Box::new(tell) }.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &t);
    }
}
pub fn refuse(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}
