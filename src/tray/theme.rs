//! The standard Win32 popup has no per-menu dark switch. Opt in only
//! while tracking it, then restore Silune's previous process preference.
use windows_sys::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::{
            LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST},
        },
    },
};

type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FlushMenuThemes = unsafe extern "system" fn();
const FORCE_DARK: i32 = 2;

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: balances exactly one successful LoadLibraryExW.
        unsafe { FreeLibrary(self.0) };
    }
}

pub(super) struct MenuTheme {
    _library: Library,
    set: SetPreferredAppMode,
    flush: FlushMenuThemes,
    previous: i32,
}

impl Drop for MenuTheme {
    fn drop(&mut self) {
        // SAFETY: both exports remain loaded until after this method returns.
        unsafe {
            (self.set)(self.previous);
            (self.flush)();
        }
    }
}

pub(super) fn dark_menu(high_contrast: bool) -> Option<MenuTheme> {
    if high_contrast {
        return None;
    }
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let mut os = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: read-only system queries use initialized structures of the declared size.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&mut contrast as *mut HIGHCONTRASTW).cast(),
            0,
        ) == 0
            || contrast.dwFlags & HCF_HIGHCONTRASTON != 0
            || RtlGetVersion(&mut os) != 0
            || os.dwMajorVersion != 10
            || os.dwBuildNumber < 18362
        {
            return None;
        }
    }
    // SAFETY: use only System32's UxTheme. Ordinal 135 had a different
    // signature before Windows 10 1903. These optional exports are not in
    // the SDK, so require both and keep the module alive for the entire call.
    unsafe {
        let handle = LoadLibraryExW(
            windows_sys::w!("uxtheme.dll"),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        );
        if handle.is_null() {
            return None;
        }
        let library = Library(handle);
        let set: SetPreferredAppMode =
            std::mem::transmute(GetProcAddress(handle, std::ptr::without_provenance(135))?);
        let flush: FlushMenuThemes =
            std::mem::transmute(GetProcAddress(handle, std::ptr::without_provenance(136))?);
        let previous = set(FORCE_DARK);
        flush();
        Some(MenuTheme {
            _library: library,
            set,
            flush,
            previous,
        })
    }
}
