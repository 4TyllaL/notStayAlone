//! Peças de interface compartilhadas pelas janelas comuns (Configurações e a
//! primeira abertura): botões e interruptores desenhados à mão e o tema escuro
//! dos controles nativos.

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, ClientToScreen, EndPaint, ExcludeClipRect, GetWindowDC, InvalidateRect, RedrawWindow, ReleaseDC, RDW_FRAME, RDW_INVALIDATE, RDW_ALLCHILDREN, MapWindowPoints, MonitorFromPoint, MONITOR_DEFAULTTONEAREST, SetTextColor, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, HDC,
        HFONT, PAINTSTRUCT,
    },
    UI::{
        Controls::{
            CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, CDRF_NOTIFYITEMDRAW, DRAWITEMSTRUCT, LVM_GETCOLUMNWIDTH, LVM_GETHEADER, LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH,
            LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR, NMCUSTOMDRAW, NMHDR, NM_CUSTOMDRAW, ODS_DISABLED, ODS_FOCUS, ODS_NOFOCUSRECT,
            ODS_SELECTED, WM_MOUSELEAVE,
        },
        HiDpi::{GetDpiForMonitor, GetDpiForSystem, GetDpiForWindow, MDT_EFFECTIVE_DPI},
        Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::{
            GetWindow, GW_CHILD, GW_HWNDNEXT, SWP_NOACTIVATE, WM_SETFONT, GetClassNameW, BM_GETCHECK, BS_TYPEMASK, GWL_STYLE, UISF_HIDEFOCUS, WM_QUERYUISTATE, GetClientRect, GetWindowLongW, GetWindowRect, SendMessageW, SetWindowPos, GWL_EXSTYLE,
            SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_NCCALCSIZE, WM_NCPAINT,
            WS_EX_CLIENTEDGE, CB_GETCURSEL, CB_GETDROPPEDSTATE, CB_GETLBTEXT, CB_GETLBTEXTLEN, WM_ENABLE, WM_ERASEBKGND,
            WM_GETFONT, WM_KILLFOCUS, WM_MOUSEMOVE, WM_NOTIFY, WM_PAINT, WM_SETFOCUS,
        },
    },
};

use std::ptr::null_mut;

use crate::{
    gfx::Canvas,
    theme::{self, argb},
    win::{self, text_of, w},
};

/// Como um botão aparece.
pub struct ButtonStyle {
    /// A ação principal da área (laranja); os outros são brancos com borda.
    pub primary: bool,
    /// Cor atrás do botão (aparece nos cantos arredondados).
    pub background: u32,
    pub font: HFONT,
    pub bold: HFONT,
    pub dpi: u32,
}

/// Desenha um botão `BS_OWNERDRAW` (resposta ao `WM_DRAWITEM`).
pub unsafe fn draw_button(di: &DRAWITEMSTRUCT, style: &ButtonStyle) {
    let s = |v: i32| v * style.dpi as i32 / 96;
    let r = di.rcItem;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let pressed = di.itemState & ODS_SELECTED != 0;
    let disabled = di.itemState & ODS_DISABLED != 0;
    let focused = di.itemState & ODS_FOCUS != 0 && di.itemState & ODS_NOFOCUSRECT == 0;
    let radius = s(7);
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill(0, 0, w, h, argb(style.background));
    let ink = if disabled {
        c.card((0, 0, w, h), radius, argb(theme::soft()), argb(theme::border()));
        theme::disabled()
    } else if style.primary {
        c.round_rect(0, 0, w, h, radius, argb(if pressed { theme::accent_dark() } else { theme::accent() }));
        if focused {
            // Anel por dentro: mostra o foco do teclado sem sair do laranja.
            c.round_rect(s(2), s(2), w - s(4), h - s(4), radius - 2, argb(theme::focus_ring()));
            c.round_rect(s(4), s(4), w - s(8), h - s(8), radius - 4, argb(if pressed { theme::accent_dark() } else { theme::accent() }));
        }
        theme::on_accent()
    } else {
        let fill = argb(if pressed { theme::hover() } else { theme::card() });
        if focused {
            c.round_rect(0, 0, w, h, radius, argb(theme::accent()));
            c.round_rect(s(2), s(2), w - s(4), h - s(4), radius - 2, fill);
        } else {
            c.card((0, 0, w, h), radius, fill, argb(theme::border()));
        }
        theme::text()
    };
    let font = if style.primary { style.bold } else { style.font };
    c.text(font, &text_of(di.hwndItem), RECT { left: 0, top: 0, right: w, bottom: h }, ink, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    c.blit(di.hDC, r.left, r.top);
}

/// Estilo dos interruptores.
/// Caixa de marcar do Windows (dá ao leitor de tela a função e o estado) com o
/// desenho trocado em `toggle_custom_draw`.
pub const TOGGLE_STYLE: u32 = windows_sys::Win32::UI::WindowsAndMessaging::BS_AUTOCHECKBOX as u32;

/// Passa os controles de `parent` da escala `old` para `new`: posição, tamanho,
/// largura das colunas das listas e fontes (`fonts`: (antiga, nova)).
pub unsafe fn rescale_children(parent: HWND, old: u32, new: u32, fonts: &[(HFONT, HFONT)]) {
    let scale = |v: i32| v * new as i32 / old.max(1) as i32;
    let mut child = GetWindow(parent, GW_CHILD);
    while !child.is_null() {
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(child, &mut r);
        MapWindowPoints(null_mut(), parent, (&mut r as *mut RECT).cast(), 2);
        let used = SendMessageW(child, WM_GETFONT, 0, 0) as HFONT;
        if let Some(&(_, font)) = fonts.iter().find(|f| f.0 == used) {
            SendMessageW(child, WM_SETFONT, font as WPARAM, 0);
        }
        SetWindowPos(child, null_mut(), scale(r.left), scale(r.top), scale(r.right - r.left), scale(r.bottom - r.top), SWP_NOZORDER | SWP_NOACTIVATE);
        let mut class = [0u16; 16];
        let len = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32) as usize;
        if String::from_utf16_lossy(&class[..len]) == "SysListView32" {
            for i in 0.. {
                let width = SendMessageW(child, LVM_GETCOLUMNWIDTH, i, 0) as i32;
                if width == 0 {
                    break;
                }
                SendMessageW(child, LVM_SETCOLUMNWIDTH, i, scale(width) as LPARAM);
            }
        }
        child = GetWindow(child, GW_HWNDNEXT);
    }
}

/// Resposta ao `WM_DPICHANGED`: põe a janela no retângulo que o Windows sugere.
pub unsafe fn apply_suggested_rect(window: HWND, lp: LPARAM) {
    let r = &*(lp as *const RECT);
    SetWindowPos(window, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    RedrawWindow(window, std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN);
}

/// Escala do monitor onde o ponto está.
pub unsafe fn dpi_at(point: POINT) -> u32 {
    let (mut x, mut y) = (0, 0);
    let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
    if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) == 0 && x != 0 {
        x
    } else {
        GetDpiForSystem()
    }
}

/// Se o controle é um dos interruptores.
pub unsafe fn is_toggle(control: HWND) -> bool {
    let mut class = [0u16; 8];
    let len = GetClassNameW(control, class.as_mut_ptr(), class.len() as i32) as usize;
    let kind = GetWindowLongW(control, GWL_STYLE) as u32 & BS_TYPEMASK as u32;
    String::from_utf16_lossy(&class[..len]).eq_ignore_ascii_case("BUTTON") && kind == TOGGLE_STYLE
}

/// Resposta ao `NM_CUSTOMDRAW` de um interruptor: pinta tudo e dispensa o
/// desenho padrão da caixa de marcar.
pub unsafe fn toggle_custom_draw(cd: &NMCUSTOMDRAW, style: &ButtonStyle) -> LRESULT {
    if cd.dwDrawStage != CDDS_PREPAINT {
        return CDRF_DODEFAULT as LRESULT;
    }
    let control = cd.hdr.hwndFrom;
    let on = SendMessageW(control, BM_GETCHECK, 0, 0) == 1;
    let cues = SendMessageW(control, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
    let focused = GetFocus() == control && cues;
    draw_toggle(cd.hdc, cd.rc, &text_of(control), on, IsWindowEnabled(control) == 0, focused, style);
    CDRF_SKIPDEFAULT as LRESULT
}

/// Interruptor com rótulo (substitui as caixinhas de marcar, que o Windows não
/// deixa pintar direito no tema escuro).
pub unsafe fn draw_toggle(dc: HDC, r: RECT, text: &str, on: bool, disabled: bool, focused: bool, style: &ButtonStyle) {
    let s = |v: i32| v * style.dpi as i32 / 96;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill(0, 0, w, h, argb(style.background));
    // 16 de altura: com o anel (3 para cada lado) cabe nos 22 do controle.
    let (sw, sh) = (s(32), s(16));
    let (sx, sy) = (s(4), (h - sh) / 2);
    if focused {
        // Anel com folga em volta: não se confunde com o trilho laranja.
        c.round_rect(sx - s(3), sy - s(3), sw + s(6), sh + s(6), sh / 2 + s(3), argb(theme::accent()));
        c.round_rect(sx - s(1), sy - s(1), sw + s(2), sh + s(2), sh / 2 + s(1), argb(style.background));
    }
    let track = if disabled { theme::disabled() } else if on { theme::accent() } else { theme::switch_off() };
    c.round_rect(sx, sy, sw, sh, sh / 2, argb(track));
    let knob = sh - s(6);
    let kx = if on { sx + sw - knob - s(3) } else { sx + s(3) };
    c.round_rect(kx, sy + s(3), knob, knob, knob / 2, argb(if on && !disabled { theme::on_accent() } else { theme::knob() }));
    let ink = if disabled { theme::disabled() } else { theme::text() };
    let label = RECT { left: sx + sw + s(10), top: 0, right: w, bottom: h };
    c.text(style.font, text, label, ink, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    c.blit(dc, r.left, r.top);
}

/// Deixa um controle nativo (campo, lista, seletor) no tema atual.
pub unsafe fn theme_control(control: HWND, class: &str) {
    if class == "COMBOBOX" {
        // A caixa fechada é desenhada à mão (igual aos botões); a lista aberta segue nativa.
        SetWindowSubclass(control, Some(combo_proc), 2, 0);
    }
    if class == "EDIT" && GetWindowLongW(control, GWL_EXSTYLE) as u32 & WS_EX_CLIENTEDGE != 0 {
        // Campo de uma linha: a borda 3D do Windows vira um cartão arredondado.
        SetWindowSubclass(control, Some(edit_proc), 3, 0);
        SetWindowPos(control, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
    }
    if !theme::is_dark() {
        return;
    }
    let sub = match class {
        "EDIT" | "COMBOBOX" => "DarkMode_CFD",
        _ => "DarkMode_Explorer",
    };
    set_window_theme(control, sub);
    if class == "SysListView32" {
        let (bg, ink) = (theme::colorref(theme::card()), theme::colorref(theme::text()));
        SendMessageW(control, LVM_SETBKCOLOR, 0, bg as LPARAM);
        SendMessageW(control, LVM_SETTEXTBKCOLOR, 0, bg as LPARAM);
        SendMessageW(control, LVM_SETTEXTCOLOR, 0, ink as LPARAM);
        let header = SendMessageW(control, LVM_GETHEADER, 0, 0) as HWND;
        if !header.is_null() {
            set_window_theme(header, "DarkMode_ItemsView");
            // O tema escuro pinta o fundo do cabeçalho, mas deixa o texto escuro:
            // a lista passa a pintar o texto dos títulos das colunas com a cor do tema.
            SetWindowSubclass(control, Some(list_proc), 1, 0);
        }
    }
}

/// A lista recebe as notificações do próprio cabeçalho: na hora de desenhar cada
/// título de coluna, troca a cor do texto.
unsafe extern "system" fn list_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_NOTIFY {
        let header = SendMessageW(hwnd, LVM_GETHEADER, 0, 0) as HWND;
        let hdr = &*(lp as *const NMHDR);
        if hdr.hwndFrom == header && hdr.code == NM_CUSTOMDRAW {
            let draw = &*(lp as *const NMCUSTOMDRAW);
            match draw.dwDrawStage {
                CDDS_PREPAINT => return CDRF_NOTIFYITEMDRAW as LRESULT,
                CDDS_ITEMPREPAINT => {
                    SetTextColor(draw.hdc, theme::colorref(theme::text()));
                    return CDRF_DODEFAULT as LRESULT;
                }
                _ => {}
            }
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// `SetWindowTheme` da uxtheme.dll, carregada só de System32.
unsafe fn set_window_theme(control: HWND, sub: &str) {
    type SetTheme = unsafe extern "system" fn(HWND, *const u16, *const u16) -> i32;
    let Some(proc) = win::system_proc("uxtheme.dll", c"SetWindowTheme") else { return };
    let set: SetTheme = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetTheme>(proc);
    set(control, w(sub).as_ptr(), std::ptr::null());
}

/// Liga o modo escuro dos controles do Windows neste processo (listas suspensas,
/// barras de rolagem). É uma função sem nome da uxtheme.dll (ordinal 135); se
/// não existir nesta versão do Windows, nada muda.
pub unsafe fn allow_dark_mode(dark: bool) {
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    if let Some(proc) = win::system_proc_ordinal("uxtheme.dll", 135) {
        let set: SetPreferredAppMode = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPreferredAppMode>(proc);
        set(if dark { 2 } else { 0 }); // 2 = sempre escuro, 0 = padrão
    }
}

/// Seletor fechado no estilo do app: cartão arredondado, texto do item escolhido e
/// uma setinha; borda laranja com foco ou aberto.
unsafe extern "system" fn combo_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            paint_combo(hwnd, dc);
            EndPaint(hwnd, &ps);
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_MOUSELEAVE => {
            if msg == WM_MOUSELEAVE {
                HOT.store(0, std::sync::atomic::Ordering::Relaxed);
            }
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            InvalidateRect(hwnd, std::ptr::null(), 0);
            return r;
        }
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut track);
            if HOT.swap(hwnd as isize, std::sync::atomic::Ordering::Relaxed) != hwnd as isize {
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

/// O seletor com o mouse em cima (um por vez).
static HOT: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

unsafe fn paint_combo(hwnd: HWND, dc: HDC) {
    let mut r: RECT = std::mem::zeroed();
    GetClientRect(hwnd, &mut r);
    let (w, h) = (r.right.max(1), r.bottom.max(1));
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let s = |v: i32| v * dpi / 96;
    let enabled = IsWindowEnabled(hwnd) != 0;
    let open = SendMessageW(hwnd, CB_GETDROPPEDSTATE, 0, 0) != 0;
    let focused = GetFocus() == hwnd;
    let hot = HOT.load(std::sync::atomic::Ordering::Relaxed) == hwnd as isize;
    let mut c = Canvas::new(w, h);
    c.fill(0, 0, w, h, argb(theme::card()));
    let fill = if !enabled { theme::soft() } else if hot || open { theme::hover() } else { theme::soft() };
    let border = if !enabled { theme::border() } else if focused || open { theme::accent() } else { theme::border() };
    c.card((0, 0, w, h), s(7), argb(fill), argb(border));
    // Texto do item escolhido.
    let sel = SendMessageW(hwnd, CB_GETCURSEL, 0, 0);
    let mut label = String::new();
    if sel >= 0 {
        let len = SendMessageW(hwnd, CB_GETLBTEXTLEN, sel as WPARAM, 0).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        SendMessageW(hwnd, CB_GETLBTEXT, sel as WPARAM, buf.as_mut_ptr() as LPARAM);
        label = String::from_utf16_lossy(&buf[..len]);
    }
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as HFONT;
    let ink = if enabled { theme::text() } else { theme::disabled() };
    let text = RECT { left: s(10), top: 0, right: w - s(30), bottom: h };
    c.text(font, &label, text, ink, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    // Setinha (um "v" de 2 px), virada para cima com a lista aberta.
    let (ax, ay, aw) = (w - s(20), h / 2, s(4));
    let stroke = s(2).max(2);
    let arrow = argb(if enabled { theme::muted() } else { theme::disabled() });
    for i in 0..=aw {
        let dy = if open { aw - i } else { i } - aw / 2;
        c.fill(ax + i, ay + dy - stroke / 2, stroke, stroke, arrow);
        c.fill(ax + 2 * aw - i, ay + dy - stroke / 2, stroke, stroke, arrow);
    }
    c.blit(dc, 0, 0);
}
/// Campo de texto no estilo do app: margem por dentro e moldura arredondada pintada
/// na área não cliente (o texto e o cursor continuam nativos).
unsafe extern "system" fn edit_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            let dpi = GetDpiForWindow(hwnd).max(96) as i32;
            let r = &mut *(lp as *mut RECT);
            let (h, v) = (6 * dpi / 96, ((r.bottom - r.top) - 20 * dpi / 96).max(2) / 2);
            r.left += h;
            r.right -= h;
            r.top += v;
            r.bottom -= v;
            return 0;
        }
        WM_NCPAINT => {
            paint_edit_frame(hwnd);
            return 0;
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            let r = DefSubclassProc(hwnd, msg, wp, lp);
            RedrawWindow(hwnd, std::ptr::null(), null_mut(), RDW_FRAME | RDW_INVALIDATE);
            return r;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn paint_edit_frame(hwnd: HWND) {
    let (mut win, mut client): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
    GetWindowRect(hwnd, &mut win);
    GetClientRect(hwnd, &mut client);
    let mut origin = POINT { x: 0, y: 0 };
    ClientToScreen(hwnd, &mut origin);
    let (w, h) = ((win.right - win.left).max(1), (win.bottom - win.top).max(1));
    let (cx, cy) = (origin.x - win.left, origin.y - win.top);
    let dpi = GetDpiForWindow(hwnd).max(96) as i32;
    let enabled = IsWindowEnabled(hwnd) != 0;
    let focused = GetFocus() == hwnd;
    // Sem realce ao passar o mouse: rastrear a saída do mouse num campo com moldura
    // própria gerava um laço de mensagens que deixava outros controles sem pintar.
    let border = if enabled && focused { theme::accent() } else { theme::border() };
    let mut c = Canvas::new(w, h);
    c.fill(0, 0, w, h, argb(theme::card()));
    c.card((0, 0, w, h), 7 * dpi / 96, argb(theme::card()), argb(border));
    if focused {
        // Sublinhado laranja de 2 px, como nos campos do Windows 11.
        c.round_rect(7 * dpi / 96, h - 2, w - 14 * dpi / 96, 2, 1, argb(theme::accent()));
    }
    let dc = GetWindowDC(hwnd);
    ExcludeClipRect(dc, cx, cy, cx + client.right, cy + client.bottom);
    c.blit(dc, 0, 0);
    ReleaseDC(hwnd, dc);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, SelectObject,
    };

    /// Desenha numa imagem em memória (nenhuma janela) e devolve os pixels.
    unsafe fn render(state: u32, draw: &dyn Fn(&DRAWITEMSTRUCT)) -> Vec<u32> {
        let (w, h) = (120, 22); // a altura real dos interruptores
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        ReleaseDC(null_mut(), screen);
        let old = SelectObject(dc, bitmap);
        let mut di: DRAWITEMSTRUCT = std::mem::zeroed();
        di.hDC = dc;
        di.rcItem = RECT { left: 0, top: 0, right: w, bottom: h };
        di.itemState = state;
        draw(&di);
        let pixels = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| theme::colorref(GetPixel(dc, x, y))).collect();
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
        pixels
    }

    type Draw = Box<dyn Fn(&DRAWITEMSTRUCT)>;

    fn style(primary: bool) -> ButtonStyle {
        ButtonStyle { primary, background: theme::card(), font: null_mut(), bold: null_mut(), dpi: 96 }
    }

    /// SA-031: com o foco do teclado, muitos pixels mudam com contraste de 3:1.
    #[test]
    fn keyboard_focus_is_visible_on_buttons_and_switches() {
        let _theme = theme::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut failures = Vec::new();
        for dark in [false, true] {
            theme::set_dark(dark);
            let cases: [(&str, Draw); 4] = [
                ("botão", Box::new(|di| unsafe { draw_button(di, &style(false)) })),
                ("botão principal", Box::new(|di| unsafe { draw_button(di, &style(true)) })),
                ("interruptor ligado", Box::new(|di| unsafe { draw_toggle(di.hDC, di.rcItem, "", true, false, di.itemState & ODS_FOCUS != 0, &style(false)) })),
                ("interruptor desligado", Box::new(|di| unsafe { draw_toggle(di.hDC, di.rcItem, "", false, false, di.itemState & ODS_FOCUS != 0, &style(false)) })),
            ];
            for (name, draw) in &cases {
                let (plain, focused) = unsafe { (render(0, draw), render(ODS_FOCUS, draw)) };
                let strong = plain.iter().zip(&focused).filter(|(a, b)| theme::contrast(**a, **b) >= 3.0).count();
                if strong < 60 {
                    failures.push(format!("{name} (escuro={dark}): {strong} pixels"));
                }
            }
        }
        theme::set_dark(false);
        assert!(failures.is_empty(), "{}", failures.join("; "));
    }
}

#[cfg(test)]
mod scaling {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::{DeleteObject, MapWindowPoints};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// SA-037: ao mudar de monitor, controles e fontes acompanham a escala.
    #[test]
    fn controls_and_fonts_follow_the_new_scale() {
        unsafe {
            let parent = CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 400, 300, null_mut(), null_mut(), null_mut(), std::ptr::null());
            let child = CreateWindowExW(0, w("BUTTON").as_ptr(), w("x").as_ptr(), WS_CHILD | WS_VISIBLE, 10, 20, 100, 30, parent, null_mut(), null_mut(), std::ptr::null());
            let (small, big) = (win::ui_font(12, 400), win::ui_font(18, 400));
            SendMessageW(child, WM_SETFONT, small as WPARAM, 0);
            rescale_children(parent, 96, 144, &[(small, big)]);
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(child, &mut r);
            MapWindowPoints(null_mut(), parent, (&mut r as *mut RECT).cast(), 2);
            let font = SendMessageW(child, WM_GETFONT, 0, 0) as HFONT;
            DestroyWindow(parent);
            DeleteObject(small);
            DeleteObject(big);
            assert_eq!((r.left, r.top, r.right - r.left, r.bottom - r.top), (15, 30, 150, 45));
            assert_eq!(font, big);
        }
    }
}

#[cfg(test)]
mod accessibility {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// O leitor de tela só sabe que é um interruptor, e se está ligado, quando
    /// o próprio controle do Windows é uma caixa de marcar com o estado.
    #[test]
    fn a_toggle_is_a_check_box_that_holds_its_state() {
        unsafe {
            let class = w("BUTTON");
            // Pai escondido: nada aparece na tela.
            let parent = CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 120, 40, null_mut(), null_mut(), null_mut(), std::ptr::null());
            let toggle = CreateWindowExW(0, class.as_ptr(), w("x").as_ptr(), WS_CHILD | WS_VISIBLE | TOGGLE_STYLE, 0, 0, 100, 22, parent, null_mut(), null_mut(), std::ptr::null());
            assert!(!toggle.is_null());
            assert_eq!(SendMessageW(toggle, BM_GETCHECK, 0, 0), 0);
            SendMessageW(toggle, WM_KEYDOWN, 0x20, 0);
            SendMessageW(toggle, WM_KEYUP, 0x20, 0);
            let after_click = SendMessageW(toggle, BM_GETCHECK, 0, 0);
            SendMessageW(toggle, BM_SETCHECK, 0, 0);
            let after_reset = SendMessageW(toggle, BM_GETCHECK, 0, 0);
            DestroyWindow(parent);
            assert_eq!((after_click, after_reset), (1, 0));
        }
    }
}
