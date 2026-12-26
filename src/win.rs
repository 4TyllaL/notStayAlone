//! Pequenos utilitários Win32 usados por todas as janelas do app.

use std::{cell::RefCell, ptr::null_mut, rc::Rc};

use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{
        GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, MessageBoxW, SetWindowLongPtrW, GWLP_USERDATA, MB_ICONWARNING,
    },
};

/// Texto em UTF-16 terminado em zero, para as APIs `...W`.
pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Aviso simples (sem janela dona).
pub fn message(text: &str) {
    unsafe { MessageBoxW(null_mut(), w(text).as_ptr(), w("!StayAlone").as_ptr(), MB_ICONWARNING) };
}

/// Fonte Segoe UI com `height` pixels de altura (quem cria apaga com `DeleteObject`).
pub unsafe fn ui_font(height: i32, weight: u32) -> HFONT {
    CreateFontW(
        -height,
        0,
        0,
        0,
        weight as _,
        0,
        0,
        0,
        DEFAULT_CHARSET as _,
        OUT_DEFAULT_PRECIS as _,
        CLIP_DEFAULT_PRECIS as _,
        CLEARTYPE_QUALITY as _,
        (DEFAULT_PITCH | FF_DONTCARE) as _,
        w("Segoe UI").as_ptr(),
    )
}

/// Texto de um controle, sem espaços nas pontas.
pub fn text_of(control: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(control);
        let mut buf = vec![0u16; len as usize + 1];
        let got = GetWindowTextW(control, buf.as_mut_ptr(), buf.len() as i32);
        let text = String::from_utf16_lossy(&buf[..got as usize]).trim().to_string();
        crate::secret::zeroize_u16(&mut buf); // pode ser a chave da API: não deixa cópia solta na memória
        text
    }
}

/// Carrega uma DLL do System32 uma única vez por processo e mantém o handle em cache
/// (nunca procura na pasta do `.exe`). Falhas não são cacheadas para preservar fallback.
pub fn system_module(dll: &str) -> Option<windows_sys::Win32::Foundation::HMODULE> {
    use std::{
        collections::HashMap,
        sync::{Mutex, OnceLock},
    };
    use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    static CACHE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    let key = dll.to_ascii_lowercase();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&h) = guard.get(&key) {
        return (h != 0).then_some(h as _);
    }
    let lib = unsafe { LoadLibraryExW(w(dll).as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if lib.is_null() {
        return None;
    }
    guard.insert(key, lib as usize);
    Some(lib)
}

/// Função de uma DLL do Windows carregada só de System32 (nunca da pasta do .exe,
/// onde alguém poderia ter deixado uma DLL falsa).
pub unsafe fn system_proc(dll: &str, name: &core::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let lib = system_module(dll)?;
    GetProcAddress(lib, name.as_ptr().cast())
}

/// Como `system_proc`, para funções exportadas só por número.
pub unsafe fn system_proc_ordinal(dll: &str, ordinal: u16) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let lib = system_module(dll)?;
    GetProcAddress(lib, ordinal as usize as *const u8)
}

/// Muda um atributo de janela do DWM (visual do Windows 11; antes disso não faz nada).
unsafe fn dwm_set(hwnd: HWND, attribute: u32, value: u32) {
    type SetAttribute = unsafe extern "system" fn(HWND, u32, *const core::ffi::c_void, u32) -> i32;
    if let Some(proc) = system_proc("dwmapi.dll", c"DwmSetWindowAttribute") {
        let set: SetAttribute = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetAttribute>(proc);
        set(hwnd, attribute, (&value as *const u32).cast(), 4);
    }
}

/// Barra de título clara ou escura (junto com o tema do app).
pub unsafe fn dark_title(hwnd: HWND, dark: bool) {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    dwm_set(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
}

/// Pinta a barra de título com a cor da janela.
pub unsafe fn caption_color(hwnd: HWND, rgb: u32) {
    const DWMWA_CAPTION_COLOR: u32 = 35;
    dwm_set(hwnd, DWMWA_CAPTION_COLOR, crate::theme::colorref(rgb));
}

/// Cantos arredondados e borda fina de cor `border_rgb` (janelas sem moldura).
pub unsafe fn round_corners(hwnd: HWND, border_rgb: u32) {
    const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWCP_ROUND: u32 = 2;
    dwm_set(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    dwm_set(hwnd, DWMWA_BORDER_COLOR, crate::theme::colorref(border_rgb));
}

/// Ação segura para `WM_SETTINGCHANGE`, decidida só por `wParam` sem desreferenciar `lParam`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingChange {
    WorkArea,
    Theme,
}

pub fn setting_change_action(wp: usize, spi_setworkarea: u32) -> SettingChange {
    if wp == spi_setworkarea as usize {
        SettingChange::WorkArea
    } else {
        SettingChange::Theme
    }
}

/// Guarda o estado da janela em `GWLP_USERDATA` como `Rc<RefCell<T>>`.
///
/// # Safety
/// Deve ser chamado na thread de UI dona de `hwnd`, no máximo uma vez por janela enquanto
/// `GWLP_USERDATA` for zero (ou após `take_window_state::<T>`). `WM_NCDESTROY` deve chamar
/// `take_window_state::<T>(hwnd)` para liberar a referência.
pub unsafe fn set_window_state<T>(hwnd: HWND, state: Rc<RefCell<T>>) {
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(state) as isize);
}

/// Obtém uma referência contada ao estado guardado por `set_window_state::<T>`.
///
/// # Safety
/// `hwnd` deve ter sido inicializado com `set_window_state::<T>` do mesmo tipo `T` e
/// acessado apenas na thread de UI dona da janela.
pub unsafe fn window_state<T>(hwnd: HWND) -> Option<Rc<RefCell<T>>> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<T>;
    if ptr.is_null() {
        return None;
    }
    Rc::increment_strong_count(ptr);
    Some(Rc::from_raw(ptr))
}

/// Remove e devolve o estado guardado por `set_window_state::<T>`, zerando `GWLP_USERDATA`.
///
/// # Safety
/// `hwnd` deve ter sido inicializado com `set_window_state::<T>` do mesmo tipo `T` e
/// acessado apenas na thread de UI dona da janela.
pub unsafe fn take_window_state<T>(hwnd: HWND) -> Option<Rc<RefCell<T>>> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<T>;
    if ptr.is_null() {
        return None;
    }
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    Some(Rc::from_raw(ptr))
}

/// Tira caracteres de controle e limita o tamanho — para textos vindos de
/// arquivos de mods ou da IA, que vão parar em menus, balões e prompts.
pub fn clean_line(s: &str, max_chars: usize) -> String {
    // Também os controles de direção do texto (usados para disfarçar nomes).
    let bidi = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let s: String = s.chars().map(|c| if c.is_control() || bidi(c) { ' ' } else { c }).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max_chars).collect()
}

/// A opção "Efeitos de animação" do Windows (na dúvida, ligada).
pub fn animations_enabled() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};
    let mut on: i32 = 1;
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut on as *mut i32).cast(), 0) };
    ok == 0 || on != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_line_strips_controls_and_limits() {
        assert_eq!(clean_line("  Oi\u{0}\tmundo\u{202e}!\r\n ", 50), "Oi mundo !");
        assert_eq!(clean_line("abcdef", 3), "abc");
    }

    #[test]
    fn setting_change_classifies_without_reading_lparam() {
        const SPI_SETWORKAREA: u32 = 0x002F;
        assert_eq!(setting_change_action(SPI_SETWORKAREA as usize, SPI_SETWORKAREA), SettingChange::WorkArea);
        assert_eq!(setting_change_action(0, SPI_SETWORKAREA), SettingChange::Theme);
        assert_eq!(setting_change_action(0x1234, SPI_SETWORKAREA), SettingChange::Theme);
    }

    #[test]
    fn rc_refcell_state_survives_slot_removal_and_rejects_aliasing() {
        let rc = Rc::new(RefCell::new(10u32));
        let raw = Rc::into_raw(rc);
        // Simula `window_state`: incrementa contagem antes de reconstruir um clone.
        let holder = unsafe {
            Rc::increment_strong_count(raw);
            Rc::from_raw(raw)
        };
        // Simula `take_window_state` durante `WM_NCDESTROY` enquanto `holder` ainda vive.
        let removed = unsafe { Rc::from_raw(raw) };
        drop(removed);
        assert_eq!(*holder.borrow(), 10);
        let mut guard = holder.try_borrow_mut().expect("primeiro borrow");
        assert!(holder.try_borrow_mut().is_err(), "alias mutável deve ser recusado");
        *guard = 42;
        drop(guard);
        assert_eq!(*holder.borrow(), 42);
    }

    #[test]
    fn system_module_caches_handle_for_repeated_calls() {
        let a = system_module("winhttp.dll").expect("winhttp.dll");
        let b = system_module("WINHTTP.DLL").expect("winhttp.dll uppercase");
        assert_eq!(a, b);
        assert!(system_module("stayalone-does-not-exist-12345.dll").is_none());
    }
}
