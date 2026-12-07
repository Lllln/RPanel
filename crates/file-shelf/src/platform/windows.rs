use std::ffi::OsStr;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{
    DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC, E_NOTIMPL,
    GlobalFree, HANDLE, HGLOBAL, POINT, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{
    DATADIR_GET, DVASPECT_CONTENT, FORMATETC, IAdviseSink, IDataObject, IDataObject_Impl,
    IEnumFORMATETC, IEnumFORMATETC_Impl, IEnumSTATDATA, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
};
use windows::Win32::System::Ole::{
    CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DoDragDrop, IDropSource, IDropSource_Impl,
    OleInitialize,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::DROPFILES;
use windows::core::{BOOL, HRESULT, Ref, implement};

use crate::ShelfError;

pub fn copy_files_to_clipboard(paths: &[PathBuf]) -> Result<(), ShelfError> {
    let hglobal = build_hdrop_hglobal(paths)?;
    unsafe {
        if OpenClipboard(None).is_err() {
            let _ = GlobalFree(Some(hglobal));
            return Err(ShelfError::Platform(
                "OpenClipboard failed on Windows".to_string(),
            ));
        }
        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();
            let _ = GlobalFree(Some(hglobal));
            return Err(ShelfError::Platform(
                "EmptyClipboard failed on Windows".to_string(),
            ));
        }
        if SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(hglobal.0))).is_err() {
            let _ = CloseClipboard();
            let _ = GlobalFree(Some(hglobal));
            return Err(ShelfError::Platform(
                "SetClipboardData(CF_HDROP) failed on Windows".to_string(),
            ));
        }
        let _ = CloseClipboard();
    }
    Ok(())
}

pub fn reveal_in_file_manager(path: &Path) -> Result<(), ShelfError> {
    Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|err| ShelfError::Platform(format!("Failed to reveal in Explorer: {err}")))
}

pub fn start_native_file_drag(paths: &[PathBuf]) -> Result<bool, ShelfError> {
    unsafe {
        let _ = OleInitialize(None);
        let data_object: IDataObject = FileDropDataObject {
            paths: paths.to_vec(),
        }
        .into();
        let drop_source: IDropSource = SimpleDropSource.into();
        let mut effect = DROPEFFECT(0);
        let hr = DoDragDrop(&data_object, &drop_source, DROPEFFECT_COPY, &mut effect);
        Ok(hr == DRAGDROP_S_DROP && effect.0 != 0)
    }
}

fn build_hdrop_hglobal(paths: &[PathBuf]) -> Result<HGLOBAL, ShelfError> {
    let mut wide_paths: Vec<u16> = Vec::new();
    for path in paths {
        wide_paths.extend(OsStr::new(path).encode_wide());
        wide_paths.push(0);
    }
    wide_paths.push(0); // double-null terminator

    let header_size = size_of::<DROPFILES>();
    let total_bytes = header_size + wide_paths.len() * size_of::<u16>();

    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)
            .map_err(|err| ShelfError::Platform(format!("GlobalAlloc failed: {err}")))?;
        let ptr = GlobalLock(hglobal) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(hglobal));
            return Err(ShelfError::Platform("GlobalLock returned null".to_string()));
        }

        let header = DROPFILES {
            pFiles: header_size as u32,
            pt: POINT::default(),
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        std::ptr::write(ptr as *mut DROPFILES, header);
        std::ptr::copy_nonoverlapping(
            wide_paths.as_ptr(),
            ptr.add(header_size) as *mut u16,
            wide_paths.len(),
        );
        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

fn hdrop_format_etc() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn is_supported_hdrop_format(fmt: *const FORMATETC) -> bool {
    if fmt.is_null() {
        return false;
    }
    let f = unsafe { &*fmt };
    f.cfFormat == CF_HDROP.0
        && (f.tymed & TYMED_HGLOBAL.0 as u32) != 0
        && (f.dwAspect == DVASPECT_CONTENT.0 || f.dwAspect == 0)
}

#[implement(IDropSource)]
struct SimpleDropSource;

impl IDropSource_Impl for SimpleDropSource_Impl {
    fn QueryContinueDrag(
        &self,
        fescapepressed: BOOL,
        grfkeystate: MODIFIERKEYS_FLAGS,
    ) -> HRESULT {
        if fescapepressed.as_bool() {
            DRAGDROP_S_CANCEL
        } else if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[implement(IEnumFORMATETC)]
struct SingleFormatEnum {
    index: AtomicU32,
}

impl IEnumFORMATETC_Impl for SingleFormatEnum_Impl {
    fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
        if rgelt.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        let prev = self.index.load(Ordering::Relaxed);
        if celt > 0 && prev == 0 {
            self.index.store(1, Ordering::Relaxed);
            unsafe {
                *rgelt = hdrop_format_etc();
                if !pceltfetched.is_null() {
                    *pceltfetched = 1;
                }
            }
            if celt == 1 { S_OK } else { S_FALSE }
        } else {
            unsafe {
                if !pceltfetched.is_null() {
                    *pceltfetched = 0;
                }
            }
            S_FALSE
        }
    }

    fn Skip(&self, celt: u32) -> windows::core::Result<()> {
        let next = self.index.fetch_add(celt, Ordering::Relaxed) + celt;
        if next <= 1 {
            Ok(())
        } else {
            Err(windows::core::Error::from(S_FALSE))
        }
    }

    fn Reset(&self) -> windows::core::Result<()> {
        self.index.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn Clone(&self) -> windows::core::Result<IEnumFORMATETC> {
        let cloned: IEnumFORMATETC = SingleFormatEnum {
            index: AtomicU32::new(self.index.load(Ordering::Relaxed)),
        }
        .into();
        Ok(cloned)
    }
}

#[implement(IDataObject)]
struct FileDropDataObject {
    paths: Vec<PathBuf>,
}

impl IDataObject_Impl for FileDropDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        if !is_supported_hdrop_format(pformatetcin) {
            return Err(windows::core::Error::from(DV_E_FORMATETC));
        }
        let hglobal = build_hdrop_hglobal(&self.paths)
            .map_err(|_| windows::core::Error::from(DV_E_FORMATETC))?;
        Ok(STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: hglobal },
            pUnkForRelease: std::mem::ManuallyDrop::new(None),
        })
    }

    fn GetDataHere(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *mut STGMEDIUM,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if is_supported_hdrop_format(pformatetc) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            unsafe {
                (*pformatetcout).ptd = std::ptr::null_mut();
            }
        }
        windows::Win32::Foundation::DATA_S_SAMEFORMATETC
    }

    fn SetData(
        &self,
        _pformatetc: *const FORMATETC,
        _pmedium: *const STGMEDIUM,
        _frelease: BOOL,
    ) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(windows::core::Error::from(E_NOTIMPL));
        }
        let enumerator: IEnumFORMATETC = SingleFormatEnum {
            index: AtomicU32::new(0),
        }
        .into();
        Ok(enumerator)
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Ref<'_, IAdviseSink>,
    ) -> windows::core::Result<u32> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(windows::core::Error::from(E_NOTIMPL))
    }
}
