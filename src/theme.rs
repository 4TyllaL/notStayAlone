//! Cores, fontes e ícones da interface (Configurações e painel da bandeja).
//! Um só lugar para o visual: tons creme e laranja, combinando com os sprites.

use std::{
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};

use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    Graphics::Gdi::*,
    System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
};

use crate::{
    config::Theme,
    win::{ui_font, w},
};

/// Tema escuro ligado (vale para todas as janelas desenhadas pelo app).
static DARK: AtomicBool = AtomicBool::new(false);

pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// Escuro? `Auto` segue o Windows ("Modo dos aplicativos" nas Configurações).
pub fn resolve(theme: Theme) -> bool {
    match theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::Auto => windows_apps_dark(),
    }
}

fn windows_apps_dark() -> bool {
    let mut value = 1u32;
    let mut size = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            w("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut size,
        )
    };
    status == ERROR_SUCCESS && value == 0
}

/// Cada cor em 0xRRGGBB (claro, escuro) — convertida com `colorref` para o GDI
/// ou `argb` para os canvas. Os tons escuros mantêm o calor do creme e do laranja.
macro_rules! colors {
    ($($(#[$doc:meta])* $name:ident: $light:expr, $dark:expr;)*) => {
        $(
            $(#[$doc])*
            pub fn $name() -> u32 {
                if is_dark() { $dark } else { $light }
            }
        )*
    };
}

colors! {
    bg: 0xF6F2EC, 0x1E1B1F;
    sidebar: 0xFBEEDF, 0x262126;
    card: 0xFFFFFF, 0x2A262B;
    border: 0xE7DED3, 0x3E383E;
    text: 0x2B1E2F, 0xF3ECE6;
    muted: 0x6F6874, 0xA89FA9;
    accent: 0xAD4F08, 0xE8823A;
    accent_dark: 0x8F3F05, 0xD9752F;
    accent_soft: 0xFCE7D5, 0x4A3326;
    /// Fundo de botões/blocos neutros.
    soft: 0xF3EEE7, 0x353036;
    /// Realce ao passar o mouse.
    hover: 0xEAE3DA, 0x423B43;
    heart: 0xEF476F, 0xFF5C84;
    danger: 0xC0392B, 0xFF6B5B;
    disabled: 0xB9B2AA, 0x6E666F;
    /// Fundo do botão "Sair" com o mouse em cima.
    danger_soft: 0xFBE3E0, 0x4A2A2A;
    /// Trilho do interruptor desligado.
    switch_off: 0x8C8279, 0x7D7482;
    /// Parte vazia das barras de progresso (mais clara que o trilho, para a cheia aparecer).
    meter_track: 0xC9C1B8, 0x5A525B;
    /// Anel de foco dentro dos botões laranja.
    focus_ring: 0xFFFFFF, 0x1E1B1F;
    /// Texto e ícones sobre o laranja (no escuro o laranja é claro: tinta escura).
    on_accent: 0xFFFFFF, 0x1E1B1F;
    /// Bolinha dos interruptores.
    knob: 0xFFFFFF, 0xF3ECE6;
}

/// 0xRRGGBB → COLORREF do GDI (0x00BBGGRR).
pub const fn colorref(c: u32) -> u32 {
    (c >> 16) & 0xFF | (c & 0xFF00) | (c & 0xFF) << 16
}

/// 0xRRGGBB → pixel opaco dos canvas (0xAARRGGBB).
pub const fn argb(c: u32) -> u32 {
    0xFF00_0000 | c
}

/// Ícones da fonte de símbolos do Windows (Segoe Fluent Icons / Segoe MDL2 Assets).
pub mod icon {
    pub const HOME: char = '\u{E80F}';
    pub const BELL: char = '\u{EA8F}';
    pub const CHAT: char = '\u{E8BD}';
    pub const PALETTE: char = '\u{E790}';
    pub const PUZZLE: char = '\u{EA86}';
    pub const SHOP: char = '\u{E719}';
    /// "Diagnóstico" (linha de batimento): uso do PC.
    pub const GAUGE: char = '\u{E9D9}';
    pub const SETTINGS: char = '\u{E713}';
    pub const FOOD: char = '\u{EC32}';
    pub const GAME: char = '\u{E7FC}';
    pub const TIMER: char = '\u{E916}';
    pub const MUTE: char = '\u{E74F}';
    pub const HIDE: char = '\u{ED1A}';
    pub const WATER: char = '\u{EB42}';
    pub const INFO: char = '\u{E946}';
    pub const CALENDAR: char = '\u{E787}';
    pub const POWER: char = '\u{E7E8}';
    pub const CHEVRON: char = '\u{E76C}';
    pub const SEND: char = '\u{E724}';
    pub const ADD: char = '\u{E710}';
    pub const MORE: char = '\u{E712}';
    pub const HEART_FULL: char = '\u{EB52}';
    pub const HEART_EMPTY: char = '\u{EB51}';
}

/// Fonte de ícones: a do Windows 11 se existir, senão a do Windows 10.
pub unsafe fn icon_font(height: i32) -> HFONT {
    for face in ["Segoe Fluent Icons", "Segoe MDL2 Assets"] {
        let font = CreateFontW(
            -height,
            0,
            0,
            0,
            FW_NORMAL as _,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            ANTIALIASED_QUALITY as _,
            (DEFAULT_PITCH | FF_DONTCARE) as _,
            w(face).as_ptr(),
        );
        if has_face(font, face) {
            return font;
        }
        DeleteObject(font);
    }
    ui_font(height, FW_NORMAL)
}

/// O Windows trocou a fonte pedida por outra (ela não está instalada)?
unsafe fn has_face(font: HFONT, face: &str) -> bool {
    let dc = CreateCompatibleDC(null_mut());
    let old = SelectObject(dc, font);
    let mut name = [0u16; 64];
    let n = GetTextFaceW(dc, name.len() as i32, name.as_mut_ptr());
    SelectObject(dc, old);
    DeleteDC(dc);
    let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    n > 0 && String::from_utf16_lossy(&name[..len]).eq_ignore_ascii_case(face)
}

/// Os testes que trocam o tema não rodam ao mesmo tempo.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Contraste WCAG entre duas cores 0xRRGGBB (1 a 21).
#[cfg(test)]
pub fn contrast(a: u32, b: u32) -> f64 {
    let lum = |c: u32| {
        let channel = |v: u32| {
            let s = f64::from(v & 0xFF) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(c >> 16) + 0.7152 * channel(c >> 8) + 0.0722 * channel(c)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SA-031: 4,5:1 para texto, 3:1 para o que não é texto, nos dois temas.
    #[test]
    fn both_themes_meet_contrast_thresholds() {
        let _theme = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut failures = Vec::new();
        for dark in [false, true] {
            set_dark(dark);
            let text = [
                ("rótulo no laranja", on_accent(), accent()),
                ("rótulo no laranja pressionado", on_accent(), accent_dark()),
                ("laranja no cartão", accent(), card()),
                ("laranja na barra lateral", accent(), sidebar()),
                ("laranja escuro no cartão", accent_dark(), card()),
                ("texto no destaque suave", self::text(), accent_soft()),
            ];
            let shapes = [
                ("foco no cartão", accent(), card()),
                ("foco no fundo", accent(), bg()),
                ("anel dentro do botão laranja", focus_ring(), accent()),
                ("trilho desligado no cartão", switch_off(), card()),
                ("trilho desligado no fundo", switch_off(), bg()),
                ("bolinha no trilho desligado", knob(), switch_off()),
                ("bolinha no trilho ligado", on_accent(), accent()),
            ];
            for (list, min) in [(&text[..], 4.5), (&shapes[..], 3.0)] {
                for (name, a, b) in list {
                    let ratio = contrast(*a, *b);
                    if ratio < min {
                        failures.push(format!("{name} (escuro={dark}): {ratio:.2} < {min}"));
                    }
                }
            }
        }
        set_dark(false);
        assert!(failures.is_empty(), "{}", failures.join("; "));
    }

    #[test]
    fn color_conversions() {
        assert_eq!(colorref(0x112233), 0x332211);
        assert_eq!(argb(0x112233), 0xFF112233);
    }
}
