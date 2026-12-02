//! Common Item Dialogs (IFileOpenDialog / IFileSaveDialog), used directly so
//! we can pass FOS_DONTADDTORECENT and keep files out of Windows' recent lists.

use super::super::{FileFilter, WindowId};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOREADONLYRETURN, FOS_OVERWRITEPROMPT,
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog, IShellItem,
    SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::{HSTRING, Interface, PCWSTR};

/// Sets the filter list. The returned strings must outlive the dialog call.
///
/// # Safety
/// COM call on an initialised dialog.
unsafe fn set_filters(dialog: &IFileDialog, filters: &[FileFilter]) -> Option<Vec<(HSTRING, HSTRING)>> {
    let strings: Vec<(HSTRING, HSTRING)> = filters
        .iter()
        .map(|f| {
            let spec = f.extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
            (HSTRING::from(f.name), HSTRING::from(spec))
        })
        .collect();
    let specs: Vec<COMDLG_FILTERSPEC> = strings
        .iter()
        .map(|(n, s)| COMDLG_FILTERSPEC { pszName: PCWSTR(n.as_ptr()), pszSpec: PCWSTR(s.as_ptr()) })
        .collect();
    if !specs.is_empty() {
        // SAFETY: the dialog copies the specs during the call.
        unsafe { dialog.SetFileTypes(&specs) }.ok()?;
    }
    Some(strings)
}

/// Shows the dialog and returns the chosen file system path.
///
/// # Safety
/// COM call on an initialised dialog.
unsafe fn show(dialog: &IFileDialog, owner: WindowId) -> Option<PathBuf> {
    let hwnd = (owner != 0).then_some(HWND(owner as *mut _));
    // SAFETY: plain COM calls; the display name is freed after copying.
    unsafe {
        dialog.Show(hwnd).ok()?; // Err when the user cancels.
        let item = dialog.GetResult().ok()?;
        let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(name.0 as *const _));
        path
    }
}

pub fn pick_open_file(owner: WindowId, filters: &[FileFilter]) -> Option<PathBuf> {
    // SAFETY: plain COM calls on the UI thread; every pointer passed lives
    // until the call returns.
    unsafe {
        // winit already initialised COM (OLE) on this thread; a "changed mode"
        // error is harmless.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let open: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let dialog: IFileDialog = open.cast().ok()?;
        let opts = dialog.GetOptions().ok()?;
        dialog.SetOptions(opts | FOS_DONTADDTORECENT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM).ok()?;
        let _strings = set_filters(&dialog, filters)?;
        show(&dialog, owner)
    }
}

/// Save dialog. Returns the path and the index of the chosen filter.
pub fn pick_save_file(
    owner: WindowId,
    filters: &[FileFilter],
    selected: usize,
    folder: Option<&Path>,
    file_name: &str,
) -> Option<(PathBuf, usize)> {
    // SAFETY: as in `pick_open_file`.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let save: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let dialog: IFileDialog = save.cast().ok()?;
        let opts = dialog.GetOptions().ok()?;
        let extra = FOS_DONTADDTORECENT | FOS_FORCEFILESYSTEM | FOS_OVERWRITEPROMPT | FOS_NOREADONLYRETURN;
        dialog.SetOptions(opts | extra).ok()?;
        let _strings = set_filters(&dialog, filters)?;
        let _ = dialog.SetFileTypeIndex(selected as u32 + 1); // 1-based
        if let Some(ext) = filters.get(selected).and_then(|f| f.extensions.first()) {
            let _ = dialog.SetDefaultExtension(&HSTRING::from(*ext));
        }
        if let Some(dir) = folder
            && let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(dir), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        let _ = dialog.SetFileName(&HSTRING::from(file_name));
        let path = show(&dialog, owner)?;
        let index = dialog.GetFileTypeIndex().map_or(selected, |i| (i as usize).saturating_sub(1));
        Some((path, index))
    }
}
