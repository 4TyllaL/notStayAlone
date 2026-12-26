//! Boas-vindas: aparece só na primeira vez que o app abre (sem config.ini).
//! Três passos — escolher o mascote, os lembretes e (opcional) a chave da IA —
//! e o resultado vai para o app pelo `mailbox` (`WM_WELCOME_DONE`).

use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
};

use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{CheckRadioButton, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, EM_LIMITTEXT, EM_SETCUEBANNER, NMCUSTOMDRAW, NMHDR, NM_CUSTOMDRAW},
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
        Input::KeyboardAndMouse::{GetFocus, SetFocus},
        Shell::ShellExecuteW,
        WindowsAndMessaging::*,
    },
};

use crate::{
    gfx::Canvas,
    mailbox,
    pack::{self, PackInfo},
    secret,
    sprite::{Frame, PIXELS},
    theme::{self, argb},
    lang::{fill, tr},
    ui,
    win::{self, text_of, ui_font, w},
};

/// Terminou (ou fechou): as escolhas (`Choices`) vão para o app pelo `mailbox`.
pub const WM_WELCOME_DONE: u32 = WM_APP + 13;
/// Clicou num mascote do primeiro passo: o id (`String`) vai para o app pelo
/// `mailbox`, que já troca o mascote da tela.
pub const WM_WELCOME_MASCOT: u32 = WM_APP + 15;

const WIDTH: i32 = 560;
const HEIGHT: i32 = 470;
const STEPS: usize = 3;
/// Mascotes mostrados no primeiro passo (os embutidos).
const TILES: usize = 4;
const TILE: i32 = 96;
const TILE_GAP: i32 = 16;
const TILE_TOP: i32 = 150;
const OPTION_PAD: i32 = 8;

const IDC_BACK: i32 = 10;
const IDC_NEXT: i32 = 11;
const IDC_WATER: i32 = 20;
const IDC_STRETCH: i32 = 21;
const IDC_EYES: i32 = 22;
const IDC_AUTOSTART: i32 = 23;
const IDC_GETKEY: i32 = 30;
const IDC_KEY: i32 = 31;

/// O que você escolheu.
pub struct Choices {
    pub mascot: String,
    /// Água, alongar, olhos.
    pub reminders: [bool; 3],
    pub autostart: bool,
}

/// (título, texto) de cada passo.
const TEXTS: [(&str, &str); STEPS] = [
    (
        "Oi! Eu sou o !StayAlone",
        "Um mascote que te faz companhia enquanto você usa o PC. Escolha quem vai morar na sua área de trabalho:",
    ),
    (
        "Como eu posso ajudar",
        "Lembretes gentis, contados só enquanto você usa o PC. Dá para mudar tudo depois nas Configurações.",
    ),
    (
        "Quer conversar comigo?",
        "Opcional: com uma chave gratuita do Google Gemini você conversa com o mascote e ele até desenha mascotes novos.",
    ),
];

struct State {
    owner: HWND,
    dpi: u32,
    step: usize,
    packs: Vec<(PackInfo, Vec<u32>)>,
    chosen: usize,
    font: HFONT,
    bold: HFONT,
    title: HFONT,
    brush: HBRUSH,
    /// (passo, controle): só os do passo atual aparecem.
    pages: Vec<(usize, HWND)>,
    done: bool,
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            for object in [self.font, self.bold, self.title, self.brush] {
                DeleteObject(object);
            }
        }
    }
}

thread_local! {
    static OPEN: Cell<HWND> = const { Cell::new(null_mut()) };
}

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

unsafe fn state_rc(hwnd: HWND) -> Option<Rc<RefCell<State>>> {
    win::window_state::<State>(hwnd)
}

/// Tab/Enter/Esc como numa caixa de diálogo.
pub fn is_dialog_message(msg: &MSG) -> bool {
    let hwnd = OPEN.with(Cell::get);
    !hwnd.is_null() && unsafe { IsDialogMessageW(hwnd, msg) } != 0
}

/// Abre as boas-vindas com `current` pré-selecionado.
pub unsafe fn open(owner: HWND, current: &str, icon: HICON) {
    if !OPEN.with(Cell::get).is_null() {
        return;
    }
    let hinstance = GetModuleHandleW(null());
    let class = w("StayAloneWelcome");
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        hInstance: hinstance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hIcon: icon,
        hIconSm: icon,
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassExW(&wc);

    let dpi = GetDpiForSystem();
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rect = RECT { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
    AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi);
    let (ww, wh) = (rect.right - rect.left, rect.bottom - rect.top);
    let mut work: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
    let (x, y) = (work.left + (work.right - work.left - ww) / 2, (work.top + (work.bottom - work.top - wh) / 2).max(work.top));
    let hwnd = CreateWindowExW(0, class.as_ptr(), w(tr("Bem-vindo — !StayAlone")).as_ptr(), style, x, y, ww, wh, null_mut(), null_mut(), hinstance, null());
    if hwnd.is_null() {
        return;
    }
    win::caption_color(hwnd, theme::bg());
    win::dark_title(hwnd, theme::is_dark());

    let packs: Vec<(PackInfo, Vec<u32>)> = pack::list()
        .into_iter()
        .take(TILES)
        .map(|info| {
            let pixels = pack::load(&info).map_or_else(|_| vec![0; PIXELS], |p| p.art.pixels(Frame::Idle));
            (info, pixels)
        })
        .collect();
    let chosen = packs.iter().position(|(p, _)| p.id == current).unwrap_or(0);
    let st = Rc::new(RefCell::new(State {
        owner,
        dpi,
        step: 0,
        packs,
        chosen,
        font: ui_font(scale(15, dpi), FW_NORMAL),
        bold: ui_font(scale(15, dpi), FW_SEMIBOLD),
        title: ui_font(scale(24, dpi), FW_SEMIBOLD),
        brush: CreateSolidBrush(theme::colorref(theme::card())),
        pages: Vec::new(),
        done: false,
    }));
    win::set_window_state(hwnd, st);
    OPEN.with(|o| o.set(hwnd));
    build(hwnd);
    show_step(hwnd, 0);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn build(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (dpi, font) = {
        let st = rc.borrow();
        (st.dpi, st.font)
    };
    let s = |v: i32| scale(v, dpi);
    let mut pages = Vec::new();
    let mut add = |step: Option<usize>, class: &str, text: &str, style: u32, rect: (i32, i32, i32, i32), id: i32| {
        let (x, y, cw, ch) = rect;
        let ex = if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 };
        let control = CreateWindowExW(
            ex,
            w(class).as_ptr(),
            w(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            s(x),
            s(y),
            s(cw),
            s(ch),
            hwnd,
            id as isize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(control, WM_SETFONT, font as WPARAM, 1);
        ui::theme_control(control, class);
        if let Some(p) = step {
            pages.push((p, control));
        }
        control
    };
    let names: Vec<String> = rc.borrow().packs.iter().map(|(p, _)| p.name.clone()).collect();
    let chosen = rc.borrow().chosen;
    let options = add_mascot_options(hwnd, &names.iter().map(String::as_str).collect::<Vec<_>>(), dpi);
    CheckRadioButton(hwnd, IDC_MASCOT_FIRST, IDC_MASCOT_FIRST + options.len() as i32 - 1, IDC_MASCOT_FIRST + chosen as i32);
    // Interruptores e botões são desenhados aqui (`WM_DRAWITEM`).
    let button = BS_OWNERDRAW as u32 | WS_TABSTOP;
    let labels = [tr("Lembrar de beber água (a cada 45 min)"), tr("Lembrar de alongar (a cada 60 min)"), tr("Lembrar de descansar os olhos (a cada 20 min)")];
    for (i, label) in labels.into_iter().enumerate() {
        add(Some(1), "BUTTON", label, ui::TOGGLE_STYLE | WS_TABSTOP, (44, 160 + i as i32 * 32, 440, 24), IDC_WATER + i as i32);
    }
    add(Some(1), "BUTTON", tr("Abrir junto com o Windows"), ui::TOGGLE_STYLE | WS_TABSTOP, (44, 270, 440, 24), IDC_AUTOSTART);

    for id in [IDC_WATER, IDC_STRETCH] {
        SendMessageW(GetDlgItem(hwnd, id), BM_SETCHECK, 1, 0);
    }

    add(Some(2), "BUTTON", tr("Criar uma chave grátis"), button, (44, 176, 200, 32), IDC_GETKEY);
    let key = add(Some(2), "EDIT", "", ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32 | WS_TABSTOP, (44, 250, 330, 26), IDC_KEY);
    SendMessageW(key, EM_SETCUEBANNER, 1, w(tr("cole a chave aqui (opcional)")).as_ptr() as LPARAM);
    SendMessageW(key, EM_LIMITTEXT, 512, 0);

    add(None, "BUTTON", tr("Voltar"), button, (24, HEIGHT - 58, 110, 34), IDC_BACK);
    add(None, "BUTTON", tr("Próximo"), button, (WIDTH - 24 - 130, HEIGHT - 58, 130, 34), IDC_NEXT);
    pages.extend(options.into_iter().map(|control| (0, control)));
    if let Ok(mut st) = rc.try_borrow_mut() {
        st.pages = pages;
    };
}

unsafe fn show_step(hwnd: HWND, step: usize) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (current, pages) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.step = step.min(STEPS - 1);
        (st.step, st.pages.clone())
    };
    for (p, control) in pages {
        ShowWindow(control, if p == current { SW_SHOW } else { SW_HIDE });
    }
    ShowWindow(GetDlgItem(hwnd, IDC_BACK), if current == 0 { SW_HIDE } else { SW_SHOW });
    let next = if current == STEPS - 1 { tr("Começar!") } else { tr("Próximo") };
    SetWindowTextW(GetDlgItem(hwnd, IDC_NEXT), w(next).as_ptr());
    InvalidateRect(hwnd, null(), 0);
}

const IDC_MASCOT_FIRST: i32 = 40;

/// Cria as opções de mascote do primeiro passo: botões de opção com o nome, que
/// cobrem o desenho e o nome e são pintados em `mascot_custom_draw`.
unsafe fn add_mascot_options(parent: HWND, names: &[&str], dpi: u32) -> Vec<HWND> {
    let items = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let r = option_rect(i, names.len(), dpi);
            let group = if i == 0 { WS_GROUP | WS_TABSTOP } else { 0 };
            CreateWindowExW(
                0,
                w("BUTTON").as_ptr(),
                w(name).as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_AUTORADIOBUTTON as u32 | group,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                parent,
                (IDC_MASCOT_FIRST + i as i32) as isize as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        })
        .collect();
    // Fecha o grupo: as setas ficam entre os mascotes.
    CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_CHILD | WS_GROUP, 0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null());
    items
}

/// Desenho de um mascote: o quadro, o bicho e o nome.
unsafe fn mascot_custom_draw(cd: &NMCUSTOMDRAW, st: &State, i: usize) -> LRESULT {
    if cd.dwDrawStage != CDDS_PREPAINT {
        return CDRF_DODEFAULT as LRESULT;
    }
    let Some((info, pixels)) = st.packs.get(i) else { return CDRF_DODEFAULT as LRESULT };
    let control = cd.hdr.hwndFrom;
    let s = |v: i32| scale(v, st.dpi);
    let (w, h) = (cd.rc.right - cd.rc.left, cd.rc.bottom - cd.rc.top);
    let (size, x) = (s(TILE), s(OPTION_PAD));
    let selected = i == st.chosen;
    let focused = GetFocus() == control && SendMessageW(control, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill(0, 0, w, h, argb(theme::card()));
    if selected {
        c.round_rect(x, 0, size, size, s(16), argb(theme::accent()));
        c.round_rect(x + s(3), s(3), size - s(6), size - s(6), s(13), argb(theme::accent_soft()));
    } else {
        c.round_rect(x, 0, size, size, s(16), argb(theme::soft()));
    }
    if focused {
        // Por dentro do quadro e na cor do texto: aparece também sobre o laranja.
        c.ring((x + s(5), s(5), size - s(10), size - s(10)), s(11), s(2), argb(theme::text()));
    }
    c.sprite_fit(x + (size - s(64)) / 2, (size - s(64)) / 2, s(64), pixels);
    let name = RECT { left: 0, top: size + s(8), right: w, bottom: h };
    let (font, ink) = if selected { (st.bold, theme::accent()) } else { (st.font, theme::text()) };
    c.text(font, &info.name, name, ink, DT_CENTER | DT_TOP | DT_SINGLELINE);
    c.blit(cd.hdc, cd.rc.left, cd.rc.top);
    CDRF_SKIPDEFAULT as LRESULT
}

/// Área clicável do mascote `i`: o quadro, uma folga dos lados e o nome embaixo.
fn option_rect(i: usize, count: usize, dpi: u32) -> RECT {
    let t = tile_rect(i, count, dpi);
    RECT { left: t.left - scale(OPTION_PAD, dpi), top: t.top, right: t.right + scale(OPTION_PAD, dpi), bottom: t.bottom + scale(30, dpi) }
}

/// Retângulo do mascote `i` no primeiro passo (em pixels).
fn tile_rect(i: usize, count: usize, dpi: u32) -> RECT {
    let total = count as i32 * TILE + (count as i32 - 1) * TILE_GAP;
    let x = (WIDTH - total) / 2 + i as i32 * (TILE + TILE_GAP);
    RECT { left: scale(x, dpi), top: scale(TILE_TOP, dpi), right: scale(x + TILE, dpi), bottom: scale(TILE_TOP + TILE, dpi) }
}

unsafe fn paint(hwnd: HWND) -> bool {
    let Some(rc) = state_rc(hwnd) else { return false };
    let Ok(st) = rc.try_borrow() else { return false };
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let s = |v: i32| scale(v, st.dpi);
    let mut c = Canvas::new(client.right.max(1), client.bottom.max(1));
    let (width, height) = (c.width, c.height);
    c.fill(0, 0, width, height, argb(theme::bg()));
    c.card((s(16), s(16), width - s(32), height - s(96)), s(14), argb(theme::card()), argb(theme::border()));

    let (title, text) = (tr(TEXTS[st.step].0), tr(TEXTS[st.step].1));
    let left = DT_LEFT | DT_TOP | DT_WORDBREAK;
    c.text(st.title, title, RECT { left: s(44), top: s(36), right: width - s(44), bottom: s(72) }, theme::text(), left);
    c.text(st.font, text, RECT { left: s(44), top: s(80), right: width - s(44), bottom: s(140) }, theme::muted(), left);

    match st.step {
        0 => {
            let hint = RECT { left: s(44), top: s(300), right: width - s(44), bottom: s(340) };
            c.text(st.font, tr("Dá para trocar depois pelo painel (botão direito no mascote)."), hint, theme::muted(), DT_CENTER | DT_TOP | DT_WORDBREAK);
        }
        1 => {
            let tip = RECT { left: s(56), top: s(316), right: width - s(56), bottom: s(370) };
            c.round_rect(tip.left - s(12), tip.top - s(10), tip.right - tip.left + s(24), tip.bottom - tip.top + s(12), s(10), argb(theme::accent_soft()));
            let text = tr("Dica: clique no mascote para fazer carinho, arraste para carregar e use o botão direito para abrir o painel.");
            c.text(st.font, text, tip, theme::text(), left);
        }
        _ => {
            let label = RECT { left: s(44), top: s(226), right: width - s(60), bottom: s(248) };
            c.text(st.bold, tr("Cole a chave aqui"), label, theme::text(), left);
            let hint = RECT { left: s(44), top: s(290), right: width - s(44), bottom: s(360) };
            let text = tr("Ela fica no Gerenciador de Credenciais do Windows, nunca em arquivo. Pode pular: dá para fazer isso depois em Configurações → Conversa.");
            c.text(st.font, text, hint, theme::muted(), left);
        }
    }

    // Bolinhas do passo atual, entre os botões.
    for i in 0..STEPS {
        let size = if i == st.step { s(10) } else { s(8) };
        let x = width / 2 + (i as i32 - 1) * s(22) - size / 2;
        let y = height - s(41) - size / 2;
        c.round_rect(x, y, size, size, size / 2, argb(if i == st.step { theme::accent() } else { theme::border() }));
    }
    c.blit(dc, 0, 0);
    EndPaint(hwnd, &ps);
    true
}

/// Foi para um monitor com outra escala: fontes e controles acompanham.
unsafe fn on_dpi_changed(hwnd: HWND, dpi: u32, lp: LPARAM) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (old, fonts) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        let before = [st.font, st.bold, st.title];
        st.font = ui_font(scale(15, dpi), FW_NORMAL);
        st.bold = ui_font(scale(15, dpi), FW_SEMIBOLD);
        st.title = ui_font(scale(24, dpi), FW_SEMIBOLD);
        let fonts = [(before[0], st.font), (before[1], st.bold), (before[2], st.title)];
        (std::mem::replace(&mut st.dpi, dpi), fonts)
    };
    ui::rescale_children(hwnd, old, dpi, &fonts);
    for (unused, _) in fonts {
        DeleteObject(unused);
    }
    ui::apply_suggested_rect(hwnd, lp);
}

/// Escolheu um mascote: o app já troca o da tela.
unsafe fn choose(hwnd: HWND, i: usize) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (owner, id, pages) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        if i == st.chosen || i >= st.packs.len() {
            return;
        }
        st.chosen = i;
        (st.owner, st.packs[i].0.id.clone(), st.pages.clone())
    };
    for (_, control) in pages.into_iter().filter(|p| p.0 == 0) {
        InvalidateRect(control, null(), 0);
    }
    mailbox::post(owner, WM_WELCOME_MASCOT, id);
}

/// tr("Próximo") no último passo (ou fechar): salva a chave e manda as escolhas ao app.
unsafe fn finish(hwnd: HWND) -> bool {
    let mut key = text_of(GetDlgItem(hwnd, IDC_KEY));
    if !key.is_empty() {
        let saved = secret::save("GEMINI_API_KEY", &key);
        secret::zeroize_str(&mut key);
        if let Err(e) = saved {
            show_step(hwnd, 2);
            MessageBoxW(hwnd, w(&fill(tr("Não salvei a chave: {}"), &[&e])).as_ptr(), w("!StayAlone").as_ptr(), MB_ICONINFORMATION);
            SetFocus(GetDlgItem(hwnd, IDC_KEY));
            return false;
        }
    }
    let Some(rc) = state_rc(hwnd) else { return true };
    let (owner, choices) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return false };
        let checked = |id: i32| SendMessageW(GetDlgItem(hwnd, id), BM_GETCHECK, 0, 0) == 1;
        let choices = Choices {
            mascot: st.packs.get(st.chosen).map_or_else(|| pack::DEFAULT.to_string(), |(p, _)| p.id.clone()),
            reminders: [checked(IDC_WATER), checked(IDC_STRETCH), checked(IDC_EYES)],
            autostart: checked(IDC_AUTOSTART),
        };
        st.done = true;
        (st.owner, choices)
    };
    mailbox::post(owner, WM_WELCOME_DONE, choices);
    true
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            if !paint(hwnd) {
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            0
        }
        WM_DRAWITEM => {
            let Some(rc) = state_rc(hwnd) else { return 0 };
            let di = &*(lp as *const DRAWITEMSTRUCT);
            let id = di.CtlID as i32;
            let style = {
                let Ok(st) = rc.try_borrow() else { return 0 };
                ui::ButtonStyle {
                    primary: id == IDC_NEXT,
                    background: if id == IDC_GETKEY { theme::card() } else { theme::bg() },
                    font: st.font,
                    bold: st.bold,
                    dpi: st.dpi,
                }
            };
            ui::draw_button(di, &style);
            1
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            let Some(rc) = state_rc(hwnd) else { return 0 };
            if hdr.code != NM_CUSTOMDRAW {
                return 0;
            }
            let Ok(st) = rc.try_borrow() else { return 0 };
            let option = GetDlgCtrlID(hdr.hwndFrom) - IDC_MASCOT_FIRST;
            if (0..TILES as i32).contains(&option) {
                return mascot_custom_draw(&*(lp as *const NMCUSTOMDRAW), &st, option as usize);
            }
            if !ui::is_toggle(hdr.hwndFrom) {
                return 0;
            }
            let style = ui::ButtonStyle { primary: false, background: theme::card(), font: st.font, bold: st.bold, dpi: st.dpi };
            ui::toggle_custom_draw(&*(lp as *const NMCUSTOMDRAW), &style)
        }
        WM_DPICHANGED => {
            on_dpi_changed(hwnd, (wp & 0xFFFF) as u32, lp);
            0
        }
        WM_CTLCOLOREDIT => {
            let Some(rc) = state_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let Ok(st) = rc.try_borrow() else { return DefWindowProcW(hwnd, msg, wp, lp) };
            SetTextColor(wp as HDC, theme::colorref(theme::text()));
            SetBkColor(wp as HDC, theme::colorref(theme::card()));
            st.brush as LRESULT
        }
        WM_CTLCOLORSTATIC => {
            let Some(rc) = state_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let Ok(st) = rc.try_borrow() else { return DefWindowProcW(hwnd, msg, wp, lp) };
            SetBkMode(wp as HDC, TRANSPARENT as _);
            SetTextColor(wp as HDC, theme::colorref(theme::text()));
            st.brush as LRESULT
        }
        WM_COMMAND => {
            let Some(rc) = state_rc(hwnd) else { return 0 };
            let step = match rc.try_borrow() {
                Ok(st) => st.step,
                Err(_) => return 0,
            };
            match (wp & 0xFFFF) as i32 {
                IDC_BACK => show_step(hwnd, step.saturating_sub(1)),
                id if (IDC_MASCOT_FIRST..IDC_MASCOT_FIRST + TILES as i32).contains(&id) => choose(hwnd, (id - IDC_MASCOT_FIRST) as usize),
                // Enter (IDOK) avança como o botão.
                IDC_NEXT | 1 if step + 1 < STEPS => show_step(hwnd, step + 1),
                IDC_NEXT | 1 => {
                    if finish(hwnd) {
                        DestroyWindow(hwnd);
                    }
                }
                IDC_GETKEY => {
                    ShellExecuteW(hwnd, w("open").as_ptr(), w("https://aistudio.google.com/apikey").as_ptr(), null(), null(), SW_SHOWNORMAL);
                }
                _ => {}
            }
            0
        }
        // Fechar no X também conta como "pronto": não pergunta de novo na próxima vez.
        WM_CLOSE => {
            let should_finish = state_rc(hwnd).is_some_and(|rc| rc.try_borrow().is_ok_and(|st| !st.done));
            if should_finish && finish(hwnd) {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            OPEN.with(|o| o.set(null_mut()));
            0
        }
        WM_NCDESTROY => {
            win::take_window_state::<State>(hwnd);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascots_are_one_named_radio_group() {
        unsafe {
            let parent = CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 600, 400, null_mut(), null_mut(), null_mut(), null());
            let items = add_mascot_options(parent, &["Calcifer", "Lance", "Zezé"], 96);
            let names: Vec<String> = items.iter().map(|&c| text_of(c)).collect();
            let radios = items.iter().all(|&c| GetWindowLongW(c, GWL_STYLE) as u32 & BS_TYPEMASK as u32 == BS_AUTORADIOBUTTON as u32);
            let around = items.last().map(|&last| GetNextDlgGroupItem(parent, last, 0));
            let first = items.first().copied();
            DestroyWindow(parent);
            assert_eq!(names, ["Calcifer", "Lance", "Zezé"]);
            assert!(radios);
            assert_eq!(around, first);
        }
    }

    #[test]
    fn mascot_tiles_are_centered_and_apart() {
        let rects: Vec<RECT> = (0..TILES).map(|i| tile_rect(i, TILES, 96)).collect();
        assert_eq!(rects[0].left, WIDTH - rects[TILES - 1].right);
        assert!(rects.windows(2).all(|p| p[0].right < p[1].left));
    }
}
