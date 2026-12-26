//! Janela de configurações: barra lateral com o mascote e as páginas (Geral,
//! Lembretes, Conversa, Criar mascote, Plugins), cada página em cartões brancos.
//! Campos nativos do Windows; fundo, cartões, navegação e botões desenhados aqui.
//! Criada só quando é aberta e destruída ao fechar. Trabalha numa cópia da
//! configuração: o Salvar manda a cópia para o app aplicar.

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
        Controls::*,
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem},
        Input::KeyboardAndMouse::{EnableWindow, SetFocus, GetFocus, VK_CONTROL, VK_NEXT, VK_PRIOR, VK_RETURN, VK_SHIFT, VK_TAB, GetKeyState, IsWindowEnabled},
        Shell::ShellExecuteW,
        WindowsAndMessaging::*,
    },
};

mod editor;

use editor::{canvas_proc, palette_proc, redraw_editor, CELL, SWATCH, SWATCH_GAP};

use crate::{
    ask,
    chat,
    companion::{Reminder, ReminderKind},
    config::{self, ChatSettings, Config, Language, Size, Theme, MAX_REMINDERS, MAX_REMINDER_TEXT, PROVIDERS},
    mailbox,
    maker::{Drawing, Pose},
    memory,
    gallery,
    pack::{self, PackInfo},
    child::Reply,
    lang::{fill, tr},
    folders::Access,
    plugins::{self, Enabled, Kind as PluginKind, Plugin, Status},
    resources::{self, Sensitivity},
    secret::{self, KeySource},
    gfx::Canvas,
    sprite::{Frame, PIXELS, SPRITE},
    theme::{self, argb, icon},
    ui,
    win::{self, text_of, ui_font, w},
};

/// OK clicado: o `Draft` vai para o app pelo `mailbox`.
pub const WM_SETTINGS_APPLY: u32 = WM_APP + 5;
/// Mascote criado aqui foi salvo: o id (`String`) vai para o app pelo `mailbox`.
pub const WM_MASCOT_SAVED: u32 = WM_APP + 8;
/// Interna: um plugin foi marcado/desmarcado na lista (tratado fora da notificação,
/// porque pode abrir uma pergunta). O que mudou fica em `State::plugin_toggle`.
const WM_PLUGIN_TOGGLE: u32 = WM_APP + 20;
const WM_TEST_REPLY: u32 = WM_APP + 21;
const WM_DRAW_REPLY: u32 = WM_APP + 22;
const WM_PLUGIN_REPLY: u32 = WM_APP + 23;
const WM_GALLERY_LIST_REPLY: u32 = WM_APP + 24;
const WM_GALLERY_INSTALL_REPLY: u32 = WM_APP + 25;

pub struct Draft {
    pub config: Config,
    /// `None` = você não mexeu no interruptor.
    pub autostart: Option<bool>,
}

/// Páginas, na ordem da barra lateral.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    General,
    Reminders,
    Chat,
    Maker,
    Plugins,
    Gallery,
    Performance,
    /// Fora da lista: aberta pelo item "Sobre" no rodapé da barra lateral.
    About,
}

/// Índice da página "Sobre" (depois das páginas da navegação).
const ABOUT: usize = Page::About as usize;
/// Links da página "Sobre".
const PROJECTS_URL: &str = "https://4tyllal.github.io/#projects";
const GITHUB_URL: &str = "https://github.com/4TyllaL/notStayAlone";
const DOWNLOAD_URL: &str = "https://github.com/4TyllaL/notStayAlone/releases/latest";

const PAGES: [(Page, char, &str); 7] = [
    (Page::General, icon::HOME, "Geral"),
    (Page::Reminders, icon::BELL, "Lembretes"),
    (Page::Chat, icon::CHAT, "Conversa"),
    (Page::Maker, icon::PALETTE, "Criar mascote"),
    (Page::Plugins, icon::PUZZLE, "Plugins"),
    (Page::Gallery, icon::SHOP, "Galeria"),
    (Page::Performance, icon::GAUGE, "Desempenho"),
];
const SPEEDS: [&str; 4] = ["Devagar", "Normal", "Rápido", "Muito rápido"];

/// Medidas em pontos de 96 DPI. A área de conteúdo usa coordenadas próprias
/// (x a partir da barra lateral, y com `SHIFT` de folga para o título da página).
const SIDEBAR: i32 = 200;
const CONTENT: i32 = 580;
const HEIGHT: i32 = 692;
const SHIFT: i32 = 44;
const FOOTER: i32 = 688;
/// Margem dos cartões: horizontal (a partir da barra) e em volta do conteúdo.
const CARD_X: i32 = 20;
const CARD_PAD: i32 = 12;
const NAV_TOP: i32 = 176;
const NAV_STEP: i32 = 44;

const IDC_MODS: i32 = 106;
const IDC_BIRTHDAY: i32 = 107;
const IDC_MEETINGS: i32 = 109;
const IDC_MEMORY: i32 = 130;
const IDC_MEMORY_STATUS: i32 = 131;
const IDC_MEMORY_OPEN: i32 = 132;
const IDC_MEMORY_CLEAR: i32 = 133;
const IDC_BUDDY: i32 = 135;
const IDC_THEME: i32 = 136;
const IDC_LANGUAGE: i32 = 137;
const IDC_GALLERY: i32 = 170;
const IDC_GALLERY_INFO: i32 = 171;
const IDC_GALLERY_INSTALL: i32 = 172;
const IDC_GALLERY_RELOAD: i32 = 173;
const IDC_GALLERY_STATUS: i32 = 174;
const IDC_ABOUT_PROJECTS: i32 = 180;
const IDC_ABOUT_GITHUB: i32 = 181;
const IDC_ABOUT_DOWNLOAD: i32 = 182;
const IDC_RESET: i32 = 195;
/// Linhas do cartão "Segurança e privacidade" (na ordem de `SECURITY_ROWS`).
const IDC_SEC_FIRST: i32 = 184;
/// Rótulo que corta o fim com "…" (winuser.h; o windows-sys não exporta).
const SS_ENDELLIPSIS: u32 = 0x4000;
const SECURITY_ROWS: [&str; 6] = ["Commit", "SHA-256", "Proteções", "Chave da API", "Conexões", "Plugins"];
const IDC_PC_MOOD: i32 = 153;
const IDC_PC_NOW: i32 = 154;
const IDC_PC_HELPER: i32 = 155;
const IDC_WATER_GOAL: i32 = 116;
const IDC_FOCUS: i32 = 117;
const IDC_BREAK: i32 = 118;
const IDC_FOCUS_QUIET: i32 = 119;
const IDC_HOTKEY: i32 = 134;
const IDC_ACCESSORIES: i32 = 138;
const IDC_MASCOT: i32 = 101;
const IDC_SIZE: i32 = 102;
const IDC_SPEED: i32 = 103;
const IDC_AWAY: i32 = 104;
const IDC_AUTOSTART: i32 = 105;
const IDC_LIST: i32 = 110;
const IDC_TEXT: i32 = 111;
const IDC_MINUTES: i32 = 112;
const IDC_ADD: i32 = 113;
const IDC_UPDATE: i32 = 114;
const IDC_REMOVE: i32 = 115;
const IDC_PROVIDER: i32 = 120;
const IDC_BASE: i32 = 121;
const IDC_MODEL: i32 = 122;
const IDC_KEYENV: i32 = 123;
const IDC_KEY: i32 = 124;
const IDC_KEY_REMOVE: i32 = 125;
const IDC_KEY_STATUS: i32 = 126;
const IDC_GETKEY: i32 = 127;
const IDC_TEST: i32 = 128;
const IDC_TEST_RESULT: i32 = 129;
const IDC_CANVAS: i32 = 140;
const IDC_PALETTE: i32 = 141;
const IDC_NAME: i32 = 142;
const IDC_ABOUT: i32 = 143;
const IDC_PRONOUN: i32 = 144;
const IDC_TEMPLATE: i32 = 145;
const IDC_CLEAR: i32 = 146;
const IDC_MIRROR: i32 = 147;
const IDC_SAVE_MASCOT: i32 = 148;
const IDC_AI_TEXT: i32 = 149;
const IDC_AI_GO: i32 = 150;
const IDC_AI_STATUS: i32 = 151;
const IDC_POSE: i32 = 152;
const IDC_PLUGINS: i32 = 160;
const IDC_PLUGIN_INFO: i32 = 161;
const IDC_PLUGIN_TEST: i32 = 162;
const IDC_PLUGIN_FOLDER: i32 = 163;
const IDC_PLUGIN_RELOAD: i32 = 164;
const IDC_PLUGIN_RESULT: i32 = 165;
const IDC_PLUGIN_LEFTOVERS: i32 = 166;
/// Títulos de seção e textos de ajuda (várias janelas com o mesmo id, só para a cor).
const IDC_SECTION: i32 = 198;
const IDC_HINT: i32 = 199;
const IDOK: i32 = 1;
const IDCANCEL: i32 = 2;

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

/// 0xRRGGBB → COLORREF (0x00BBGGRR).
fn colorref(c: u32) -> COLORREF {
    rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

thread_local! {
    static OPEN: Cell<HWND> = const { Cell::new(null_mut()) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Busy {
    Test,
    Draw,
    Plugin,
    GalleryList,
    GalleryInstall,
}

#[derive(Default, Debug)]
struct Ops {
    test: bool,
    draw: bool,
    plugin: bool,
    gallery_list: bool,
    gallery_install: bool,
}

impl Ops {
    fn gallery_busy(&self) -> bool {
        self.gallery_list || self.gallery_install
    }

    fn begin(&mut self, op: Busy) -> bool {
        let slot = match op {
            Busy::Test => &mut self.test,
            Busy::Draw => &mut self.draw,
            Busy::Plugin => &mut self.plugin,
            Busy::GalleryList => {
                if self.gallery_busy() {
                    return false;
                }
                &mut self.gallery_list
            }
            Busy::GalleryInstall => {
                if self.gallery_busy() {
                    return false;
                }
                &mut self.gallery_install
            }
        };
        if *slot {
            return false;
        }
        *slot = true;
        true
    }

    fn finish(&mut self, op: Busy) -> bool {
        let slot = match op {
            Busy::Test => &mut self.test,
            Busy::Draw => &mut self.draw,
            Busy::Plugin => &mut self.plugin,
            Busy::GalleryList => &mut self.gallery_list,
            Busy::GalleryInstall => &mut self.gallery_install,
        };
        std::mem::replace(slot, false)
    }

    fn is_busy(&self, op: Busy) -> bool {
        match op {
            Busy::Test => self.test,
            Busy::Draw => self.draw,
            Busy::Plugin => self.plugin,
            Busy::GalleryList => self.gallery_list,
            Busy::GalleryInstall => self.gallery_install,
        }
    }
}

struct State {
    owner: HWND,
    draft: Config,
    /// Como estava quando a janela abriu: só o que você mudar é gravado por cima.
    opened: Config,
    opened_autostart: bool,
    /// Os plugins como estavam salvos: ao fechar sem salvar, o acesso a pastas dado só
    /// para testar (aprovado, mas não salvo) é retirado.
    saved_mascot: String,
    saved_plugins: Vec<Enabled>,
    saved: bool,
    chat: ChatSettings,
    packs: Vec<PackInfo>,
    font: HFONT,
    bold: HFONT,
    small: HFONT,
    title: HFONT,
    icons: HFONT,
    /// Fundo dos rótulos (branco, como os cartões).
    card_brush: HBRUSH,
    dpi: u32,
    page: usize,
    /// Cartões brancos de cada página (coordenadas de layout).
    cards: Vec<(usize, RECT)>,
    /// Mascote da barra lateral: (nome, sprite parado).
    preview: (String, Vec<u32>),
    /// Preenchendo a lista: ignora as notificações de mudança.
    loading: bool,
    /// (aba, controle) — para mostrar só os controles da aba atual.
    pages: Vec<(usize, HWND)>,
    drawing: Drawing,
    /// Cor selecionada na paleta (0 = borracha).
    color: u8,
    /// Pintando com o mouse apertado (valor sendo aplicado).
    painting: Option<u8>,
    /// Pose sendo desenhada no editor.
    pose: Pose,
    ops: Ops,
    plugins: Vec<Plugin>,
    /// (linha, ligado?) marcado na lista de plugins, esperando ser tratado.
    plugin_toggle: Option<(usize, bool)>,
    /// Itens da galeria (carregados na primeira vez que a página abre).
    gallery: Vec<gallery::Entry>,
    gallery_loaded: bool,
    /// Estado dos interruptores (id do controle, ligado?).
    /// SHA-256 deste .exe (calculado na primeira vez que a página Sobre abre).
    exe_sha: Option<String>,
}

impl Drop for State {
    fn drop(&mut self) {
        unsafe {
            for object in [self.font, self.bold, self.title, self.small, self.icons, self.card_brush] {
                DeleteObject(object);
            }
        }
    }
}

/// Foi para um monitor com outra escala: fontes e controles acompanham.
unsafe fn on_dpi_changed(hwnd: HWND, dpi: u32, lp: LPARAM) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (old, fonts, unused) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        let font = |size: i32, weight: u32| ui_font(scale(size, dpi), weight);
        let before = [st.font, st.bold, st.small, st.title, st.icons];
        st.font = font(15, FW_NORMAL);
        st.bold = font(15, FW_SEMIBOLD);
        st.small = font(12, FW_NORMAL);
        st.title = font(24, FW_SEMIBOLD);
        st.icons = theme::icon_font(scale(16, dpi));
        let after = [st.font, st.bold, st.small, st.title, st.icons];
        let old = std::mem::replace(&mut st.dpi, dpi);
        (old, std::array::from_fn::<_, 5, _>(|i| (before[i], after[i])), before)
    };
    ui::rescale_children(hwnd, old, dpi, &fonts);
    for font in unused {
        DeleteObject(font);
    }
    ui::apply_suggested_rect(hwnd, lp);
}

/// A página para onde a tecla leva: Ctrl+Tab e Ctrl+PgDn avançam (dão a volta,
/// com "Sobre" no fim); com Shift no Tab, ou Ctrl+PgUp, voltam.
fn page_for_key(current: usize, vk: u16, ctrl: bool, shift: bool) -> Option<usize> {
    if !ctrl {
        return None;
    }
    let back = match vk {
        VK_TAB => shift,
        VK_NEXT => false,
        VK_PRIOR => true,
        _ => return None,
    };
    let count = ABOUT + 1;
    Some((current + if back { count - 1 } else { 1 }) % count)
}

/// Troca de página pelo teclado e põe o foco no primeiro controle dela (o que
/// estava focado acabou de ser escondido).
unsafe fn switch_page(hwnd: HWND, page: usize) {
    show_page(hwnd, page);
    let Some(rc) = state_rc(hwnd) else { return };
    let first = rc.try_borrow().ok().and_then(|st| {
        st.pages.iter().find(|&&(p, c)| p == page && GetWindowLongW(c, GWL_STYLE) as u32 & WS_TABSTOP != 0 && IsWindowEnabled(c) != 0).map(|&(_, c)| c)
    });
    // Sem isto o Windows não desenha o anel de foco até o primeiro Tab.
    SendMessageW(hwnd, WM_CHANGEUISTATE, (UIS_CLEAR | UISF_HIDEFOCUS << 16) as WPARAM, 0);
    let target = first.unwrap_or_else(|| item(hwnd, IDOK));
    SendMessageW(hwnd, WM_NEXTDLGCTL, target as WPARAM, 1);
}

/// Para Tab/Enter/Esc funcionarem como numa caixa de diálogo.
pub fn is_dialog_message(msg: &MSG) -> bool {
    let hwnd = OPEN.with(Cell::get);
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        let ours = msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0;
        if ours && msg.message == WM_KEYDOWN {
            let down = |vk: u16| GetKeyState(vk as i32) < 0;
            let current = state_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|st| st.page));
            if let Some(page) = current.and_then(|c| page_for_key(c, msg.wParam as u16, down(VK_CONTROL), down(VK_SHIFT))) {
                switch_page(hwnd, page);
                return true;
            }
        }
        // Enter num campo de texto aciona o botão ao lado, não o OK.
        if msg.message == WM_KEYDOWN && msg.wParam as u16 == VK_RETURN {
            // Na barra lateral, Enter entra na página em vez de salvar e fechar.
            if let Some(page) = nav_page(msg.hwnd).filter(|_| GetParent(msg.hwnd) == hwnd) {
                switch_page(hwnd, page);
                return true;
            }
            let target = match GetDlgCtrlID(msg.hwnd) {
                IDC_AI_TEXT => Some(IDC_AI_GO),
                IDC_TEXT | IDC_MINUTES => Some(IDC_ADD),
                _ => None,
            };
            if let Some(id) = target.filter(|_| GetParent(msg.hwnd) == hwnd) {
                SendMessageW(hwnd, WM_COMMAND, id as WPARAM, 0);
                return true;
            }
        }
        IsDialogMessageW(hwnd, msg) != 0
    }
}

pub unsafe fn open(owner: HWND, config: &Config, small_icon: HICON, page: Page) {
    let existing = OPEN.with(Cell::get);
    if !existing.is_null() {
        ShowWindow(existing, SW_RESTORE);
        show_page(existing, page as usize);
        SetForegroundWindow(existing);
        return;
    }
    let icc = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_LISTVIEW_CLASSES };
    InitCommonControlsEx(&icc);

    let hinstance = GetModuleHandleW(null());
    register(hinstance, "StayAloneSettings", proc, small_icon, 0);
    register(hinstance, "StayAlonePixels", canvas_proc, null_mut(), 0);
    register(hinstance, "StayAlonePalette", palette_proc, null_mut(), CS_DBLCLKS);

    let dpi = GetDpiForSystem();
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
    let mut rect = RECT { left: 0, top: 0, right: scale(SIDEBAR + CONTENT, dpi), bottom: scale(HEIGHT, dpi) };
    AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi);
    let (ww, wh) = (rect.right - rect.left, rect.bottom - rect.top);
    let mut work: RECT = zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
    let x = work.left + (work.right - work.left - ww) / 2;
    let y = (work.top + (work.bottom - work.top - wh) / 2).max(work.top);

    let hwnd = CreateWindowExW(
        0,
        w("StayAloneSettings").as_ptr(),
        w(tr("Configurações — !StayAlone")).as_ptr(),
        style,
        x,
        y,
        ww,
        wh,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    win::caption_color(hwnd, theme::bg());
    win::dark_title(hwnd, theme::is_dark());
    let font = |size: i32, weight: u32| ui_font(scale(size, dpi), weight);
    let packs = pack::list();
    let preview = preview_of(packs.iter().find(|p| p.id == config.mascot));
    let state = Rc::new(RefCell::new(State {
        owner,
        draft: config.clone(),
        opened: config.clone(),
        opened_autostart: config::autostart_enabled(),
        saved_plugins: config.plugins.clone(),
        saved_mascot: config.mascot.clone(),
        saved: false,
        chat: ChatSettings::load(),
        packs,
        font: font(15, FW_NORMAL),
        bold: font(15, FW_SEMIBOLD),
        small: font(12, FW_NORMAL),
        title: font(24, FW_SEMIBOLD),
        icons: theme::icon_font(scale(16, dpi)),
        card_brush: CreateSolidBrush(theme::colorref(theme::card())),
        dpi,
        page: page as usize,
        cards: Vec::new(),
        preview,
        loading: false,
        pages: Vec::new(),
        drawing: Drawing::blank(),
        color: 1,
        painting: None,
        pose: Pose::Idle,
        ops: Ops::default(),
        plugins: plugins::list(),
        plugin_toggle: None,
        gallery: Vec::new(),
        gallery_loaded: false,
        exe_sha: None,
    }));
    win::set_window_state(hwnd, state);
    OPEN.with(|o| o.set(hwnd));
    build(hwnd);
    populate(hwnd);
    show_page(hwnd, page as usize);
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
}

unsafe fn register(hinstance: HINSTANCE, class: &str, proc: WndProcFn, icon: HICON, style: u32) {
    let name = w(class);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style,
        lpfnWndProc: Some(proc),
        hInstance: hinstance,
        hCursor: LoadCursorW(null_mut(), if class == "StayAloneSettings" { IDC_ARROW } else { IDC_HAND }),
        hbrBackground: if class == "StayAloneSettings" { null_mut() } else { GetSysColorBrush(COLOR_WINDOW) },
        lpszClassName: name.as_ptr(),
        hIcon: icon,
        hIconSm: icon,
        ..zeroed()
    };
    RegisterClassExW(&wc);
}

type WndProcFn = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

fn scale(v: i32, dpi: u32) -> i32 {
    v * dpi as i32 / 96
}

unsafe fn state_rc(hwnd: HWND) -> Option<Rc<RefCell<State>>> {
    win::window_state::<State>(hwnd)
}

unsafe fn item(hwnd: HWND, id: i32) -> HWND {
    GetDlgItem(hwnd, id)
}

unsafe fn set_text(hwnd: HWND, id: i32, text: &str) {
    SetWindowTextW(item(hwnd, id), w(text).as_ptr());
}

/// Limita quanto se pode digitar num campo.
unsafe fn limit(control: HWND, chars: usize) {
    SendMessageW(control, EM_LIMITTEXT, chars, 0);
}

unsafe fn info(hwnd: HWND, text: &str) {
    MessageBoxW(hwnd, w(text).as_ptr(), w("!StayAlone").as_ptr(), MB_ICONINFORMATION);
}

// --- montagem ---------------------------------------------------------------

unsafe fn build(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (dpi, font, bold) = {
        let st = rc.borrow();
        (st.dpi, st.font, st.bold)
    };
    let s = |v: i32| scale(v, dpi);
    let mut pages = Vec::new();
    add_nav(hwnd, dpi);
    let cards = std::cell::RefCell::new(Vec::<(usize, RECT)>::new());
    // Coordenadas de layout: x dentro da área de conteúdo (à direita da barra lateral),
    // y com `SHIFT` de folga. Cada controle de uma página estica o cartão atual dela, menos
    // os que ficam no rodapé.
    let mut add = |page: Option<usize>, class: &str, text: &str, style: u32, ex: u32, rect: (i32, i32, i32, i32), id: i32| {
        let (x, y, cw, ch) = rect;
        let control = CreateWindowExW(
            ex,
            w(class).as_ptr(),
            w(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            s(SIDEBAR + x),
            s(y - SHIFT),
            s(cw),
            s(ch),
            hwnd,
            id as isize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        SendMessageW(control, WM_SETFONT, if id == IDC_SECTION { bold } else { font } as WPARAM, 1);
        ui::theme_control(control, class);
        if let Some(p) = page {
            pages.push((p, control));
            // Combos informam a altura da lista aberta; na tela ocupam uma linha.
            let visible = if class == "COMBOBOX" { 26 } else { ch };
            if let Some((_, card)) = cards.borrow_mut().iter_mut().rev().find(|(cp, _)| *cp == p && y < FOOTER) {
                card.bottom = card.bottom.max(y + visible + CARD_PAD);
            }
        }
        control
    };

    let x0 = 36;
    let (cx, cw) = (210, 300);
    let combo = CBS_DROPDOWNLIST as u32 | WS_VSCROLL | WS_TABSTOP;
    let edit = ES_AUTOHSCROLL as u32 | WS_TABSTOP;
    let number = ES_NUMBER as u32 | WS_TABSTOP;
    let button = BS_OWNERDRAW as u32 | WS_TABSTOP;

    macro_rules! card {
        ($p:expr, $y:expr) => {
            cards.borrow_mut().push(($p, RECT { left: CARD_X, top: $y - CARD_PAD, right: CONTENT - CARD_X, bottom: $y }))
        };
    }
    macro_rules! section {
        ($p:expr, $text:expr, $y:expr) => {{
            card!($p, $y);
            add(Some($p), "STATIC", $text, 0, 0, (x0, $y, CONTENT - 2 * x0, 22), IDC_SECTION)
        }};
    }
    macro_rules! label {
        ($p:expr, $text:expr, $x:expr, $y:expr, $w:expr) => {
            add(Some($p), "STATIC", $text, 0, 0, ($x, $y + 3, $w, 20), 0)
        };
    }
    macro_rules! hint {
        ($p:expr, $text:expr, $y:expr, $h:expr) => {
            add(Some($p), "STATIC", $text, 0, 0, (x0, $y, CONTENT - 2 * x0, $h), IDC_HINT)
        };
    }

    // --- Geral
    section!(0, tr("Seu mascote"), 116);
    label!(0, tr("Mascote"), x0, 146, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 144, 196, 300), IDC_MASCOT);
    add(Some(0), "BUTTON", tr("Abrir pasta"), button, 0, (cx + 204, 142, 96, 28), IDC_MODS);
    label!(0, tr("Amigo na tela"), x0, 180, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 178, cw, 300), IDC_BUDDY);
    label!(0, tr("Tamanho"), x0, 214, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 212, cw, 200), IDC_SIZE);
    label!(0, tr("Velocidade ao andar"), x0, 248, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 246, cw, 200), IDC_SPEED);
    section!(0, tr("Comportamento"), 304);
    label!(0, tr("Considerar ausente após"), x0, 334, 170);
    add(Some(0), "EDIT", "", number, WS_EX_CLIENTEDGE, (cx, 332, 50, 24), IDC_AWAY);
    label!(0, tr("min sem usar o PC"), cx + 58, 334, 200);
    label!(0, tr("Seu aniversário"), x0, 368, 170);
    let birthday = add(Some(0), "EDIT", "", edit, WS_EX_CLIENTEDGE, (cx, 366, 70, 24), IDC_BIRTHDAY);
    SendMessageW(birthday, EM_SETCUEBANNER, 1, w("dd/mm").as_ptr() as LPARAM);
    limit(birthday, 5);
    label!(0, tr("o mascote comemora com você"), cx + 78, 368, 230);
    let check = ui::TOGGLE_STYLE | WS_TABSTOP;
    add(Some(0), "BUTTON", tr("Iniciar junto com o Windows"), check, 0, (x0, 402, 400, 22), IDC_AUTOSTART);
    add(Some(0), "BUTTON", tr("Ficar quieto em reuniões (Teams, Zoom, Webex...)"), check, 0, (x0, 430, 440, 22), IDC_MEETINGS);
    hint!(0, tr("Ele olha só o nome do programa aberto, nunca o que está na tela."), 456, 20);
    section!(0, tr("Aparência"), 504);
    label!(0, tr("Tema"), x0, 534, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 532, cw, 200), IDC_THEME);
    label!(0, tr("Idioma"), x0, 568, 170);
    add(Some(0), "COMBOBOX", "", combo, 0, (cx, 566, cw, 200), IDC_LANGUAGE);
    add(Some(0), "BUTTON", tr("Acessórios de época (Natal, Halloween, aniversário...)"), check, 0, (x0, 602, 460, 22), IDC_ACCESSORIES);

    // --- Lembretes
    section!(1, tr("Seus lembretes"), 116);
    hint!(1, tr("Marque para ativar. Eles contam só o tempo em que você está usando o PC."), 140, 20);
    let list_style = LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOSORTHEADER | WS_TABSTOP;
    let list = add(Some(1), "SysListView32", "", list_style, WS_EX_CLIENTEDGE, (x0, 166, CONTENT - 2 * x0, 200), IDC_LIST);
    let ex = LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
    SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as WPARAM, ex as LPARAM);
    add_columns(list, &[(tr("Lembrete"), CONTENT - 2 * x0 - 110), (tr("A cada"), 86)], dpi);
    label!(1, tr("Texto"), x0, 382, 48);
    let text = add(Some(1), "EDIT", "", edit, WS_EX_CLIENTEDGE, (x0 + 50, 380, 256, 24), IDC_TEXT);
    SendMessageW(text, EM_SETCUEBANNER, 1, w(tr("Ex.: Conferir o e-mail")).as_ptr() as LPARAM);
    limit(text, MAX_REMINDER_TEXT);
    label!(1, tr("a cada"), x0 + 316, 382, 46);
    add(Some(1), "EDIT", "30", number, WS_EX_CLIENTEDGE, (x0 + 364, 380, 48, 24), IDC_MINUTES);
    label!(1, "min", x0 + 418, 382, 40);
    add(Some(1), "BUTTON", tr("Adicionar"), button, 0, (x0, 418, 110, 30), IDC_ADD);
    add(Some(1), "BUTTON", tr("Salvar alteração"), button, 0, (x0 + 118, 418, 140, 30), IDC_UPDATE);
    add(Some(1), "BUTTON", tr("Remover"), button, 0, (x0 + 266, 418, 100, 30), IDC_REMOVE);
    section!(1, tr("Água e foco"), 484);
    label!(1, tr("Meta de água"), x0, 514, 170);
    let goal = add(Some(1), "EDIT", "", number, WS_EX_CLIENTEDGE, (cx, 512, 50, 24), IDC_WATER_GOAL);
    limit(goal, 2);
    label!(1, tr("copos por dia (0 = sem meta)"), cx + 58, 514, 240);
    label!(1, tr("Foco (pomodoro)"), x0, 548, 170);
    let focus = add(Some(1), "EDIT", "", number, WS_EX_CLIENTEDGE, (cx, 546, 50, 24), IDC_FOCUS);
    limit(focus, 3);
    label!(1, tr("min, pausa de"), cx + 58, 548, 100);
    let pause = add(Some(1), "EDIT", "", number, WS_EX_CLIENTEDGE, (cx + 160, 546, 50, 24), IDC_BREAK);
    limit(pause, 2);
    label!(1, "min", cx + 218, 548, 60);
    let check = ui::TOGGLE_STYLE | WS_TABSTOP;
    add(Some(1), "BUTTON", tr("Durante o foco, os lembretes esperam a pausa"), check, 0, (x0, 582, 460, 22), IDC_FOCUS_QUIET);

    // --- Conversa
    section!(2, tr("Conversar com o mascote"), 116);
    hint!(2, tr("Serviços no padrão da API da OpenAI. Sem chave, nada sai do seu PC."), 140, 20);
    label!(2, tr("Serviço"), x0, 172, 170);
    add(Some(2), "COMBOBOX", "", combo, 0, (cx, 170, cw, 240), IDC_PROVIDER);
    label!(2, tr("Endereço da API"), x0, 206, 170);
    let base = add(Some(2), "EDIT", "", edit, WS_EX_CLIENTEDGE, (cx, 204, cw, 24), IDC_BASE);
    limit(base, 300);
    label!(2, tr("Modelo"), x0, 240, 170);
    let model = add(Some(2), "EDIT", "", edit, WS_EX_CLIENTEDGE, (cx, 238, cw, 24), IDC_MODEL);
    limit(model, 100);
    label!(2, tr("Nome da chave"), x0, 274, 170);
    let key_name = add(Some(2), "EDIT", "", edit, WS_EX_CLIENTEDGE, (cx, 272, cw, 24), IDC_KEYENV);
    limit(key_name, 64);
    let check = ui::TOGGLE_STYLE | WS_TABSTOP;
    add(Some(2), "BUTTON", tr("Ctrl+Alt+M abre a conversa de qualquer lugar"), check, 0, (x0, 308, 460, 22), IDC_HOTKEY);
    section!(2, tr("Chave da API"), 364);
    label!(2, tr("Colar a chave"), x0, 392, 170);
    let key = add(Some(2), "EDIT", "", edit | ES_PASSWORD as u32, WS_EX_CLIENTEDGE, (cx, 390, 180, 24), IDC_KEY);
    SendMessageW(key, EM_SETCUEBANNER, 1, w(tr("cole aqui para salvar")).as_ptr() as LPARAM);
    limit(key, 512);
    add(Some(2), "BUTTON", tr("Remover chave"), button, 0, (cx + 188, 388, 112, 28), IDC_KEY_REMOVE);
    add(Some(2), "STATIC", "", 0, 0, (cx, 422, 180, 20), IDC_KEY_STATUS);
    add(Some(2), "BUTTON", tr("Criar chave"), button, 0, (cx + 188, 418, 112, 28), IDC_GETKEY);
    hint!(
        2,
        tr("Fica no Gerenciador de Credenciais do Windows, protegida pela sua conta, e só vai por HTTPS ao serviço escolhido."),
        452,
        40
    );
    add(Some(2), "BUTTON", tr("Testar conversa"), button, 0, (x0, 498, 140, 30), IDC_TEST);
    add(Some(2), "STATIC", "", 0, 0, (x0 + 150, 496, CONTENT - 2 * x0 - 150, 40), IDC_TEST_RESULT);
    section!(2, tr("Memória"), 566);
    add(Some(2), "BUTTON", tr("Lembrar do que eu contar na conversa (fica só neste PC)"), check, 0, (x0, 592, 460, 22), IDC_MEMORY);
    add(Some(2), "STATIC", "", 0, 0, (x0, 624, 200, 20), IDC_MEMORY_STATUS);
    add(Some(2), "BUTTON", tr("Ver e editar"), button, 0, (x0 + 206, 618, 118, 30), IDC_MEMORY_OPEN);
    add(Some(2), "BUTTON", tr("Esquecer tudo"), button, 0, (x0 + 332, 618, 124, 30), IDC_MEMORY_CLEAR);

    // --- Criar mascote
    card!(3, 118);
    let grid = SPRITE as i32 * CELL;
    add(Some(3), "StayAlonePixels", tr("Grade de desenho"), WS_TABSTOP, 0, (x0, 118, grid, grid), IDC_CANVAS);
    let palette_w = 8 * (SWATCH + SWATCH_GAP);
    add(Some(3), "StayAlonePalette", "", 0, 0, (x0, 118 + grid + 10, palette_w, 2 * (SWATCH + SWATCH_GAP)), IDC_PALETTE);
    add(
        Some(3),
        "STATIC",
        tr("Clique pinta • botão direito apaga • duplo clique troca a cor • ponto branco: olhos. Teclado: setas, Espaço, Delete, 0–9."),
        0,
        0,
        (x0, 118 + grid + 10 + 2 * (SWATCH + SWATCH_GAP) + 2, grid, 76),
        IDC_HINT,
    );
    let xr = x0 + grid + 20;
    let rw = CONTENT - x0 - xr;
    label!(3, tr("Nome"), xr, 116, rw);
    let name = add(Some(3), "EDIT", "", edit, WS_EX_CLIENTEDGE, (xr, 138, rw, 24), IDC_NAME);
    limit(name, 32);
    label!(3, tr("Quem é (personalidade)"), xr, 170, rw);
    let about = add(Some(3), "EDIT", "", edit, WS_EX_CLIENTEDGE, (xr, 192, rw, 24), IDC_ABOUT);
    SendMessageW(about, EM_SETCUEBANNER, 1, w(tr("Ex.: um polvo roxo curioso")).as_ptr() as LPARAM);
    limit(about, 200);
    label!(3, tr("É"), xr, 224, rw);
    add(Some(3), "COMBOBOX", "", combo, 0, (xr, 246, rw, 120), IDC_PRONOUN);
    label!(3, tr("Começar a partir de"), xr, 278, rw);
    add(Some(3), "COMBOBOX", "", combo, 0, (xr, 300, rw, 300), IDC_TEMPLATE);
    let half = (rw - 8) / 2;
    add(Some(3), "BUTTON", tr("Limpar"), button, 0, (xr, 338, half, 30), IDC_CLEAR);
    add(Some(3), "BUTTON", tr("Espelhar"), button, 0, (xr + half + 8, 338, half, 30), IDC_MIRROR);
    add(Some(3), "BUTTON", tr("Salvar e usar"), button, 0, (xr, 376, rw, 34), IDC_SAVE_MASCOT);
    label!(3, tr("Pose que você está desenhando"), xr, 418, rw);
    add(Some(3), "COMBOBOX", "", combo, 0, (xr, 440, rw, 200), IDC_POSE);
    add(
        Some(3),
        "STATIC",
        tr("Poses em branco são criadas sozinhas a partir da pose parada (piscar, dormir, andar, pular)."),
        0,
        0,
        (xr, 474, rw, 60),
        IDC_HINT,
    );
    section!(3, tr("Ou peça para a IA desenhar"), 552);
    let ai = add(Some(3), "EDIT", "", edit, WS_EX_CLIENTEDGE, (x0, 578, 372, 26), IDC_AI_TEXT);
    SendMessageW(ai, EM_SETCUEBANNER, 1, w(tr("Ex.: um polvo roxo de chapéu de marinheiro")).as_ptr() as LPARAM);
    limit(ai, 300);
    add(Some(3), "BUTTON", tr("Criar com IA"), button, 0, (x0 + 380, 576, CONTENT - 2 * x0 - 380, 30), IDC_AI_GO);
    add(Some(3), "STATIC", "", 0, 0, (x0, 610, CONTENT - 2 * x0, 20), IDC_AI_STATUS);

    // --- Plugins
    section!(4, tr("Plugins instalados"), 116);
    hint!(
        4,
        tr("Programas que dão novos poderes ao mascote. Plugins novos chegam desligados: ligue só os de quem você confia."),
        140,
        40
    );
    let plugin_list = add(Some(4), "SysListView32", "", list_style, WS_EX_CLIENTEDGE, (x0, 188, CONTENT - 2 * x0, 190), IDC_PLUGINS);
    SendMessageW(plugin_list, LVM_SETEXTENDEDLISTVIEWSTYLE, ex as WPARAM, ex as LPARAM);
    add_columns(plugin_list, &[("Plugin", CONTENT - 2 * x0 - 236), (tr("Tipo"), 86), (tr("Situação"), 146)], dpi);
    add(Some(4), "STATIC", "", 0, 0, (x0, 388, CONTENT - 2 * x0, 98), IDC_PLUGIN_INFO);
    add(Some(4), "BUTTON", tr("Testar"), button, 0, (x0, 494, 100, 30), IDC_PLUGIN_TEST);
    add(Some(4), "BUTTON", tr("Abrir pasta de plugins"), button, 0, (x0 + 108, 494, 160, 30), IDC_PLUGIN_FOLDER);
    add(Some(4), "BUTTON", tr("Atualizar lista"), button, 0, (x0 + 276, 494, 110, 30), IDC_PLUGIN_RELOAD);
    add(Some(4), "BUTTON", tr("Retirar sobras"), button, 0, (x0 + 394, 494, 114, 30), IDC_PLUGIN_LEFTOVERS);
    // Resposta do teste: só leitura, com rolagem (uma resposta longa aparece inteira).
    let result = ES_MULTILINE as u32 | ES_READONLY as u32 | ES_AUTOVSCROLL as u32 | WS_VSCROLL;
    let result = add(Some(4), "EDIT", "", result, 0, (x0, 534, CONTENT - 2 * x0, 76), IDC_PLUGIN_RESULT);
    ShowScrollBar(result, SB_VERT, 0);
    hint!(
        4,
        tr("Crie o seu com um .exe ou um script PowerShell: veja o LEIA-ME.txt e o exemplo \"Curiosidades\" na pasta de plugins."),
        618,
        40
    );

    // --- Desempenho
    let pc = Page::Performance as usize;
    section!(pc, tr("Humor do mascote"), 116);
    hint!(pc, tr("Com o processador ou a memória lá em cima por um tempo, ele fica agitado: sua e anda de um lado para o outro."), 140, 40);
    label!(pc, tr("Ficar agitado"), x0, 190, 170);
    add(Some(pc), "COMBOBOX", "", combo, 0, (cx, 188, cw, 200), IDC_PC_MOOD);
    add(Some(pc), "STATIC", "", 0, 0, (x0, 224, CONTENT - 2 * x0, 20), IDC_PC_NOW);
    hint!(pc, tr("Ele olha só o total do PC, a cada 6 segundos: quase nada de processador."), 248, 20);
    section!(pc, tr("Aliviar o PC"), 304);
    let check = ui::TOGGLE_STYLE | WS_TABSTOP;
    add(Some(pc), "BUTTON", tr("Com o PC pesado, sugerir o que fechar"), check, 0, (x0, 330, 460, 22), IDC_PC_HELPER);
    hint!(
        pc,
        tr("Dê um petisco a ele (ou clique no balão) e ele mostra os 3 programas seus que mais pesam. Você escolhe: fechar, como clicar no X (o programa ainda pode perguntar se quer salvar), ou deixar com menos prioridade."),
        360,
        60
    );
    hint!(pc, tr("Nada é fechado sem você escolher. Programas do Windows, de outros usuários ou sem janela nunca aparecem."), 426, 40);

    // --- Galeria
    section!(5, tr("Mascotes da comunidade"), 116);
    hint!(
        5,
        tr("Feitos pela comunidade: só desenho e falas, nada que rode no seu PC. Conferidos (SHA-256) antes de instalar."),
        140,
        40
    );
    let gallery_list = add(Some(5), "SysListView32", "", list_style, WS_EX_CLIENTEDGE, (x0, 188, CONTENT - 2 * x0, 214), IDC_GALLERY);
    SendMessageW(gallery_list, LVM_SETEXTENDEDLISTVIEWSTYLE, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as WPARAM, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as LPARAM);
    add_columns(gallery_list, &[(tr("Nome"), CONTENT - 2 * x0 - 150), (tr("Autor"), 146)], dpi);
    add(Some(5), "STATIC", "", 0, 0, (x0, 412, CONTENT - 2 * x0, 40), IDC_GALLERY_INFO);
    add(Some(5), "BUTTON", tr("Instalar"), button, 0, (x0, 460, 110, 30), IDC_GALLERY_INSTALL);
    add(Some(5), "BUTTON", tr("Atualizar lista"), button, 0, (x0 + 118, 460, 140, 30), IDC_GALLERY_RELOAD);
    add(Some(5), "STATIC", "", 0, 0, (x0, 500, CONTENT - 2 * x0, 40), IDC_GALLERY_STATUS);

    // --- Sobre
    section!(ABOUT, "!StayAlone", 116);
    hint!(
        ABOUT,
        tr("Um mascote em pixel art que faz companhia na área de trabalho: lembra de beber água e fazer pausas, conversa com você e fica levinho, feito direto na API do Windows."),
        142,
        60
    );
    let version = env!("CARGO_PKG_VERSION");
    let date = release_date();
    for (i, (name, value)) in
        [(tr("Versão"), version), (tr("Lançada em"), date.as_str()), (tr("Autor"), "Atylla Azevedo"), (tr("Licença"), "MIT")]
            .into_iter()
            .enumerate()
    {
        let y = 214 + i as i32 * 26;
        label!(ABOUT, name, x0, y, 170);
        label!(ABOUT, value, cx, y, 280);
    }
    add(Some(ABOUT), "BUTTON", tr("Meus projetos"), button, 0, (x0, 330, 150, 32), IDC_ABOUT_PROJECTS);
    add(Some(ABOUT), "BUTTON", tr("Página no GitHub"), button, 0, (x0 + 158, 330, 170, 32), IDC_ABOUT_GITHUB);
    add(Some(ABOUT), "BUTTON", tr("Baixar versão nova"), button, 0, (x0 + 336, 330, 172, 32), IDC_ABOUT_DOWNLOAD);
    add(Some(ABOUT), "BUTTON", tr("Restaurar configurações"), button, 0, (x0, FOOTER, 220, 32), IDC_RESET);
    // O que protege você, à vista (preenchido por `fill_security` quando a página abre).
    section!(ABOUT, tr("Segurança e privacidade"), 398);
    for (i, name) in SECURITY_ROWS.iter().enumerate() {
        let y = 422 + i as i32 * 24;
        label!(ABOUT, tr(name), x0, y, 170);
        add(Some(ABOUT), "STATIC", "", SS_ENDELLIPSIS, 0, (cx, y + 3, CONTENT - cx - x0, 20), IDC_SEC_FIRST + i as i32);
    }
    hint!(
        ABOUT,
        tr("Sem telemetria: só as conexões acima usam a rede."),
        572,
        22
    );

    // --- Rodapé (fora dos cartões)
    add(None, "BUTTON", tr("Salvar"), button, 0, (CONTENT - 20 - 216, FOOTER, 104, 32), IDOK);
    add(None, "BUTTON", tr("Cancelar"), button, 0, (CONTENT - 20 - 104, FOOTER, 104, 32), IDCANCEL);
    if let Ok(mut st) = rc.try_borrow_mut() {
        st.pages = pages;
        st.cards = cards.into_inner();
    };
}

unsafe fn add_columns(list: HWND, columns: &[(&str, i32)], dpi: u32) {
    for (i, &(title, width)) in columns.iter().enumerate() {
        let mut text = w(title);
        let mut column: LVCOLUMNW = zeroed();
        column.mask = LVCF_TEXT | LVCF_WIDTH;
        column.cx = scale(width, dpi);
        column.pszText = text.as_mut_ptr();
        SendMessageW(list, LVM_INSERTCOLUMNW, i, &column as *const _ as LPARAM);
    }
}

/// Acrescenta a linha `i` com um texto por coluna.
unsafe fn insert_row(list: HWND, i: usize, cells: &[&str]) {
    let mut row: LVITEMW = zeroed();
    row.mask = LVIF_TEXT;
    row.iItem = i as i32;
    for (column, cell) in cells.iter().enumerate() {
        let mut text = w(cell);
        row.iSubItem = column as i32;
        row.pszText = text.as_mut_ptr();
        let message = if column == 0 { LVM_INSERTITEMW } else { LVM_SETITEMTEXTW };
        SendMessageW(list, message, if column == 0 { 0 } else { i }, &row as *const _ as LPARAM);
    }
}

/// Marca (ou desmarca) a caixinha da linha `i`.
unsafe fn set_checked(list: HWND, i: usize, on: bool) {
    set_state(list, i, LVIS_STATEIMAGEMASK, if on { 2 << 12 } else { 1 << 12 });
}

/// A caixinha da linha mudou? Devolve o novo valor.
fn check_toggled(nm: &NMLISTVIEW) -> Option<bool> {
    let (old, new) = (nm.uOldState, nm.uNewState);
    let toggled = nm.uChanged & LVIF_STATE != 0 && (old ^ new) & LVIS_STATEIMAGEMASK != 0 && old & LVIS_STATEIMAGEMASK != 0;
    toggled.then_some((new & LVIS_STATEIMAGEMASK) >> 12 == 2)
}

unsafe fn show_page(hwnd: HWND, page: usize) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (current, pages, should_load_gallery) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.page = page.min(ABOUT);
        let load = st.page == Page::Gallery as usize && !st.gallery_loaded && !st.ops.gallery_busy();
        (st.page, st.pages.clone(), load)
    };
    for (p, control) in pages {
        ShowWindow(control, if p == current { SW_SHOW } else { SW_HIDE });
    }
    CheckRadioButton(hwnd, IDC_NAV_FIRST, IDC_NAV_FIRST + ABOUT as i32, IDC_NAV_FIRST + current as i32);
    for i in 0..=ABOUT as i32 {
        InvalidateRect(item(hwnd, IDC_NAV_FIRST + i), null(), 0);
    }
    InvalidateRect(hwnd, null(), 0);
    if current == ABOUT {
        fill_security(hwnd);
    }
    if should_load_gallery {
        load_gallery(hwnd);
    }
}

// --- segurança e privacidade ------------------------------------------------------

/// O domínio de um endereço, curto: "https://api.openai.com/v1" → "openai.com"
/// (endereço IP ou nome sem ponto, como localhost, fica inteiro, com a porta).
fn site_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    if name.bytes().all(|b| b.is_ascii_digit() || b == b'.') || !name.contains('.') {
        return host;
    }
    let dots: Vec<usize> = name.match_indices('.').map(|(i, _)| i).collect();
    if dots.len() < 2 { name } else { &name[dots[dots.len() - 2] + 1..] }
}

/// Commit de origem do build, curto: "58a94be" (ou "58a94be-dirty").
fn short_commit() -> String {
    let commit = env!("STAYALONE_COMMIT");
    let (hash, dirty) = commit.split_once('-').unwrap_or((commit, ""));
    let hash = &hash[..hash.len().min(7)];
    if dirty.is_empty() { hash.into() } else { format!("{hash}-{dirty}") }
}

/// As proteções marcadas no próprio `.exe` em execução (DllCharacteristics do
/// cabeçalho PE já mapeado na memória, sem ler o arquivo de novo).
fn protections() -> String {
    // SAFETY: o módulo principal fica mapeado a vida toda; os offsets são os do PE32+.
    let flags = unsafe {
        let base = GetModuleHandleW(null()) as *const u8;
        let pe = base.add(std::ptr::read_unaligned(base.add(0x3C) as *const u32) as usize);
        std::ptr::read_unaligned(pe.add(24 + 70) as *const u16)
    };
    // "ASLR" só com as duas marcas (endereço aleatório e de alta entropia).
    let names = [(0x0100, "DEP"), (0x0060, "ASLR"), (0x4000, "CFG")];
    let on: Vec<&str> = names.iter().filter(|(bits, _)| flags & bits == *bits).map(|&(_, n)| n).collect();
    let off: Vec<&str> = names.iter().filter(|(bits, _)| flags & bits != *bits).map(|&(_, n)| n).collect();
    if off.is_empty() { on.join(" · ") } else { fill(tr("{} (sem {})"), &[&on.join(" · "), &off.join(", ")]) }
}

/// Preenche o cartão com o estado atual (inclusive o que foi mudado e ainda não salvo).
unsafe fn fill_security(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let sha = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.exe_sha
            .get_or_insert_with(|| std::env::current_exe().and_then(std::fs::read).map(|b| crate::sha256::hex(&b)).unwrap_or_default())
            .clone()
    };
    let sha = if sha.len() == 64 { format!("{}…{}", &sha[..16], &sha[48..]) } else { tr("não consegui ler").into() };
    let program = short_commit();

    let key_name = text_of(item(hwnd, IDC_KEYENV));
    let key = match secret::find(&key_name) {
        _ if key_name.trim().is_empty() => tr("Não precisa"),
        Some(KeySource::Vault) => tr("Guardada no Windows"),
        Some(KeySource::Environment) => tr("Em variável de ambiente"),
        None => tr("Nenhuma"),
    };
    let base = text_of(item(hwnd, IDC_BASE));

    let (native_enabled, on, online, with_folders) = {
        let Ok(st) = rc.try_borrow() else { return };
        let enabled = |id: &str| st.draft.plugins.iter().any(|e| e.id == id);
        let external: Vec<&Plugin> = st.plugins.iter().filter(|p| !p.is_native()).collect();
        let on = external.iter().filter(|p| enabled(&p.id)).count();
        let online = external.iter().filter(|p| enabled(&p.id) && p.internet).count();
        let with_folders = st.draft.plugins.iter().filter(|e| !e.folders.is_empty()).count();
        (enabled(plugins::NATIVE_ID), on, online, with_folders)
    };

    let mut net = Vec::new();
    if native_enabled {
        net.push(fill(tr("IA ({})"), &[&site_of(&base)]));
    }
    net.push(tr("Galeria").to_string());

    let plugins = if on == 0 {
        tr("Nenhum ligado").to_string()
    } else {
        let mut parts = vec![fill(tr("{} ligado(s), isolados"), &[&on])];
        if online > 0 {
            parts.push(fill(tr("{} com internet"), &[&online]));
        }
        if with_folders > 0 {
            parts.push(fill(tr("{} com pastas"), &[&with_folders]));
        }
        parts.join(" · ")
    };

    let values = [program, sha, protections(), key.into(), net.join(" · "), plugins];
    for (i, value) in values.iter().enumerate() {
        set_text(hwnd, IDC_SEC_FIRST + i as i32, value);
    }
}

// --- galeria ----------------------------------------------------------------------

unsafe fn load_gallery(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        if !st.ops.begin(Busy::GalleryList) {
            return;
        }
    }
    set_text(hwnd, IDC_GALLERY_STATUS, tr("Buscando a galeria..."));
    gallery::list(hwnd, WM_GALLERY_LIST_REPLY);
}

unsafe fn fill_gallery(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let rows: Vec<(String, String)> = {
        let Ok(st) = rc.try_borrow() else { return };
        st.gallery.iter().map(|e| (e.name.clone(), e.author.clone())).collect()
    };
    let list = item(hwnd, IDC_GALLERY);
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    for (i, (name, author)) in rows.iter().enumerate() {
        insert_row(list, i, &[name, author]);
    }
    show_gallery_item(hwnd);
}

fn selected_row(hwnd: HWND, id: i32) -> Option<usize> {
    let i = unsafe { SendMessageW(item(hwnd, id), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM) };
    (i >= 0).then_some(i as usize)
}

unsafe fn show_gallery_item(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let sel = selected_row(hwnd, IDC_GALLERY);
    let (about, can_install) = {
        let Ok(st) = rc.try_borrow() else { return };
        let entry = sel.and_then(|i| st.gallery.get(i));
        (entry.map_or(tr("Selecione um item para ver o que ele faz.").to_string(), |e| e.about.clone()), entry.is_some() && !st.ops.gallery_busy())
    };
    set_text(hwnd, IDC_GALLERY_INFO, &about);
    EnableWindow(item(hwnd, IDC_GALLERY_INSTALL), can_install as BOOL);
}

unsafe fn on_gallery_command(hwnd: HWND, id: i32) {
    let Some(rc) = state_rc(hwnd) else { return };
    match id {
        IDC_GALLERY_RELOAD => load_gallery(hwnd),
        IDC_GALLERY_INSTALL => {
            let sel = selected_row(hwnd, IDC_GALLERY);
            let entry = {
                let Ok(mut st) = rc.try_borrow_mut() else { return };
                let Some(entry) = sel.and_then(|i| st.gallery.get(i).cloned()) else { return };
                if !st.ops.begin(Busy::GalleryInstall) {
                    return;
                }
                entry
            };
            set_text(hwnd, IDC_GALLERY_STATUS, &fill(tr("Instalando \"{}\"..."), &[&entry.name]));
            show_gallery_item(hwnd);
            gallery::install_in_child(hwnd, WM_GALLERY_INSTALL_REPLY, &entry.id);
        }
        _ => {}
    }
}

unsafe fn fill_combo(hwnd: HWND, id: i32, labels: &[String], selected: usize) {
    let combo = item(hwnd, id);
    SendMessageW(combo, CB_RESETCONTENT, 0, 0);
    for label in labels {
        SendMessageW(combo, CB_ADDSTRING, 0, w(label).as_ptr() as LPARAM);
    }
    SendMessageW(combo, CB_SETCURSEL, selected, 0);
}

unsafe fn combo_index(hwnd: HWND, id: i32) -> usize {
    SendMessageW(item(hwnd, id), CB_GETCURSEL, 0, 0).max(0) as usize
}

unsafe fn populate(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let snap = {
        let Ok(st) = rc.try_borrow() else { return };
        (
            Size::ALL.iter().position(|s| *s == st.draft.size).unwrap_or(2),
            (st.draft.speed.clamp(1, 4) - 1) as usize,
            st.draft.companion.away_minutes,
            st.draft.quiet_in_meetings,
            st.draft.memory,
            st.draft.chat_hotkey,
            st.draft.accessories,
            st.draft.pc_helper,
            Sensitivity::ALL.iter().position(|m| *m == st.draft.pc_mood).unwrap_or(2),
            st.draft.companion.focus_holds_reminders,
            st.draft.companion.water_goal,
            st.draft.companion.focus_minutes,
            st.draft.companion.break_minutes,
            st.packs.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            st.packs.iter().position(|p| p.id == st.draft.buddy).map_or(0, |i| i + 1),
            Theme::ALL.iter().position(|t| *t == st.draft.theme).unwrap_or(0),
            Language::ALL.iter().position(|l| *l == st.draft.language).unwrap_or(0),
            st.draft.birthday,
            st.chat.provider_index().unwrap_or(PROVIDERS.len()),
        )
    };
    let (size_i, speed_i, away, meetings, memory, hotkey, accessories, pc_helper, pc_mood_i, focus_quiet, water_goal, focus, pause, pack_names, buddy, theme_i, lang_i, birthday, provider_i) = snap;
    fill_mascot_combos(hwnd);
    let sizes: Vec<String> = Size::ALL.iter().map(|s| s.label().to_string()).collect();
    fill_combo(hwnd, IDC_SIZE, &sizes, size_i);
    let speeds: Vec<String> = SPEEDS.iter().map(|s| tr(s).to_string()).collect();
    fill_combo(hwnd, IDC_SPEED, &speeds, speed_i);
    set_text(hwnd, IDC_AWAY, &away.to_string());
    set_checked_box(hwnd, IDC_AUTOSTART, config::autostart_enabled());
    set_checked_box(hwnd, IDC_MEETINGS, meetings);
    set_checked_box(hwnd, IDC_MEMORY, memory);
    set_checked_box(hwnd, IDC_HOTKEY, hotkey);
    set_checked_box(hwnd, IDC_ACCESSORIES, accessories);
    set_checked_box(hwnd, IDC_PC_HELPER, pc_helper);
    let moods: Vec<String> = Sensitivity::ALL.iter().map(|m| m.label().to_string()).collect();
    fill_combo(hwnd, IDC_PC_MOOD, &moods, pc_mood_i);
    let now = match resources::last_cpu() {
        Some(cpu) => fill(tr("Agora: processador em {}% · memória em {}%"), &[&cpu, &resources::ram_now()]),
        None => fill(tr("Agora: memória em {}%"), &[&resources::ram_now()]),
    };
    set_text(hwnd, IDC_PC_NOW, &now);
    set_checked_box(hwnd, IDC_FOCUS_QUIET, focus_quiet);
    set_text(hwnd, IDC_WATER_GOAL, &water_goal.to_string());
    set_text(hwnd, IDC_FOCUS, &focus.to_string());
    set_text(hwnd, IDC_BREAK, &pause.to_string());
    let buddies: Vec<String> = std::iter::once(tr("Nenhum").to_string()).chain(pack_names).collect();
    fill_combo(hwnd, IDC_BUDDY, &buddies, buddy);
    let themes = [tr("Igual ao Windows").to_string(), tr("Claro").into(), tr("Escuro").into()];
    fill_combo(hwnd, IDC_THEME, &themes, theme_i);
    let languages = [tr("Igual ao Windows").to_string(), "Português".into(), "English".into()];
    fill_combo(hwnd, IDC_LANGUAGE, &languages, lang_i);
    show_memory_status(hwnd);
    if let Some((day, month)) = birthday {
        set_text(hwnd, IDC_BIRTHDAY, &format!("{day:02}/{month:02}"));
    }
    fill_list(hwnd, None);

    let mut providers: Vec<String> = PROVIDERS.iter().map(|p| tr(p.0).to_string()).collect();
    providers.push(tr("Personalizado").into());
    fill_combo(hwnd, IDC_PROVIDER, &providers, provider_i);
    show_chat_fields(hwnd);

    fill_combo(hwnd, IDC_PRONOUN, &[tr("Ele (o mascote)").into(), tr("Ela (a mascote)").into()], 0);
    let poses: Vec<String> = Pose::ALL.iter().map(|p| p.label().to_string()).collect();
    fill_combo(hwnd, IDC_POSE, &poses, 0);
    fill_plugins(hwnd, None);
}

/// Combos que listam mascotes (Geral e tr("Começar a partir de")).
unsafe fn fill_mascot_combos(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (names, current) = {
        let Ok(st) = rc.try_borrow() else { return };
        let names: Vec<String> = st.packs.iter().map(|p| p.name.clone()).collect();
        let current = st.packs.iter().position(|p| p.id == st.draft.mascot).unwrap_or(0);
        (names, current)
    };
    fill_combo(hwnd, IDC_MASCOT, &names, current);
    let templates: Vec<String> = std::iter::once(tr("Desenho em branco").to_string()).chain(names).collect();
    fill_combo(hwnd, IDC_TEMPLATE, &templates, 0);
}

// --- lembretes ----------------------------------------------------------------

unsafe fn fill_list(hwnd: HWND, select: Option<usize>) {
    let Some(rc) = state_rc(hwnd) else { return };
    let rows: Vec<(String, String, bool)> = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.loading = true;
        st.draft.companion.reminders.iter().map(|r| (r.kind.label().to_string(), format!("{} min", r.minutes), r.on)).collect()
    };
    let list = item(hwnd, IDC_LIST);
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    for (i, (label, every, on)) in rows.iter().enumerate() {
        insert_row(list, i, &[label, every]);
        set_checked(list, i, *on);
    }
    if let Some(i) = select {
        set_state(list, i, LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
        SendMessageW(list, LVM_ENSUREVISIBLE, i, 0);
    }
    if let Ok(mut st) = rc.try_borrow_mut() {
        st.loading = false;
    }
    show_selection(hwnd, select);
}

unsafe fn set_state(list: HWND, index: usize, mask: u32, state: u32) {
    let mut row: LVITEMW = zeroed();
    row.stateMask = mask;
    row.state = state;
    SendMessageW(list, LVM_SETITEMSTATE, index, &row as *const _ as LPARAM);
}

unsafe fn selected(hwnd: HWND) -> Option<usize> {
    let i = SendMessageW(item(hwnd, IDC_LIST), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM);
    (i >= 0).then_some(i as usize)
}

/// Mostra o lembrete selecionado nos campos de edição.
unsafe fn show_selection(hwnd: HWND, index: Option<usize>) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (fields, custom, has_reminder) = {
        let Ok(st) = rc.try_borrow() else { return };
        let reminder = index.and_then(|i| st.draft.companion.reminders.get(i));
        let custom = reminder.is_some_and(|r| matches!(r.kind, ReminderKind::Custom(_)));
        let fields = reminder.map(|r| (r.kind.label().to_string(), r.minutes.to_string()));
        (fields, custom, reminder.is_some())
    };
    if let Some((label, minutes)) = fields {
        set_text(hwnd, IDC_TEXT, &label);
        set_text(hwnd, IDC_MINUTES, &minutes);
    }
    // O texto dos lembretes embutidos vem das falas do mascote: só o intervalo muda.
    EnableWindow(item(hwnd, IDC_TEXT), (!has_reminder || custom) as BOOL);
    EnableWindow(item(hwnd, IDC_UPDATE), has_reminder as BOOL);
    EnableWindow(item(hwnd, IDC_REMOVE), custom as BOOL);
}

/// Lê um número dos campos; avisa e devolve `None` se estiver fora da faixa.
unsafe fn number(hwnd: HWND, id: i32, range: std::ops::RangeInclusive<u32>, what: &str) -> Option<u32> {
    let value = text_of(item(hwnd, id)).parse::<u32>().ok().filter(|v| range.contains(v));
    if value.is_none() {
        info(hwnd, &fill(tr("{}: use um número entre {} e {}."), &[&what, range.start(), range.end()]));
        SetFocus(item(hwnd, id));
    }
    value
}

unsafe fn on_reminder_command(hwnd: HWND, id: i32) {
    let Some(rc) = state_rc(hwnd) else { return };
    match id {
        IDC_ADD | IDC_UPDATE => {
            let editing = if id == IDC_UPDATE { selected(hwnd) } else { None };
            let Some(minutes) = number(hwnd, IDC_MINUTES, 1..=1440, tr("Intervalo")) else { return };
            let text = text_of(item(hwnd, IDC_TEXT));
            let builtin = rc.try_borrow().ok().is_some_and(|st| {
                editing.is_some_and(|i| st.draft.companion.reminders.get(i).is_some_and(|r| !matches!(r.kind, ReminderKind::Custom(_))))
            });
            if text.is_empty() && !builtin {
                info(hwnd, tr("Escreva o texto do lembrete."));
                SetFocus(item(hwnd, IDC_TEXT));
                return;
            }
            let (index, clear_text, full_msg) = {
                let Ok(mut st) = rc.try_borrow_mut() else { return };
                let reminders = &mut st.draft.companion.reminders;
                match editing {
                    Some(i) if i < reminders.len() => {
                        reminders[i].minutes = minutes;
                        if !builtin {
                            reminders[i].kind = ReminderKind::Custom(text);
                        }
                        (Some(i), false, false)
                    }
                    Some(_) => (None, false, false),
                    None => {
                        if reminders.len() >= ReminderKind::BUILT_IN.len() + MAX_REMINDERS {
                            (None, false, true)
                        } else {
                            reminders.push(Reminder { on: true, minutes, kind: ReminderKind::Custom(text) });
                            (Some(reminders.len() - 1), true, false)
                        }
                    }
                }
            };
            if full_msg {
                return info(hwnd, &fill(tr("Dá para ter até {} lembretes seus."), &[&MAX_REMINDERS]));
            }
            if clear_text {
                set_text(hwnd, IDC_TEXT, "");
            }
            if let Some(index) = index {
                fill_list(hwnd, Some(index));
            }
        }
        IDC_REMOVE => {
            let sel = selected(hwnd);
            let removed = rc.try_borrow_mut().ok().is_some_and(|mut st| {
                if let Some(i) = sel {
                    if st.draft.companion.reminders.get(i).is_some_and(|r| matches!(r.kind, ReminderKind::Custom(_))) {
                        st.draft.companion.reminders.remove(i);
                        return true;
                    }
                }
                false
            });
            if removed {
                set_text(hwnd, IDC_TEXT, "");
                fill_list(hwnd, None);
            }
        }
        _ => {}
    }
}

unsafe fn on_list_change(hwnd: HWND, nm: &NMLISTVIEW) {
    let Some(rc) = state_rc(hwnd) else { return };
    let update_selection = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        if st.loading || nm.uChanged & LVIF_STATE == 0 || nm.iItem < 0 {
            return;
        }
        let i = nm.iItem as usize;
        if let (Some(on), Some(r)) = (check_toggled(nm), st.draft.companion.reminders.get_mut(i)) {
            r.on = on;
        }
        (nm.uOldState ^ nm.uNewState) & LVIS_SELECTED != 0
    };
    if update_selection {
        show_selection(hwnd, selected(hwnd));
    }
}

// --- conversa -------------------------------------------------------------------

unsafe fn show_chat_fields(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (api_base, model, key_env) = {
        let Ok(st) = rc.try_borrow() else { return };
        (st.chat.api_base.clone(), st.chat.model.clone(), st.chat.key_env.clone())
    };
    set_text(hwnd, IDC_BASE, &api_base);
    set_text(hwnd, IDC_MODEL, &model);
    set_text(hwnd, IDC_KEYENV, &key_env);
    show_key_status(hwnd);
}

unsafe fn show_key_status(hwnd: HWND) {
    let name = text_of(item(hwnd, IDC_KEYENV));
    let (text, removable) = if name.is_empty() {
        (tr("Este serviço não usa chave.").to_string(), false)
    } else if !secret::valid_name(&name) {
        (tr("Use só letras, números e _ no nome.").to_string(), false)
    } else {
        match secret::find(&name) {
            Some(KeySource::Vault) => (tr("✓ Chave salva.").to_string(), true),
            Some(KeySource::Environment) => (fill(tr("✓ Usando a variável de ambiente {}."), &[&name]), false),
            None => (tr("Nenhuma chave salva ainda.").to_string(), false),
        }
    };
    // Build de teste/debug: deixa claro que as chaves reais não estão em jogo.
    let text = if secret::ISOLATED { tr("modo de teste: as chaves reais estão desativadas.").to_string() } else { text };
    set_text(hwnd, IDC_KEY_STATUS, &text);
    EnableWindow(item(hwnd, IDC_KEY_REMOVE), removable as BOOL);
    EnableWindow(item(hwnd, IDC_KEY), (!name.is_empty()) as BOOL);
}

/// Mostra um problema num campo da aba Conversa e devolve `false`.
unsafe fn chat_field_error(hwnd: HWND, id: i32, text: &str) -> bool {
    show_page(hwnd, Page::Chat as usize);
    info(hwnd, text);
    SetFocus(item(hwnd, id));
    false
}

/// Lê os campos da aba Conversa, grava o chat.ini e a chave (se colada).
unsafe fn save_chat(hwnd: HWND) -> bool {
    // Antes de tudo: não guarda a chave se o chat.ini não vai poder ser gravado.
    if let Err(problem) = ChatSettings::writable() {
        info(hwnd, &format!("{problem}\n\n{}", tr("A conversa e a chave não foram salvas.")));
        return false;
    }
    let base = text_of(item(hwnd, IDC_BASE)).trim_end_matches('/').to_string();
    if !config::endpoint_allowed(&base) {
        let text = tr("O endereço da API precisa começar com https://
(http:// só para serviços no seu próprio PC, como o Ollama).");
        return chat_field_error(hwnd, IDC_BASE, text);
    }
    let key_name = text_of(item(hwnd, IDC_KEYENV));
    if !key_name.is_empty() && !secret::valid_name(&key_name) {
        return chat_field_error(hwnd, IDC_KEYENV, tr("O nome da chave só pode ter letras, números e _ (ex.: GEMINI_API_KEY)."));
    }
    let mut key = text_of(item(hwnd, IDC_KEY));
    let clear_key = !key.is_empty();
    if clear_key {
        let saved = secret::save(&key_name, &key);
        secret::zeroize_str(&mut key); // não deixa a chave solta na memória
        if let Err(e) = saved {
            return chat_field_error(hwnd, IDC_KEY, &fill(tr("Não salvei a chave: {}"), &[&e]));
        }
    }
    let model = text_of(item(hwnd, IDC_MODEL));
    let Some(rc) = state_rc(hwnd) else { return false };
    {
        let Ok(mut st) = rc.try_borrow_mut() else { return false };
        let saved = st.chat.commit(|chat| {
            chat.api_base = base;
            chat.model = model;
            chat.key_env = key_name;
            // Serviço pronto escolhido: usa o "esforço" dele; personalizado: não envia.
            chat.effort = chat.provider_index().map_or(String::new(), |i| PROVIDERS[i].4.to_string());
        });
        drop(st); // a mensagem abaixo abre uma janela, que repinta esta
        if let Err(e) = saved {
            let mut text = fill(tr("Não salvei a conversa; continua valendo a anterior.\n\n{}"), &[&e]);
            if clear_key {
                text = format!("{text}\n\n{}", tr("A chave nova já foi guardada."));
            }
            info(hwnd, &text);
            return false;
        }
    }
    if clear_key {
        set_text(hwnd, IDC_KEY, "");
    }
    show_key_status(hwnd);
    true
}

unsafe fn on_chat_command(hwnd: HWND, id: i32) {
    let Some(rc) = state_rc(hwnd) else { return };
    match id {
        IDC_KEY_REMOVE => {
            match secret::remove(&text_of(item(hwnd, IDC_KEYENV))) {
                Ok(()) => show_key_status(hwnd),
                Err(error) => {
                    set_text(hwnd, IDC_KEY_STATUS, tr("Não consegui remover a chave salva."));
                    info(hwnd, &error);
                }
            }
        }
        IDC_GETKEY => {
            let url = PROVIDERS[combo_index(hwnd, IDC_PROVIDER).min(PROVIDERS.len() - 1)].5;
            ShellExecuteW(hwnd, w("open").as_ptr(), w(url).as_ptr(), null(), null(), SW_SHOWNORMAL);
        }
        IDC_TEST => {
            if rc.try_borrow().map_or(true, |st| st.ops.is_busy(Busy::Test)) || !save_chat(hwnd) {
                return;
            }
            {
                let Ok(mut st) = rc.try_borrow_mut() else { return };
                if !st.ops.begin(Busy::Test) {
                    return;
                }
            }
            let plugin = Plugin::native();
            set_text(hwnd, IDC_TEST_RESULT, tr("Testando..."));
            plugins::request(hwnd, WM_TEST_REPLY, &plugin, None, hello_payload(), |reply| reply);
        }
        _ => {}
    }
}

fn hello_payload() -> String {
    chat::payload(tr("Responda em uma frase curta, em português."), &[(true, tr("Diga oi!").into())], None)
}

// --- plugins ----------------------------------------------------------------------

unsafe fn fill_plugins(hwnd: HWND, select: Option<usize>) {
    let Some(rc) = state_rc(hwnd) else { return };
    let rows: Vec<(String, String, String, bool)> = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.loading = true;
        st.plugins
            .iter()
            .map(|p| {
                let status = p.status(&st.draft.plugins);
                let label = match status {
                    Status::On => tr("ligado"),
                    Status::Off => tr("desligado"),
                    Status::Changed => tr("arquivo mudou"),
                    Status::Missing => tr("falta o arquivo"),
                };
                (p.name.clone(), p.kind.label().to_string(), label.to_string(), status == Status::On)
            })
            .collect()
    };
    let list = item(hwnd, IDC_PLUGINS);
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    for (i, (name, kind, label, on)) in rows.iter().enumerate() {
        insert_row(list, i, &[name, kind, label]);
        set_checked(list, i, *on);
    }
    if let Some(i) = select {
        set_state(list, i, LVIS_SELECTED | LVIS_FOCUSED, LVIS_SELECTED | LVIS_FOCUSED);
    }
    if let Ok(mut st) = rc.try_borrow_mut() {
        st.loading = false;
    }
    show_plugin(hwnd, select);
    show_leftovers(hwnd);
}

fn selected_plugin(hwnd: HWND) -> Option<usize> {
    let i = unsafe { SendMessageW(item(hwnd, IDC_PLUGINS), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM) };
    (i >= 0).then_some(i as usize)
}

/// Descrição do plugin selecionado.
/// Acesso sobrando, inclusive de plugins que saíram da lista.
unsafe fn show_leftovers(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let Some(saved) = rc.try_borrow().ok().map(|st| st.saved_plugins.clone()) else { return };
    let notice = crate::permissions::page_notice(&saved);
    if let Some(text) = &notice {
        set_result(hwnd, text);
    }
    EnableWindow(item(hwnd, IDC_PLUGIN_LEFTOVERS), notice.is_some() as BOOL);
}

unsafe fn show_plugin(hwnd: HWND, index: Option<usize>) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (text, has_plugin) = {
        let Ok(st) = rc.try_borrow() else { return };
        let plugin = index.and_then(|i| st.plugins.get(i));
        let text = plugin.map_or(tr("Selecione um plugin para ver os detalhes.").to_string(), |p| {
            let file = p.program.file_name().map_or(String::new(), |f| f.to_string_lossy().into_owned());
            let when = if p.kind == PluginKind::Notice { fill(tr("  •  fala a cada {} min"), &[&p.every]) } else { String::new() };
            let warning = match p.status(&st.draft.plugins) {
                Status::Changed => tr("
O arquivo mudou depois que você ligou: marque de novo só se confiar na nova versão."),
                Status::Missing => tr("
O arquivo do plugin não está mais na pasta."),
                _ => "",
            };
            let access = if p.is_native() {
                tr("Parte do próprio !StayAlone.").to_string()
            } else if !p.folders.is_empty() {
                let asked: Vec<String> = p.folders.iter().map(|(raw, write)| format!("{raw}{}", if *write { tr(" (grava)") } else { "" })).collect();
                let net = if p.internet { tr("Pede internet.") } else { tr("Sem internet.") };
                fill(tr("Isolado (sandbox), com acesso a: {}. {}"), &[&asked.join(", "), &net])
            } else if p.internet {
                tr("Isolado (sandbox): não alcança seus arquivos. Pede internet.").to_string()
            } else {
                tr("Isolado (sandbox): não alcança seus arquivos nem a internet.").to_string()
            };
            let left = crate::permissions::pending_for(&p.id, &st.saved_plugins);
            let left = if left.is_empty() { String::new() } else { format!("\n{}", fill(tr("⚠ O acesso a {} pode continuar."), &[&left.join(", ")])) };
            format!("{}\n{} {file}{when}\n{access}{warning}{left}", p.about, tr("Arquivo:"))
        });
        (text, plugin.is_some())
    };
    set_text(hwnd, IDC_PLUGIN_INFO, &text);
    EnableWindow(item(hwnd, IDC_PLUGIN_TEST), has_plugin as BOOL);
}

unsafe fn on_plugins_change(hwnd: HWND, nm: &NMLISTVIEW) {
    let Some(rc) = state_rc(hwnd) else { return };
    let (post_toggle, update_selection) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        if st.loading || nm.iItem < 0 {
            return;
        }
        let post_toggle = if let Some(on) = check_toggled(nm) {
            // A pergunta de confirmação não pode abrir dentro da notificação da lista.
            st.plugin_toggle = Some((nm.iItem as usize, on));
            true
        } else {
            false
        };
        (post_toggle, (nm.uOldState ^ nm.uNewState) & LVIS_SELECTED != 0)
    };
    if post_toggle {
        PostMessageW(hwnd, WM_PLUGIN_TOGGLE, 0, 0);
    }
    if update_selection {
        show_plugin(hwnd, selected_plugin(hwnd));
    }
}

/// Liga ou desliga o plugin da linha `i`. Só um plugin de conversa fica ligado.
unsafe fn toggle_plugin(hwnd: HWND, i: usize, on: bool) {
    let Some(rc) = state_rc(hwnd) else { return };
    let Some(plugin) = rc.try_borrow().ok().and_then(|st| st.plugins.get(i).cloned()) else { return };
    let approved = if on { approve(hwnd, &plugin) } else { None };
    // Nenhum borrow ficou aberto durante a pergunta modal.
    {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        let st = &mut *st;
        st.draft.plugins.retain(|e| e.id != plugin.id);
        if let Some(enabled) = approved {
            if plugin.kind == PluginKind::Chat {
                let chats: Vec<&str> = st.plugins.iter().filter(|p| p.kind == PluginKind::Chat).map(|p| p.id.as_str()).collect();
                st.draft.plugins.retain(|e| !chats.contains(&e.id.as_str()));
            }
            st.draft.plugins.push(enabled);
        }
    }
    fill_plugins(hwnd, Some(i));
}

/// Pede a sua confirmação e guarda a impressão digital do programa.
unsafe fn approve(hwnd: HWND, plugin: &Plugin) -> Option<Enabled> {
    if !plugin.program.is_file() {
        info(hwnd, &fill(tr("O arquivo do plugin \"{}\" não está mais na pasta."), &[&plugin.name]));
        return None;
    }
    if plugin.is_native() {
        return Some(Enabled { id: plugin.id.clone(), ..Default::default() });
    }
    // A impressão digital sai antes da pergunta: a que você vê é a que fica aprovada.
    let Some(fingerprint) = plugin.fingerprint() else {
        info(hwnd, tr("Não consegui ler o arquivo do plugin."));
        return None;
    };
    let folders = match plugin.requested_folders() {
        Ok(folders) => folders,
        Err(e) => {
            info(hwnd, &fill(tr("O plugin \"{}\" pede uma pasta que o !StayAlone não libera: {}"), &[&plugin.name, &e]));
            return None;
        }
    };
    let labels: Vec<String> = folders.iter().map(Access::label).collect();
    let mut rows = vec![ask::Row { icon: ask::icon::LOCK, text: tr("Isolado do resto do seu PC"), warn: false }];
    rows.extend(labels.iter().map(|l| ask::Row { icon: ask::icon::FOLDER, text: l, warn: true }));
    // Aviso antes de ligar: tirar a permissão depois não vai fechar estas pastas.
    let open: Vec<String> = folders
        .iter()
        .filter_map(|a| crate::sandbox::exposure(std::path::Path::new(&a.path)).ok().flatten())
        .map(|e| crate::permissions::exposure_text(e).to_string())
        .collect();
    rows.extend(open.iter().map(|text| ask::Row { icon: ask::icon::FOLDER, text, warn: true }));
    rows.push(if plugin.internet {
        ask::Row { icon: ask::icon::GLOBE, text: tr("Usa a internet"), warn: true }
    } else {
        ask::Row { icon: ask::icon::GLOBE, text: tr("Sem internet"), warn: false }
    });
    let note = fill(tr("Só ligue se confiar em quem fez · SHA-256 {}…{}"), &[&&fingerprint[..8], &&fingerprint[56..]]);
    let question = ask::Question {
        title: &fill(tr("Ligar \"{}\"?"), &[&plugin.name]),
        subtitle: &plugin.about,
        rows: &rows,
        note: &note,
        yes: tr("Ligar"),
        no: tr("Agora não"),
    };
    if !ask::ask(hwnd, &question) {
        return None;
    }
    Some(Enabled { id: plugin.id.clone(), fingerprint, internet: plugin.internet, folders })
}

/// Mostra o resultado do teste; a barra de rolagem só aparece se o texto não couber.
unsafe fn set_result(hwnd: HWND, text: &str) {
    const VISIBLE_LINES: isize = 4;
    let control = item(hwnd, IDC_PLUGIN_RESULT);
    ShowScrollBar(control, SB_VERT, 0);
    SetWindowTextW(control, w(text).as_ptr());
    if SendMessageW(control, EM_GETLINECOUNT, 0, 0) > VISIBLE_LINES {
        ShowScrollBar(control, SB_VERT, 1);
    }
}

/// O que o plugin escreveu, inteiro (até um limite), linha a linha e sem caracteres de
/// controle, para a caixa do teste.
fn test_output(text: &str) -> String {
    use crate::win::clean_line;
    const MAX: usize = 4000;
    let lines: Vec<String> = text.lines().map(|l| clean_line(l, MAX)).filter(|l| !l.is_empty()).collect();
    let mut out = lines.join("\r\n");
    if out.chars().count() > MAX {
        out = out.chars().take(MAX).collect::<String>() + "…";
    }
    out
}

unsafe fn on_plugin_command(hwnd: HWND, id: i32) {
    let Some(rc) = state_rc(hwnd) else { return };
    match id {
        IDC_PLUGIN_TEST => {
            let sel = selected_plugin(hwnd);
            let test_info = {
                let Ok(mut st) = rc.try_borrow_mut() else { return };
                let Some(plugin) = sel.and_then(|i| st.plugins.get(i).cloned()) else { return };
                if st.ops.is_busy(Busy::Plugin) {
                    return;
                }
                if plugin.status(&st.draft.plugins) != Status::On {
                    None
                } else {
                    let input = match plugin.kind {
                        PluginKind::Chat => hello_payload(),
                        PluginKind::Notice => {
                            let mascot = st.packs.iter().find(|p| p.id == st.draft.mascot).and_then(|p| pack::load(p).ok());
                            let (name, female) = mascot.map_or((tr("Mascote").into(), false), |p| (p.art.name.clone(), p.art.female()));
                            plugins::notice_input(&name, female, 12)
                        }
                    };
                    st.ops.begin(Busy::Plugin);
                    let approved = plugin.approved(&st.draft.plugins);
                    Some((plugin, approved, input))
                }
            };
            let Some((plugin, approved, input)) = test_info else {
                set_result(hwnd, tr("Ligue o plugin para testar."));
                return;
            };
            set_result(hwnd, &fill(tr("Testando \"{}\"..."), &[&plugin.name]));
            plugins::request(hwnd, WM_PLUGIN_REPLY, &plugin, approved, input, |reply| reply);
        }
        IDC_PLUGIN_LEFTOVERS => {
            let Some((owner, saved)) = rc.try_borrow().ok().map(|st| (st.owner, st.saved_plugins.clone())) else { return };
            crate::permissions::retry_now(owner, &saved);
            set_result(hwnd, tr("Tentando retirar. Se algo continuar, aviso; use \"Atualizar lista\" para conferir."));
        }
        IDC_PLUGIN_FOLDER => {
            if let Some(dir) = plugins::prepare_dir() {
                ShellExecuteW(hwnd, w("open").as_ptr(), w(&dir.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
        }
        IDC_PLUGIN_RELOAD => {
            if let Ok(mut st) = rc.try_borrow_mut() {
                st.plugins = plugins::list();
            }
            fill_plugins(hwnd, None);
        }
        _ => {}
    }
}

// --- criar mascote --------------------------------------------------------------

/// Coloca um desenho no editor (e nos campos de nome/personalidade).
unsafe fn load_drawing(hwnd: HWND, drawing: Drawing, keep_name: bool) {
    let (name, about, female) = (drawing.name.clone(), drawing.about.clone(), drawing.female);
    if keep_name {
        set_text(hwnd, IDC_NAME, &name);
    }
    set_text(hwnd, IDC_ABOUT, &about);
    SendMessageW(item(hwnd, IDC_PRONOUN), CB_SETCURSEL, female as usize, 0);
    if let Some(rc) = state_rc(hwnd) {
        if let Ok(mut st) = rc.try_borrow_mut() {
            st.drawing = drawing;
            st.color = 1;
            st.pose = Pose::Idle;
        }
    }
    SendMessageW(item(hwnd, IDC_POSE), CB_SETCURSEL, 0, 0);
    redraw_editor(hwnd);
}

unsafe fn on_maker_command(hwnd: HWND, id: i32, code: u32) {
    let Some(rc) = state_rc(hwnd) else { return };
    match id {
        IDC_TEMPLATE if code == CBN_SELCHANGE => {
            let i = combo_index(hwnd, IDC_TEMPLATE);
            let loaded = {
                let Ok(st) = rc.try_borrow() else { return };
                match i.checked_sub(1).and_then(|p| st.packs.get(p)) {
                    None => Ok(Some(Drawing::blank())),
                    Some(info) => match pack::load(info) {
                        Ok(p) => Ok(Drawing::from_sheet(&p.art.sheet, p.art.female())),
                        Err(e) => Err(e),
                    },
                }
            };
            match loaded {
                // O nome fica para você escolher: salvar com o nome de um embutido o substituiria.
                Ok(Some(drawing)) => load_drawing(hwnd, drawing, false),
                Ok(None) => {}
                Err(e) => info_err(hwnd, &e),
            }
        }
        IDC_POSE if code == CBN_SELCHANGE => {
            let i = combo_index(hwnd, IDC_POSE);
            if let Ok(mut st) = rc.try_borrow_mut() {
                st.pose = Pose::ALL[i.min(Pose::ALL.len() - 1)];
            }
            redraw_editor(hwnd);
        }
        IDC_CLEAR => {
            if let Ok(mut st) = rc.try_borrow_mut() {
                let pose = st.pose;
                st.drawing.clear(pose);
            }
            redraw_editor(hwnd);
        }
        IDC_MIRROR => {
            if let Ok(mut st) = rc.try_borrow_mut() {
                let pose = st.pose;
                st.drawing.mirror(pose);
            }
            redraw_editor(hwnd);
        }
        IDC_SAVE_MASCOT => save_mascot(hwnd),
        IDC_AI_GO => {
            let description = text_of(item(hwnd, IDC_AI_TEXT));
            if rc.try_borrow().map_or(true, |st| st.ops.is_busy(Busy::Draw)) {
                return;
            }
            if description.is_empty() {
                info(hwnd, tr("Descreva o mascote que você quer (ex.: um polvo roxo de chapéu)."));
                SetFocus(item(hwnd, IDC_AI_TEXT));
                return;
            }
            if !save_chat(hwnd) {
                return;
            }
            {
                let Ok(mut st) = rc.try_borrow_mut() else { return };
                if !st.ops.begin(Busy::Draw) {
                    return;
                }
            }
            let plugin = Plugin::native();
            set_text(hwnd, IDC_AI_STATUS, tr("Desenhando... isso pode levar alguns segundos."));
            let payload = chat::payload(&chat::draw_prompt(), &[(true, description)], Some(4096));
            plugins::request(hwnd, WM_DRAW_REPLY, &plugin, None, payload, |reply| reply);
        }
        _ => {}
    }
}

unsafe fn info_err(hwnd: HWND, e: &str) {
    info(hwnd, &fill(tr("Não consegui abrir esse mascote.\n\n{}"), &[&e]));
}

unsafe fn save_mascot(hwnd: HWND) {
    let name = text_of(item(hwnd, IDC_NAME));
    let about = text_of(item(hwnd, IDC_ABOUT));
    let female = combo_index(hwnd, IDC_PRONOUN) == 1;
    let Some(rc) = state_rc(hwnd) else { return };
    let (id, empty, mascot_name) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.drawing.name = name;
        st.drawing.about = about;
        st.drawing.female = female;
        (st.drawing.id(), st.drawing.is_empty(), st.drawing.name.clone())
    };
    if mascot_name.is_empty() {
        info(hwnd, tr("Dê um nome para o seu mascote."));
        SetFocus(item(hwnd, IDC_NAME));
        return;
    }
    if empty {
        info(hwnd, tr("Desenhe alguma coisa primeiro (ou comece a partir de um mascote)."));
        return;
    }
    let Some(dir) = pack::user_dir().map(|d| d.join(&id)) else { return };
    let replaces = pack::EMBEDDED.iter().any(|(e, ..)| *e == id) || dir.exists();
    if replaces {
        let msg = fill(tr("Já existe um mascote chamado \"{}\". Substituir?"), &[&mascot_name]);
        if MessageBoxW(hwnd, w(&msg).as_ptr(), w("!StayAlone").as_ptr(), MB_YESNO | MB_ICONQUESTION) != IDYES {
            return;
        }
    }
    let content = {
        let Ok(st) = rc.try_borrow() else { return };
        st.drawing.to_mascot_txt()
    };
    let written = std::fs::create_dir_all(&dir)
        .map_err(|e| e.to_string())
        .and_then(|()| crate::config::write_atomic(&dir.join("mascot.txt"), content.as_bytes()));
    if let Err(e) = written {
        return info(hwnd, &fill(tr("Não consegui salvar o mascote.\n\n{}"), &[&e]));
    }
    // Atualiza as listas e já coloca o mascote novo na tela.
    let owner = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.packs = pack::list();
        st.draft.mascot = id.clone();
        st.owner
    };
    let template = combo_index(hwnd, IDC_TEMPLATE);
    fill_mascot_combos(hwnd);
    SendMessageW(item(hwnd, IDC_TEMPLATE), CB_SETCURSEL, template, 0);
    mailbox::post(owner, WM_MASCOT_SAVED, id);
    let saved = if female { tr("Salvo! A {} já está na sua área de trabalho.") } else { tr("Salvo! O {} já está na sua área de trabalho.") };
    set_text(hwnd, IDC_AI_STATUS, &fill(saved, &[&mascot_name]));
}

unsafe fn on_reply(hwnd: HWND, op: Busy, reply: Reply) {
    let Some(rc) = state_rc(hwnd) else { return };
    let active = rc.try_borrow_mut().ok().is_some_and(|mut st| st.ops.finish(op));
    if !active {
        return;
    }
    match (op, reply) {
        (Busy::Test, Ok(text)) => set_text(hwnd, IDC_TEST_RESULT, &fill(tr("✓ Funcionou! \"{}\""), &[&chat::shorten(&text)])),
        (Busy::Test, Err(e)) => set_text(hwnd, IDC_TEST_RESULT, &format!("✗ {}", chat::shorten(&e))),
        (Busy::Draw, Ok(text)) => match Drawing::from_ai(&text) {
            Ok(drawing) => {
                SendMessageW(item(hwnd, IDC_TEMPLATE), CB_SETCURSEL, 0, 0);
                load_drawing(hwnd, drawing, true);
                set_text(hwnd, IDC_AI_STATUS, tr("Pronto! Ajuste o desenho se quiser e clique em Salvar e usar."));
            }
            Err(e) => set_text(hwnd, IDC_AI_STATUS, &format!("Hmm, {e}")),
        },
        (Busy::Draw, Err(e)) => set_text(hwnd, IDC_AI_STATUS, &fill(tr("Não deu: {}"), &[&chat::shorten(&e)])),
        (Busy::Plugin, Ok(text)) if text.is_empty() => {
            set_result(hwnd, tr("✓ Rodou, mas não tinha nada para falar desta vez."));
        }
        (Busy::Plugin, Ok(text)) => set_result(hwnd, &fill(tr("✓ Respondeu: {}"), &[&test_output(&text)])),
        (Busy::Plugin, Err(e)) => set_result(hwnd, &format!("✗ {}", test_output(&e))),
        (Busy::GalleryList, Ok(text)) => {
            let count = if let Ok(mut st) = rc.try_borrow_mut() {
                st.gallery = gallery::parse_lines(&text);
                st.gallery_loaded = true;
                st.gallery.len()
            } else {
                return;
            };
            fill_gallery(hwnd);
            set_text(hwnd, IDC_GALLERY_STATUS, &fill(tr("{} mascotes na galeria."), &[&count]));
        }
        (Busy::GalleryList, Err(e)) => {
            set_text(hwnd, IDC_GALLERY_STATUS, &fill(tr("Não consegui abrir a galeria: {}"), &[&chat::shorten(&e)]));
        }
        (Busy::GalleryInstall, Ok(_)) => {
            if let Ok(mut st) = rc.try_borrow_mut() {
                st.packs = pack::list();
            }
            fill_mascot_combos(hwnd);
            set_text(hwnd, IDC_GALLERY_STATUS, tr("Instalado! Escolha o mascote na página Geral (ou no painel)."));
            show_gallery_item(hwnd);
        }
        (Busy::GalleryInstall, Err(e)) => {
            set_text(hwnd, IDC_GALLERY_STATUS, &fill(tr("Não instalei: {}"), &[&chat::shorten(&e)]));
            show_gallery_item(hwnd);
        }
    }
}

// --- OK -------------------------------------------------------------------------

unsafe fn show_memory_status(hwnd: HWND) {
    let text = match memory::try_load().map(|facts| facts.len()) {
        Err(_) => tr("Não consegui ler a memória.").to_string(),
        Ok(0) => tr("Ainda não lembra de nada.").to_string(),
        Ok(1) => tr("Lembra de 1 coisa.").to_string(),
        Ok(n) => fill(tr("Lembra de {} coisas."), &[&n]),
    };
    set_text(hwnd, IDC_MEMORY_STATUS, &text);
}

unsafe fn on_memory_command(hwnd: HWND, id: i32) {
    match id {
        IDC_MEMORY_OPEN => {
            if let Some(path) = memory::create() {
                ShellExecuteW(hwnd, w("open").as_ptr(), w(&path.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
        }
        IDC_MEMORY_CLEAR => {
            let question = w(tr("Esquecer tudo o que o mascote lembra de você?"));
            if MessageBoxW(hwnd, question.as_ptr(), w("!StayAlone").as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
                match memory::forget_all() {
                    Ok(()) => show_memory_status(hwnd),
                    Err(error) => {
                        set_text(hwnd, IDC_MEMORY_STATUS, tr("Não consegui apagar a memória."));
                        info(hwnd, &error);
                    }
                }
            }
        }
        _ => {}
    }
}

/// O estado fica no próprio controle (é ele que o leitor de tela consulta).
unsafe fn is_checked(hwnd: HWND, id: i32) -> bool {
    SendMessageW(item(hwnd, id), BM_GETCHECK, 0, 0) == 1
}

unsafe fn set_checked_box(hwnd: HWND, id: i32, on: bool) {
    SendMessageW(item(hwnd, id), BM_SETCHECK, on as WPARAM, 0);
    InvalidateRect(item(hwnd, id), null(), 0);
}

unsafe fn on_ok(hwnd: HWND) {
    let Some(away) = number(hwnd, IDC_AWAY, 1..=120, tr("Tempo para considerar ausente")) else {
        return show_page(hwnd, Page::General as usize);
    };
    let Some(water_goal) = number(hwnd, IDC_WATER_GOAL, 0..=30, tr("Meta de água")) else {
        return show_page(hwnd, Page::Reminders as usize);
    };
    let Some(focus) = number(hwnd, IDC_FOCUS, 1..=180, tr("Foco (pomodoro)")) else {
        return show_page(hwnd, Page::Reminders as usize);
    };
    let Some(pause) = number(hwnd, IDC_BREAK, 1..=60, tr("Pausa do foco")) else {
        return show_page(hwnd, Page::Reminders as usize);
    };
    let birthday = text_of(item(hwnd, IDC_BIRTHDAY));
    let parsed_birthday = config::parse_birthday(&birthday);
    if !birthday.is_empty() && parsed_birthday.is_none() {
        show_page(hwnd, Page::General as usize);
        info(hwnd, tr("Aniversário: use dia/mês, por exemplo 25/12."));
        SetFocus(item(hwnd, IDC_BIRTHDAY));
        return;
    }
    let focus_quiet = is_checked(hwnd, IDC_FOCUS_QUIET);
    let chat_hotkey = is_checked(hwnd, IDC_HOTKEY);
    let accessories = is_checked(hwnd, IDC_ACCESSORIES);
    let pc_helper = is_checked(hwnd, IDC_PC_HELPER);
    let pc_mood_i = combo_index(hwnd, IDC_PC_MOOD);
    let mascot_i = combo_index(hwnd, IDC_MASCOT);
    let size_i = combo_index(hwnd, IDC_SIZE);
    let speed = combo_index(hwnd, IDC_SPEED) as u32 + 1;
    let quiet_in_meetings = is_checked(hwnd, IDC_MEETINGS);
    let memory = is_checked(hwnd, IDC_MEMORY);
    let buddy_i = combo_index(hwnd, IDC_BUDDY);
    let theme_i = combo_index(hwnd, IDC_THEME);
    let language_i = combo_index(hwnd, IDC_LANGUAGE);
    let autostart = is_checked(hwnd, IDC_AUTOSTART);

    let Some(rc) = state_rc(hwnd) else { return };
    // Mascote novo que não abre: avisa antes de gravar qualquer coisa.
    let broken = rc.try_borrow().ok().and_then(|st| {
        let info = st.packs.get(mascot_i).filter(|p| p.id != st.saved_mascot)?;
        crate::Phrases::parse(crate::phrases::embedded()).and_then(|base| crate::load_pack(info, &base)).err().map(|e| (info.name.clone(), e))
    });
    if let Some((name, e)) = broken {
        show_page(hwnd, Page::General as usize);
        return info(hwnd, &fill(tr("Não consegui carregar '{}'.\n\n{}"), &[&name, &e]));
    }
    // chat.ini ilegível: avisa e salva o resto, sem travar o OK.
    let chat = ChatSettings::writable();
    let chat_saved = chat.is_ok();
    if let Err(problem) = chat {
        info(hwnd, &format!("{problem}\n\n{}", tr("A conversa e a chave não foram salvas.")));
    } else if !save_chat(hwnd) {
        return;
    }
    let (owner, saved) = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.draft.companion.water_goal = water_goal;
        st.draft.companion.focus_minutes = focus;
        st.draft.companion.break_minutes = pause;
        st.draft.companion.focus_holds_reminders = focus_quiet;
        st.draft.chat_hotkey = chat_hotkey;
        st.draft.accessories = accessories;
        st.draft.pc_helper = pc_helper;
        st.draft.pc_mood = Sensitivity::ALL[pc_mood_i.min(Sensitivity::ALL.len() - 1)];
        // Mascote fora da lista aparece como o primeiro: sem mexer, não troca a escolha.
        let shown = st.packs.iter().position(|p| p.id == st.draft.mascot).unwrap_or(0);
        if let Some(p) = st.packs.get(mascot_i).filter(|_| mascot_i != shown) {
            st.draft.mascot = p.id.clone();
        }
        st.draft.size = Size::ALL[size_i.min(Size::ALL.len() - 1)];
        st.draft.speed = speed;
        st.draft.companion.away_minutes = away;
        st.draft.birthday = parsed_birthday;
        st.draft.quiet_in_meetings = quiet_in_meetings;
        st.draft.memory = memory;
        st.draft.buddy = buddy_i.checked_sub(1).and_then(|i| st.packs.get(i)).map_or(String::new(), |p| p.id.clone());
        st.draft.theme = Theme::ALL[theme_i.min(Theme::ALL.len() - 1)];
        st.draft.language = Language::ALL[language_i.min(Language::ALL.len() - 1)];
        // Grava antes de fechar: se falhar, a janela fica aberta com o que você digitou.
        let autostart = config::autostart_change(st.opened_autostart, autostart);
        let saved = Config::save_edit(&st.opened, &st.draft).map(|config| Draft { config, autostart });
        st.saved = saved.is_ok();
        (st.owner, saved)
    };
    let draft = match saved {
        Ok(draft) => draft,
        Err(e) => {
            let mut text = fill(tr("Não salvei as configurações; continuam valendo as anteriores.\n\n{}"), &[&e]);
            // A conversa é outro arquivo e foi gravada logo antes: não dizer que ficou como estava.
            if chat_saved {
                text = format!("{text}\n\n{}", tr("Já a conversa (serviço, modelo e chave) foi salva."));
            }
            return info(hwnd, &text);
        }
    };
    mailbox::post(owner, WM_SETTINGS_APPLY, draft);
    DestroyWindow(hwnd);
}

/// Volta ao padrão, com cópia do que havia, depois de confirmar.
unsafe fn on_reset(hwnd: HWND) {
    let rows = [
        ask::Row { icon: ask::icon::FOLDER, text: tr("Guardo uma cópia (.bak) antes"), warn: false },
        ask::Row { icon: ask::icon::WARNING, text: tr("Lembretes e conversa voltam ao padrão"), warn: true },
    ];
    let question = ask::Question {
        title: tr("Restaurar configurações?"),
        subtitle: tr("Memória, mascotes, plugins e chaves ficam como estão."),
        rows: &rows,
        note: tr("O início com o Windows não muda"),
        yes: tr("Restaurar"),
        no: tr("Cancelar"),
    };
    if !ask::ask(hwnd, &question) {
        return;
    }
    let config = match Config::reset() {
        Ok(config) => config,
        Err(e) => return info(hwnd, &fill(tr("Não consegui restaurar tudo.\n\n{}"), &[&e])),
    };
    let Some(rc) = state_rc(hwnd) else { return };
    let owner = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        st.saved = true;
        st.owner
    };
    mailbox::post(owner, WM_SETTINGS_APPLY, Draft { config, autostart: None });
    DestroyWindow(hwnd);
}

// --- pintura: barra lateral, título da página e cartões ------------------------------

/// Item `i` da navegação, em pixels.
const IDC_NAV_FIRST: i32 = 900;

/// Cria os itens da barra lateral (as páginas e "Sobre"): botões de opção com
/// o nome da página, desenhados em `nav_custom_draw`. O leitor de tela sabe qual
/// está escolhido, e as setas trocam de página sem sair da barra.
unsafe fn add_nav(parent: HWND, dpi: u32) -> Vec<HWND> {
    let version = fill(tr("Sobre · v{}"), &[&env!("CARGO_PKG_VERSION")]);
    let labels = PAGES.iter().map(|&(_, _, label)| tr(label).to_string()).chain(std::iter::once(version));
    let items = labels
        .enumerate()
        .map(|(i, label)| {
            let r = if i == ABOUT { about_rect(dpi) } else { nav_rect(i, dpi) };
            let group = if i == 0 { WS_GROUP | WS_TABSTOP } else { 0 };
            CreateWindowExW(
                0,
                w("BUTTON").as_ptr(),
                w(&label).as_ptr(),
                WS_CHILD | WS_VISIBLE | BS_AUTORADIOBUTTON as u32 | group,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                parent,
                (IDC_NAV_FIRST + i as i32) as isize as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        })
        .collect();
    // Fecha o grupo: as setas não passam para os controles da página.
    CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_CHILD | WS_GROUP, 0, 0, 0, 0, parent, null_mut(), GetModuleHandleW(null()), null());
    items
}

/// Qual página o controle da barra lateral abre.
unsafe fn nav_page(control: HWND) -> Option<usize> {
    let i = GetDlgCtrlID(control) - IDC_NAV_FIRST;
    (0..=ABOUT as i32).contains(&i).then_some(i as usize)
}

/// Desenho de um item da barra lateral.
unsafe fn nav_custom_draw(hwnd: HWND, cd: &NMCUSTOMDRAW, page: usize) -> LRESULT {
    if cd.dwDrawStage != CDDS_PREPAINT {
        return CDRF_DODEFAULT as LRESULT;
    }
    let Some(rc) = state_rc(hwnd) else { return CDRF_DODEFAULT as LRESULT };
    let Ok(st) = rc.try_borrow() else { return CDRF_DODEFAULT as LRESULT };
    let control = cd.hdr.hwndFrom;
    let s = |v: i32| scale(v, st.dpi);
    let (w, h) = (cd.rc.right - cd.rc.left, cd.rc.bottom - cd.rc.top);
    let (center, left) = (DT_CENTER | DT_VCENTER | DT_SINGLELINE, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    let selected = page == st.page;
    let focused = GetFocus() == control && SendMessageW(control, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
    let mut c = Canvas::new(w.max(1), h.max(1));
    c.fill(0, 0, w, h, argb(theme::sidebar()));
    if selected {
        c.card((0, 0, w, h), s(8), argb(theme::card()), argb(theme::border()));
        c.round_rect(s(6), s(11), s(3), h - s(22), s(2), argb(theme::accent()));
    } else if cd.uItemState & CDIS_HOT != 0 {
        c.round_rect(0, 0, w, h, s(8), argb(theme::hover()));
    }
    if focused {
        c.ring((0, 0, w, h), s(8), s(2), argb(theme::accent()));
    }
    let glyph = PAGES.get(page).map_or(icon::INFO, |p| p.1);
    let (ink, font) = if selected { (theme::accent(), st.bold) } else { (theme::muted(), st.font) };
    c.text(st.icons, &glyph.to_string(), RECT { left: s(14), top: 0, right: s(38), bottom: h }, ink, center);
    let text_ink = if selected { theme::text() } else { theme::muted() };
    c.text(font, &text_of(control), RECT { left: s(46), top: 0, right: w - s(6), bottom: h }, text_ink, left);
    c.blit(cd.hdc, cd.rc.left, cd.rc.top);
    CDRF_SKIPDEFAULT as LRESULT
}

fn nav_rect(i: usize, dpi: u32) -> RECT {
    let top = NAV_TOP + i as i32 * NAV_STEP;
    RECT { left: scale(12, dpi), top: scale(top, dpi), right: scale(SIDEBAR - 12, dpi), bottom: scale(top + 40, dpi) }
}

/// O item "Sobre", no rodapé da barra lateral.
fn about_rect(dpi: u32) -> RECT {
    RECT { left: scale(12, dpi), top: scale(HEIGHT - 56, dpi), right: scale(SIDEBAR - 12, dpi), bottom: scale(HEIGHT - 16, dpi) }
}

/// Data de lançamento (gravada na compilação), no formato do idioma.
fn release_date() -> String {
    let date = env!("STAYALONE_RELEASE_DATE"); // AAAA-MM-DD
    let (year, month, day) = (&date[0..4], &date[5..7], &date[8..10]);
    if !crate::lang::is_english() {
        return format!("{day}/{month}/{year}");
    }
    const MONTHS: [&str; 12] =
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    let m = month.parse::<usize>().unwrap_or(1).clamp(1, 12);
    format!("{} {}, {year}", MONTHS[m - 1], day.trim_start_matches('0'))
}

unsafe fn paint(hwnd: HWND) -> bool {
    let Some(rc) = state_rc(hwnd) else { return false };
    let Ok(st) = rc.try_borrow() else { return false };
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut client: RECT = zeroed();
    GetClientRect(hwnd, &mut client);
    let s = |v: i32| scale(v, st.dpi);
    let (center, left) = (DT_CENTER | DT_VCENTER | DT_SINGLELINE, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
    // Tudo num bitmap e depois de uma vez na tela: sem piscar.
    let mut c = Canvas::new(client.right.max(1), client.bottom.max(1));
    let (width, height) = (c.width, c.height);
    c.fill(0, 0, width, height, argb(theme::bg()));

    // Barra lateral: o mascote escolhido (muda ao vivo) e a navegação.
    let side = s(SIDEBAR);
    c.fill(0, 0, side, height, argb(theme::sidebar()));
    c.fill(side - 1, 0, 1, height, argb(theme::border()));
    let box_size = s(84);
    let bx = (side - box_size) / 2;
    c.card((bx, s(24), box_size, box_size), s(20), argb(theme::card()), argb(theme::border()));
    c.sprite_fit(bx + (box_size - s(64)) / 2, s(24) + (box_size - s(64)) / 2, s(64), &st.preview.1);
    c.text(st.bold, &st.preview.0, RECT { left: 0, top: s(116), right: side, bottom: s(140) }, theme::text(), center);
    c.text(st.small, tr("Configurações"), RECT { left: 0, top: s(138), right: side, bottom: s(156) }, theme::muted(), center);
    // Título da página e os cartões atrás dos controles.
    let title = RECT { left: side + s(CARD_X), top: s(14), right: width - s(20), bottom: s(50) };
    let page_title = if st.page == ABOUT { tr("Sobre") } else { tr(PAGES[st.page].2) };
    c.text(st.title, page_title, title, theme::text(), left);
    for (_, r) in st.cards.iter().filter(|(p, _)| *p == st.page) {
        let (x, y) = (side + s(r.left), s(r.top - SHIFT));
        c.card((x, y, s(r.right - r.left), s(r.bottom - r.top)), s(12), argb(theme::card()), argb(theme::border()));
    }
    c.blit(dc, 0, 0);
    EndPaint(hwnd, &ps);
    true
}

/// Botões arredondados: o principal de cada área em laranja, os outros brancos.
unsafe fn draw_button(hwnd: HWND, di: &DRAWITEMSTRUCT) {
    let id = di.CtlID as i32;
    let primary = matches!(id, IDOK | IDC_SAVE_MASCOT | IDC_AI_GO | IDC_ADD | IDC_TEST | IDC_PLUGIN_TEST);
    // Os cantos mostram o fundo de onde o botão está: cartão ou rodapé.
    let background = if matches!(id, IDOK | IDCANCEL | IDC_RESET) { theme::bg() } else { theme::card() };
    if let Some(style) = button_style(hwnd, primary, background) {
        ui::draw_button(di, &style);
    }
}

unsafe fn button_style(hwnd: HWND, primary: bool, background: u32) -> Option<ui::ButtonStyle> {
    let rc = state_rc(hwnd)?;
    let st = rc.try_borrow().ok()?;
    Some(ui::ButtonStyle { primary, background, font: st.font, bold: st.bold, dpi: st.dpi })
}

/// Mascote mostrado na barra lateral: (nome, sprite parado).
fn preview_of(info: Option<&PackInfo>) -> (String, Vec<u32>) {
    let Some(pack) = info.and_then(|i| pack::load(i).ok()) else { return (String::new(), vec![0; PIXELS]) };
    (pack.art.name.clone(), pack.art.pixels(Frame::Idle))
}

unsafe fn refresh_preview(hwnd: HWND) {
    let Some(rc) = state_rc(hwnd) else { return };
    let idx = combo_index(hwnd, IDC_MASCOT);
    let side = {
        let Ok(mut st) = rc.try_borrow_mut() else { return };
        let chosen = st.packs.get(idx);
        st.preview = preview_of(chosen);
        RECT { left: 0, top: 0, right: scale(SIDEBAR, st.dpi), bottom: scale(NAV_TOP, st.dpi) }
    };
    InvalidateRect(hwnd, &side, 0);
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
            draw_button(hwnd, &*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_DPICHANGED => {
            on_dpi_changed(hwnd, (wp & 0xFFFF) as u32, lp);
            0
        }
        WM_COMMAND => {
            let (id, code) = ((wp & 0xFFFF) as i32, ((wp >> 16) & 0xFFFF) as u32);
            match id {
                IDOK => on_ok(hwnd),
                id if (IDC_NAV_FIRST..=IDC_NAV_FIRST + ABOUT as i32).contains(&id) && code == BN_CLICKED => {
                    let page = (id - IDC_NAV_FIRST) as usize;
                    // Marcar o item por código também avisa aqui: só troca se mudou.
                    if state_rc(hwnd).is_some_and(|rc| rc.try_borrow().is_ok_and(|st| st.page != page)) {
                        show_page(hwnd, page);
                    }
                }
                IDCANCEL => {
                    DestroyWindow(hwnd);
                }
                IDC_MASCOT if code == CBN_SELCHANGE => refresh_preview(hwnd),
                IDC_MODS => {
                    if let Some(dir) = pack::prepare_user_dir() {
                        ShellExecuteW(hwnd, w("open").as_ptr(), w(&dir.to_string_lossy()).as_ptr(), null(), null(), SW_SHOWNORMAL);
                    }
                }
                IDC_ADD | IDC_UPDATE | IDC_REMOVE => on_reminder_command(hwnd, id),
                IDC_RESET => on_reset(hwnd),
                IDC_ABOUT_PROJECTS | IDC_ABOUT_GITHUB | IDC_ABOUT_DOWNLOAD => {
                    let url = match id {
                        IDC_ABOUT_PROJECTS => PROJECTS_URL,
                        IDC_ABOUT_GITHUB => GITHUB_URL,
                        _ => DOWNLOAD_URL,
                    };
                    ShellExecuteW(hwnd, w("open").as_ptr(), w(url).as_ptr(), null(), null(), SW_SHOWNORMAL);
                }
                IDC_PROVIDER if code == CBN_SELCHANGE => {
                    let i = combo_index(hwnd, IDC_PROVIDER);
                    let changed = if i < PROVIDERS.len() {
                        state_rc(hwnd).is_some_and(|rc| {
                            if let Ok(mut st) = rc.try_borrow_mut() {
                                let max_tokens = st.chat.max_tokens;
                                st.chat = ChatSettings { max_tokens, ..ChatSettings::provider(i) };
                                true
                            } else {
                                false
                            }
                        })
                    } else {
                        false
                    };
                    if changed {
                        show_chat_fields(hwnd);
                    }
                }
                IDC_KEYENV if code == EN_CHANGE => show_key_status(hwnd),
                IDC_KEY_REMOVE | IDC_GETKEY | IDC_TEST => on_chat_command(hwnd, id),
                IDC_MEMORY_OPEN | IDC_MEMORY_CLEAR => on_memory_command(hwnd, id),
                IDC_TEMPLATE | IDC_POSE | IDC_CLEAR | IDC_MIRROR | IDC_SAVE_MASCOT | IDC_AI_GO => on_maker_command(hwnd, id, code),
                IDC_PLUGIN_TEST | IDC_PLUGIN_FOLDER | IDC_PLUGIN_RELOAD | IDC_PLUGIN_LEFTOVERS => on_plugin_command(hwnd, id),
                IDC_GALLERY_INSTALL | IDC_GALLERY_RELOAD => on_gallery_command(hwnd, id),
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if let (NM_CUSTOMDRAW, Some(page)) = (hdr.code, nav_page(hdr.hwndFrom)) {
                return nav_custom_draw(hwnd, &*(lp as *const NMCUSTOMDRAW), page);
            }
            if hdr.code == NM_CUSTOMDRAW && ui::is_toggle(hdr.hwndFrom) {
                if let Some(style) = button_style(hwnd, false, theme::card()) {
                    return ui::toggle_custom_draw(&*(lp as *const NMCUSTOMDRAW), &style);
                }
            }
            if hdr.idFrom == IDC_LIST as usize && hdr.code == LVN_ITEMCHANGED {
                on_list_change(hwnd, &*(lp as *const NMLISTVIEW));
            } else if hdr.idFrom == IDC_GALLERY as usize && hdr.code == LVN_ITEMCHANGED {
                show_gallery_item(hwnd);
            } else if hdr.idFrom == IDC_PLUGINS as usize && hdr.code == LVN_ITEMCHANGED {
                on_plugins_change(hwnd, &*(lp as *const NMLISTVIEW));
            }
            0
        }
        WM_PLUGIN_TOGGLE => {
            let pending = state_rc(hwnd).and_then(|rc| rc.try_borrow_mut().ok().and_then(|mut st| st.plugin_toggle.take()));
            if let Some((i, on)) = pending {
                toggle_plugin(hwnd, i, on);
            }
            0
        }
        WM_TEST_REPLY | WM_DRAW_REPLY | WM_PLUGIN_REPLY | WM_GALLERY_LIST_REPLY | WM_GALLERY_INSTALL_REPLY => {
            let op = match msg {
                WM_TEST_REPLY => Busy::Test,
                WM_DRAW_REPLY => Busy::Draw,
                WM_PLUGIN_REPLY => Busy::Plugin,
                WM_GALLERY_LIST_REPLY => Busy::GalleryList,
                _ => Busy::GalleryInstall,
            };
            if let Some(reply) = mailbox::take::<Reply>(hwnd, msg) {
                on_reply(hwnd, op, reply);
            }
            0
        }
        // Rótulos ficam sobre os cartões brancos; títulos em destaque e dicas em cinza.
        WM_CTLCOLORSTATIC => {
            let Some(rc) = state_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let Ok(st) = rc.try_borrow() else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let dc = wp as HDC;
            SetBkMode(dc, TRANSPARENT as _);
            let ink = match GetDlgCtrlID(lp as HWND) {
                IDC_SECTION => theme::accent(),
                IDC_HINT => theme::muted(),
                _ => theme::text(),
            };
            SetTextColor(dc, theme::colorref(ink));
            st.card_brush as LRESULT
        }
        // Campos de texto e a lista aberta dos seletores com as cores do tema.
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let Some(rc) = state_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let Ok(st) = rc.try_borrow() else { return DefWindowProcW(hwnd, msg, wp, lp) };
            let dc = wp as HDC;
            SetTextColor(dc, theme::colorref(theme::text()));
            SetBkColor(dc, theme::colorref(theme::card()));
            st.card_brush as LRESULT
        }
        WM_DESTROY => {
            OPEN.with(|o| o.set(null_mut()));
            let revert = state_rc(hwnd).and_then(|rc| {
                let st = rc.try_borrow().ok()?;
                (!st.saved).then(|| (st.owner, st.draft.plugins.clone(), st.saved_plugins.clone()))
            });
            if let Some((owner, draft, saved)) = revert {
                crate::permissions::sync(owner, &draft, &saved);
            }
            0
        }
        WM_NCDESTROY => {
            mailbox::discard(hwnd); // resposta da IA que chegou tarde demais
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
    fn sites_are_short() {
        assert_eq!(site_of("https://generativelanguage.googleapis.com/v1beta/openai/"), "googleapis.com");
        assert_eq!(site_of("https://api.openai.com/v1"), "openai.com");
        assert_eq!(site_of("http://localhost:11434/v1"), "localhost:11434");
        assert_eq!(site_of("http://127.0.0.1:8080/v1"), "127.0.0.1:8080");
        assert_eq!(site_of("https://example.com"), "example.com");
        assert_eq!(site_of(""), "");
    }

    #[test]
    fn settings_ops_are_independent_and_reject_duplicates() {
        let mut ops = Ops::default();
        // Two independent operations run concurrently.
        assert!(ops.begin(Busy::GalleryList));
        assert!(ops.begin(Busy::Test));
        assert!(ops.begin(Busy::Plugin));
        // Duplicate of the same operation is rejected.
        assert!(!ops.begin(Busy::Test));
        // Gallery list and install share the Gallery status slot.
        assert!(!ops.begin(Busy::GalleryInstall));
        // Finishing one operation does not clear another.
        assert!(ops.finish(Busy::Test));
        assert!(!ops.is_busy(Busy::Test));
        assert!(ops.is_busy(Busy::GalleryList));
        assert!(ops.is_busy(Busy::Plugin));
        // Finishing an already-idle operation returns false.
        assert!(!ops.finish(Busy::Test));
        // Finishing gallery list allows gallery install to start.
        assert!(ops.finish(Busy::GalleryList));
        assert!(ops.begin(Busy::GalleryInstall));
        assert!(ops.finish(Busy::GalleryInstall));
        assert!(ops.finish(Busy::Plugin));
    }
}

#[cfg(test)]
mod keyboard {
    use super::*;

    /// Cada item é um controle com nome, para o leitor de tela; e o grupo não
    /// deixa as setas saírem da barra.
    #[test]
    fn sidebar_items_are_one_named_radio_group() {
        unsafe {
            let parent = CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 800, 700, null_mut(), null_mut(), null_mut(), null());
            let items = add_nav(parent, 96);
            let names: Vec<String> = items.iter().map(|&c| text_of(c)).collect();
            let radios = items.iter().all(|&c| GetWindowLongW(c, GWL_STYLE) as u32 & BS_TYPEMASK as u32 == BS_AUTORADIOBUTTON as u32);
            let around = items.last().map(|&last| GetNextDlgGroupItem(parent, last, 0));
            let first = items.first().copied();
            DestroyWindow(parent);
            assert_eq!(names.len(), ABOUT + 1);
            assert_eq!(names[1], tr("Lembretes"));
            assert!(names[ABOUT].starts_with(tr("Sobre · v{}").split('{').next().unwrap()));
            assert!(radios);
            assert_eq!(around, first, "a seta no último volta ao primeiro");
        }
    }

    #[test]
    fn ctrl_tab_and_ctrl_page_keys_reach_every_page() {
        for (vk, shift) in [(VK_TAB, false), (VK_NEXT, false)] {
            let mut page = 0;
            let mut seen = vec![page];
            for _ in 0..PAGES.len() {
                page = page_for_key(page, vk, true, shift).unwrap();
                seen.push(page);
            }
            assert_eq!(seen, (0..=ABOUT).collect::<Vec<_>>(), "{vk}");
            assert_eq!(page_for_key(page, vk, true, shift), Some(0), "dá a volta");
        }
        for (vk, shift) in [(VK_TAB, true), (VK_PRIOR, false)] {
            assert_eq!(page_for_key(0, vk, true, shift), Some(ABOUT), "{vk}");
            assert_eq!(page_for_key(ABOUT, vk, true, shift), Some(ABOUT - 1), "{vk}");
        }
    }

    #[test]
    fn keys_without_ctrl_are_left_to_the_page() {
        for vk in [VK_TAB, VK_NEXT, VK_PRIOR, VK_RETURN] {
            assert_eq!(page_for_key(2, vk, false, false), None, "{vk}");
        }
        assert_eq!(page_for_key(2, VK_RETURN, true, false), None);
    }
}
