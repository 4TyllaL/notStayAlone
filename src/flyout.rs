//! Painel do mascote: abre no clique direito (no mascote ou no ícone da bandeja).
//! Janela em camadas desenhada à mão — cartão com sombra, atalhos grandes, troca
//! de mascote pelo desenho, seletor de tamanho e interruptores. Só existe enquanto
//! está aberto; ao escolher algo, manda a `Action` para o app pelo `mailbox`.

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
        Controls::WM_MOUSELEAVE,
        Input::KeyboardAndMouse::{GetKeyState, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP},
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

use crate::{
    gfx::Canvas,
    lang::{fill, tr},
    mailbox, system,
    theme::{self, argb, icon},
    win::{self, ui_font, w},
};

/// Escolha feita no painel (`Action` no `mailbox`).
pub const WM_FLYOUT_ACTION: u32 = WM_APP + 10;

const WIDTH: i32 = 300;
/// Espaço em volta do cartão para a sombra.
const MARGIN: i32 = 14;
const PAD: i32 = 14;
const RADIUS: i32 = 10;
const FADE_TIMER: usize = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Feed,
    Ball,
    Chat,
    Pomodoro,
    Mascot(usize),
    /// Mais mascotes do que cabem: abre as configurações.
    MoreMascots,
    NewMascot,
    Size(usize),
    Silence,
    Hide,
    Reminders,
    Summary,
    /// Bebeu um copo d'água (conta no resumo do dia).
    Water,
    Settings,
    Quit,
}

/// Um mascote para escolher: nome e o sprite parado (16×16, 0xAARRGGBB).
pub struct Choice {
    pub name: String,
    pub pixels: Vec<u32>,
}

/// Tudo o que o painel mostra, montado pelo app na hora de abrir.
pub struct Model {
    pub name: String,
    pub pixels: Vec<u32>,
    pub hearts: u32,
    pub stats: String,
    pub mascots: Vec<Choice>,
    pub current: usize,
    pub sizes: [&'static str; 4],
    pub size: usize,
    pub ball_out: bool,
    pub pomodoro: bool,
    pub silenced: bool,
    pub hidden: bool,
    pub reminders_on: usize,
    /// Copos d'água de hoje e a meta (0 = sem meta).
    pub water: u32,
    pub water_goal: u32,
}

/// Lado direito de uma linha.
#[derive(Clone, PartialEq, Debug)]
enum Right {
    Nothing,
    Chevron,
    /// Barrinha de progresso e "feito/meta".
    Progress(u32, u32),
    Switch(bool),
    Note(String),
}

#[derive(Clone, PartialEq, Debug)]
enum Part {
    Panel,
    Header,
    Stats,
    Tile { glyph: char, label: &'static str, active: bool },
    Caption(&'static str),
    Mascot(usize),
    Glyph(char),
    Track,
    Segment { label: &'static str, selected: bool },
    Divider,
    Row { glyph: char, label: &'static str, right: Right, danger: bool },
}

#[derive(Clone)]
struct Item {
    rect: RECT,
    part: Part,
    action: Option<Action>,
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Onde fica cada parte do painel (em pixels, para o `dpi`), e a altura total.
fn layout(m: &Model, dpi: u32) -> (Vec<Item>, i32) {
    let s = |v: i32| v * dpi as i32 / 96;
    let (margin, pad, width) = (s(MARGIN), s(PAD), s(WIDTH));
    let (x0, inner) = (margin + pad, width - 2 * pad);
    let mut items = Vec::new();
    let mut add = |r: RECT, part: Part, action: Option<Action>| items.push(Item { rect: r, part, action });
    let mut y = margin + pad;

    add(rect(x0, y, inner, s(48)), Part::Header, None);
    y += s(54);
    add(rect(x0, y, inner, s(20)), Part::Stats, None);
    y += s(30);

    // Atalhos grandes.
    let tiles = [
        (icon::FOOD, tr("Petisco"), false, Action::Feed),
        (icon::GAME, if m.ball_out { tr("Guardar") } else { tr("Bolinha") }, m.ball_out, Action::Ball),
        (icon::CHAT, tr("Conversar"), false, Action::Chat),
        (icon::TIMER, if m.pomodoro { tr("Parar") } else { tr("Foco") }, m.pomodoro, Action::Pomodoro),
    ];
    let gap = s(8);
    let tile_w = (inner - 3 * gap) / 4;
    for (i, (glyph, label, active, action)) in tiles.into_iter().enumerate() {
        let r = rect(x0 + i as i32 * (tile_w + gap), y, tile_w, s(64));
        add(r, Part::Tile { glyph, label, active }, Some(action));
    }
    y += s(64) + s(16);

    // Trocar de mascote clicando no desenho.
    add(rect(x0, y, inner, s(18)), Part::Caption(tr("Mascote")), None);
    y += s(24);
    let slot = s(46);
    let slot_gap = (inner - 5 * slot) / 4;
    let shown = if m.mascots.len() > 5 { 4 } else { m.mascots.len() };
    for i in 0..shown {
        add(rect(x0 + i as i32 * (slot + slot_gap), y, slot, slot), Part::Mascot(i), Some(Action::Mascot(i)));
    }
    let extra = match m.mascots.len() {
        n if n > 5 => Some((icon::MORE, Action::MoreMascots)),
        n if n < 5 => Some((icon::ADD, Action::NewMascot)),
        _ => None,
    };
    if let Some((glyph, action)) = extra {
        add(rect(x0 + shown as i32 * (slot + slot_gap), y, slot, slot), Part::Glyph(glyph), Some(action));
    }
    y += slot + s(16);

    // Tamanho: seletor segmentado.
    add(rect(x0, y, s(90), s(30)), Part::Caption(tr("Tamanho")), None);
    let track_w = s(176);
    let track = rect(x0 + inner - track_w, y, track_w, s(30));
    add(track, Part::Track, None);
    let seg_w = (track_w - s(4)) / 4;
    for (i, label) in m.sizes.into_iter().enumerate() {
        let r = rect(track.left + s(2) + i as i32 * seg_w, y + s(2), seg_w, s(26));
        add(r, Part::Segment { label, selected: i == m.size }, Some(Action::Size(i)));
    }
    y += s(30) + s(12);

    add(rect(x0, y, inner, 1), Part::Divider, None);
    y += s(8);
    let row_h = s(36);
    let reminders = match m.reminders_on {
        0 => tr("nenhum ligado").to_string(),
        1 => tr("1 ligado").to_string(),
        n => fill(tr("{} ligados"), &[&n]),
    };
    let water = match (m.water, m.water_goal) {
        (done, goal) if goal > 0 => Right::Progress(done, goal),
        (0, _) => Right::Note(tr("nenhum hoje").to_string()),
        (n, _) => Right::Note(fill(tr("{} hoje"), &[&n])),
    };
    let rows = [
        (icon::WATER, tr("Bebi água"), water, Action::Water),
        (icon::MUTE, tr("Silenciar por 1 hora"), Right::Switch(m.silenced), Action::Silence),
        (icon::HIDE, tr("Esconder o mascote"), Right::Switch(m.hidden), Action::Hide),
        (icon::BELL, tr("Lembretes"), Right::Note(reminders), Action::Reminders),
        (icon::CALENDAR, tr("Resumo do dia"), Right::Nothing, Action::Summary),
        (icon::SETTINGS, tr("Configurações"), Right::Chevron, Action::Settings),
    ];
    for (glyph, label, right, action) in rows {
        add(rect(x0 - s(6), y, inner + s(12), row_h), Part::Row { glyph, label, right, danger: false }, Some(action));
        y += row_h;
    }
    y += s(4);
    add(rect(x0, y, inner, 1), Part::Divider, None);
    y += s(5);
    let quit = Part::Row { glyph: icon::POWER, label: tr("Sair"), right: Right::Nothing, danger: true };
    add(rect(x0 - s(6), y, inner + s(12), row_h), quit, Some(Action::Quit));
    y += row_h + pad - s(4);

    let height = y + margin;
    items.insert(0, Item { rect: rect(margin, margin, width, y - margin), part: Part::Panel, action: None });
    (items, height)
}

/// Para onde o foco do teclado vai com a tecla `vk`: Tab anda item a item, as
/// setas andam por linha e coluna. A primeira tecla entra no painel.
fn step(items: &[Item], focus: Option<usize>, vk: u16, shift: bool) -> Option<usize> {
    let all: Vec<usize> = (0..items.len()).filter(|&i| items[i].action.is_some()).collect();
    let (&first, &last) = (all.first()?, all.last()?);
    if ![VK_TAB, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_HOME, VK_END].contains(&vk) {
        return focus;
    }
    let back = vk == VK_UP || vk == VK_LEFT || (vk == VK_TAB && shift);
    let Some(now) = focus.filter(|i| all.contains(i)) else {
        return Some(if back || vk == VK_END { last } else { first });
    };
    let around = |list: &[usize]| {
        let at = list.iter().position(|&i| i == now).unwrap_or(0);
        list[(at + if back { list.len() - 1 } else { 1 }) % list.len()]
    };
    let top = |i: usize| items[i].rect.top;
    let middle = |i: usize| items[i].rect.left + items[i].rect.right;
    Some(match vk {
        VK_HOME => first,
        VK_END => last,
        VK_TAB => around(&all),
        VK_LEFT | VK_RIGHT => around(&all.iter().copied().filter(|&i| top(i) == top(now)).collect::<Vec<_>>()),
        _ => {
            // As linhas, de cima para baixo; na vizinha, a coluna mais próxima.
            let mut rows: Vec<i32> = all.iter().map(|&i| top(i)).collect();
            rows.sort_unstable();
            rows.dedup();
            let at = rows.iter().position(|&r| r == top(now)).unwrap_or(0);
            let row = rows[(at + if back { rows.len() - 1 } else { 1 }) % rows.len()];
            all.iter().copied().filter(|&i| top(i) == row).min_by_key(|&i| (middle(i) - middle(now)).abs()).unwrap_or(now)
        }
    })
}

/// O que o leitor de tela recebe de um item: nome e, se ele tem estado, se está marcado.
fn describe(m: &Model, part: &Part) -> (String, Option<bool>) {
    match part {
        Part::Tile { label, .. } => (label.to_string(), None),
        Part::Mascot(i) => (m.mascots.get(*i).map_or_else(String::new, |c| c.name.clone()), Some(*i == m.current)),
        Part::Glyph(glyph) => (tr(if *glyph == icon::ADD { "Novo mascote" } else { "Mais mascotes" }).to_string(), None),
        Part::Segment { label, selected } => (format!("{}: {label}", tr("Tamanho")), Some(*selected)),
        Part::Row { label, right, .. } => match right {
            Right::Switch(on) => (label.to_string(), Some(*on)),
            Right::Note(note) => (format!("{label}, {note}"), None),
            Right::Progress(done, goal) => (format!("{label}, {done}/{goal}"), None),
            Right::Nothing | Right::Chevron => (label.to_string(), None),
        },
        Part::Panel | Part::Header | Part::Stats | Part::Caption(_) | Part::Track | Part::Divider => (String::new(), None),
    }
}

/// Primeiro id dos controles; o resto é a posição do item.
const IDC_ITEM_FIRST: i32 = 100;

/// Um controle nativo, nunca desenhado (a janela em camadas só mostra o nosso
/// desenho), por cima de cada item com ação. É o que o leitor de tela enxerga e
/// pode acionar. Caixa de marcar sem "auto": o foco não a aciona sozinho.
unsafe fn add_controls(parent: HWND, m: &Model, items: &[Item]) -> Vec<(usize, HWND)> {
    let mut controls = Vec::new();
    for (i, item) in items.iter().enumerate().filter(|(_, it)| it.action.is_some()) {
        let (name, on) = describe(m, &item.part);
        let kind = if on.is_some() { BS_CHECKBOX } else { BS_PUSHBUTTON };
        let r = item.rect;
        let control = CreateWindowExW(
            0,
            w("BUTTON").as_ptr(),
            w(&name).as_ptr(),
            WS_CHILD | WS_VISIBLE | kind as u32,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            parent,
            (IDC_ITEM_FIRST + i as i32) as isize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if on == Some(true) {
            SendMessageW(control, BM_SETCHECK, 1, 0);
        }
        SetWindowSubclass(control, Some(item_proc), 1, 0);
        controls.push((i, control));
    }
    controls
}

/// O controle não trata mouse nem teclado: os dois continuam com o painel.
unsafe extern "system" fn item_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_KEYDOWN => {
            SendMessageW(GetParent(hwnd), msg, wp, lp);
            0
        }
        WM_KEYUP => 0,
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}

/// Manda a ação para o app e fecha o painel.
unsafe fn activate(hwnd: HWND, picked: Option<(HWND, Action)>) {
    if let Some((owner, action)) = picked {
        mailbox::post(owner, WM_FLYOUT_ACTION, action);
        DestroyWindow(hwnd);
    }
}

struct Fonts {
    title: HFONT,
    body: HFONT,
    small: HFONT,
    icon: HFONT,
    icon_big: HFONT,
}

impl Fonts {
    unsafe fn new(dpi: u32) -> Fonts {
        let s = |v: i32| v * dpi as i32 / 96;
        Fonts {
            title: ui_font(s(16), FW_SEMIBOLD),
            body: ui_font(s(13), FW_NORMAL),
            small: ui_font(s(12), FW_NORMAL),
            icon: theme::icon_font(s(15)),
            icon_big: theme::icon_font(s(20)),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.title, self.body, self.small, self.icon, self.icon_big] {
            unsafe { DeleteObject(font) };
        }
    }
}

struct Flyout {
    owner: HWND,
    model: Model,
    dpi: u32,
    items: Vec<Item>,
    hover: Option<usize>,
    /// Item escolhido pelo teclado.
    focus: Option<usize>,
    hovered_mascot: Option<usize>,
    canvas: Canvas,
    fonts: Fonts,
    alpha: u8,
}

thread_local! {
    static OPEN: Cell<HWND> = const { Cell::new(null_mut()) };
}

/// Abre o painel perto de `anchor` (o cursor). Se já estiver aberto, fecha.
pub unsafe fn open(owner: HWND, model: Model, anchor: POINT) {
    let existing = OPEN.with(Cell::get);
    if !existing.is_null() {
        DestroyWindow(existing);
        return;
    }
    let hinstance = GetModuleHandleW(null());
    let class = w("StayAloneFlyout");
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(proc),
        hInstance: hinstance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassExW(&wc);

    let dpi = crate::ui::dpi_at(anchor);
    let (items, height) = layout(&model, dpi);
    let width = (WIDTH + 2 * MARGIN) * dpi as i32 / 96;
    let work = system::bounds_at(anchor);
    let x = (anchor.x - width / 2).clamp(work.left as i32, (work.right as i32 - width).max(work.left as i32));
    let y = (anchor.y - height).clamp(work.top as i32, (work.floor as i32 - height).max(work.top as i32));
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
        class.as_ptr(),
        w("!StayAlone").as_ptr(),
        WS_POPUP,
        x,
        y,
        width,
        height,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    let flyout = Rc::new(RefCell::new(Flyout {
        owner,
        model,
        dpi,
        items,
        hover: None,
        focus: None,
        hovered_mascot: None,
        canvas: Canvas::new(width, height),
        fonts: Fonts::new(dpi),
        // Sem efeitos de animação no Windows, o painel aparece de uma vez.
        alpha: if win::animations_enabled() { 0 } else { 255 },
    }));
    win::set_window_state(hwnd, Rc::clone(&flyout));
    OPEN.with(|o| o.set(hwnd));
    {
        let mut f = flyout.borrow_mut();
        f.paint();
        let alpha = f.alpha;
        f.canvas.present_faded(hwnd, Some((x, y)), alpha);
    }
    {
        let f = flyout.borrow();
        add_controls(hwnd, &f.model, &f.items);
    }
    ShowWindow(hwnd, SW_SHOW);
    SetForegroundWindow(hwnd);
    if flyout.borrow().alpha < 255 {
        SetTimer(hwnd, FADE_TIMER, 15, None); // aparece em ~75 ms
    }
}

unsafe fn flyout_rc(hwnd: HWND) -> Option<Rc<RefCell<Flyout>>> {
    win::window_state::<Flyout>(hwnd)
}

impl Flyout {
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.items.iter().position(|it| {
            it.action.is_some() && x >= it.rect.left && x < it.rect.right && y >= it.rect.top && y < it.rect.bottom
        })
    }

    unsafe fn paint(&mut self) {
        self.canvas.pixels().fill(0);
        self.hovered_mascot = self.focus.or(self.hover).and_then(|i| match self.items[i].part {
            Part::Mascot(m) => Some(m),
            _ => None,
        });
        let items = std::mem::take(&mut self.items);
        for (i, item) in items.iter().enumerate() {
            self.paint_item(item, self.hover == Some(i) || self.focus == Some(i));
        }
        if let Some(item) = self.focus.and_then(|i| items.get(i)) {
            self.paint_focus(item.rect);
        }
        self.items = items;
    }

    /// Anel de dois tons: cor do texto por fora (contrasta com o fundo) e do
    /// cartão por dentro (contrasta com um item que já é laranja).
    fn paint_focus(&mut self, r: RECT) {
        let s = |v: i32| v * self.dpi as i32 / 96;
        let area = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        self.canvas.ring(area, s(8), s(2), argb(theme::text()));
        let inner = (area.0 + s(2), area.1 + s(2), area.2 - 2 * s(2), area.3 - 2 * s(2));
        self.canvas.ring(inner, s(6), s(2), argb(theme::card()));
    }

    unsafe fn paint_item(&mut self, item: &Item, hover: bool) {
        let r = item.rect;
        let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
        let dpi = self.dpi as i32;
        let s = |v: i32| v * dpi / 96;
        let center = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
        let left = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        let f = &self.fonts;
        let (title, body, small, icon_font, icon_big) = (f.title, f.body, f.small, f.icon, f.icon_big);
        let c = &mut self.canvas;
        match &item.part {
            Part::Panel => {
                c.shadow((x, y + s(3), w, h), s(RADIUS), s(MARGIN) - s(2), 0.28);
                c.card((x, y, w, h), s(RADIUS), argb(theme::card()), argb(theme::border()));
            }
            Part::Header => {
                c.round_rect(x, y, s(48), s(48), s(10), argb(theme::accent_soft()));
                let off = (s(48) - s(32)) / 2;
                c.sprite_fit(x + off, y + off, s(32), &self.model.pixels);
                let tx = x + s(60);
                c.text(title, &self.model.name, rect(tx, y + s(2), w - s(60), s(24)), theme::text(), left);
                // Um coração por vez: a fonte de ícones não tem o caractere de espaço.
                for i in 0..5 {
                    let (glyph, ink) =
                        if i < self.model.hearts { (icon::HEART_FULL, theme::heart()) } else { (icon::HEART_EMPTY, theme::disabled()) };
                    let hx = tx + i as i32 * s(19);
                    c.text(icon_font, &glyph.to_string(), rect(hx, y + s(28), s(18), s(18)), ink, left);
                }
            }
            Part::Stats => c.text(small, &self.model.stats, r, theme::muted(), left),
            Part::Tile { glyph, label, active } => {
                let bg = match (active, hover) {
                    (true, false) => theme::accent(),
                    (true, true) => theme::accent_dark(),
                    (false, true) => theme::hover(),
                    (false, false) => theme::soft(),
                };
                c.round_rect(x, y, w, h, s(10), argb(bg));
                let (ink, accent) = if *active { (theme::on_accent(), theme::on_accent()) } else { (theme::text(), theme::accent()) };
                c.text(icon_big, &glyph.to_string(), rect(x, y + s(8), w, s(26)), accent, center);
                c.text(small, label, rect(x + s(2), y + s(38), w - s(4), s(18)), ink, center);
            }
            Part::Caption(text) => {
                // Passando o mouse num mascote, a legenda mostra o nome dele.
                let name = self.hovered_mascot.and_then(|i| self.model.mascots.get(i)).filter(|_| *text == tr("Mascote"));
                let caption = name.map_or(text.to_string(), |m| format!("{} · {}", tr("Mascote"), m.name));
                c.text(small, &caption, r, theme::muted(), left)
            }
            Part::Mascot(i) => {
                let current = *i == self.model.current;
                let bg = if hover { theme::hover() } else { theme::soft() };
                if current {
                    c.round_rect(x, y, w, h, s(10), argb(theme::accent()));
                    c.round_rect(x + s(2), y + s(2), w - s(4), h - s(4), s(8), argb(theme::accent_soft()));
                } else {
                    c.round_rect(x, y, w, h, s(10), argb(bg));
                }
                if let Some(choice) = self.model.mascots.get(*i) {
                    c.sprite_fit(x + (w - s(32)) / 2, y + (h - s(32)) / 2, s(32), &choice.pixels);
                }
            }
            Part::Glyph(glyph) => {
                c.round_rect(x, y, w, h, s(10), argb(if hover { theme::hover() } else { theme::soft() }));
                c.text(icon_font, &glyph.to_string(), r, theme::muted(), center);
            }
            Part::Track => c.round_rect(x, y, w, h, s(8), argb(theme::soft())),
            Part::Segment { label, selected } => {
                if *selected {
                    c.card((x, y, w, h), s(6), argb(theme::card()), argb(theme::border()));
                } else if hover {
                    c.round_rect(x, y, w, h, s(6), argb(theme::hover()));
                }
                let ink = if *selected { theme::accent() } else { theme::muted() };
                c.text(if *selected { title } else { body }, label, r, ink, center);
            }
            Part::Divider => c.fill(x, y, w, h.max(1), argb(theme::border())),
            Part::Row { glyph, label, right, danger } => {
                if hover {
                    c.round_rect(x, y, w, h, s(8), argb(if *danger { theme::danger_soft() } else { theme::soft() }));
                }
                let ink = if *danger { theme::danger() } else { theme::text() };
                let icon_ink = if *danger { theme::danger() } else { theme::muted() };
                c.text(icon_font, &glyph.to_string(), rect(x + s(6), y, s(24), h), icon_ink, center);
                c.text(body, label, rect(x + s(38), y, w - s(100), h), ink, left);
                let right_edge = x + w - s(8);
                match right {
                    Right::Nothing => {}
                    Right::Chevron => {
                        c.text(icon_font, &icon::CHEVRON.to_string(), rect(right_edge - s(16), y, s(16), h), theme::muted(), center)
                    }
                    Right::Note(note) => {
                        let flags = DT_RIGHT | DT_VCENTER | DT_SINGLELINE;
                        c.text(small, note, rect(right_edge - s(120), y, s(100), h), theme::muted(), flags);
                        c.text(icon_font, &icon::CHEVRON.to_string(), rect(right_edge - s(16), y, s(16), h), theme::muted(), center);
                    }
                    Right::Progress(done, goal) => {
                        let flags = DT_RIGHT | DT_VCENTER | DT_SINGLELINE;
                        let text_w = s(40);
                        c.text(small, &format!("{done}/{goal}"), rect(right_edge - text_w, y, text_w, h), theme::muted(), flags);
                        let (bw, bh) = (s(56), s(6));
                        let (bx, by) = (right_edge - text_w - s(6) - bw, y + (h - bh) / 2);
                        c.round_rect(bx, by, bw, bh, bh / 2, argb(theme::meter_track()));
                        let filled = (bw as u64 * (*done).min(*goal) as u64 / (*goal).max(1) as u64) as i32;
                        if filled > 0 {
                            c.round_rect(bx, by, filled.max(bh), bh, bh / 2, argb(theme::accent()));
                        }
                    }
                    Right::Switch(on) => {
                        let (sw, sh) = (s(36), s(20));
                        let (sx, sy) = (right_edge - sw, y + (h - sh) / 2);
                        c.round_rect(sx, sy, sw, sh, sh / 2, argb(if *on { theme::accent() } else { theme::switch_off() }));
                        let knob = sh - s(6);
                        let kx = if *on { sx + sw - knob - s(3) } else { sx + s(3) };
                        c.round_rect(kx, sy + s(3), knob, knob, knob / 2, argb(if *on { theme::on_accent() } else { theme::knob() }));
                    }
                }
            }
        }
    }

    unsafe fn redraw(&mut self, hwnd: HWND) {
        self.paint();
        self.canvas.present_faded(hwnd, None, self.alpha);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCDESTROY => {
            win::take_window_state::<Flyout>(hwnd);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_DESTROY => {
            OPEN.with(|o| o.set(null_mut()));
            return 0;
        }
        WM_KEYDOWN if wp as u16 == VK_ESCAPE => {
            DestroyWindow(hwnd);
            return 0;
        }
        WM_KEYDOWN => {
            let Some(rc) = flyout_rc(hwnd) else { return 0 };
            let mut picked = None;
            let mut focus_item = None;
            if let Ok(mut f) = rc.try_borrow_mut() {
                let vk = wp as u16;
                if vk == VK_RETURN || vk == VK_SPACE {
                    picked = f.focus.and_then(|i| f.items[i].action).map(|action| (f.owner, action));
                } else {
                    let next = step(&f.items, f.focus, vk, GetKeyState(VK_SHIFT as i32) < 0);
                    if next != f.focus {
                        (f.focus, f.hover) = (next, None);
                        focus_item = next;
                        f.redraw(hwnd);
                    }
                }
            }
            // O foco do sistema acompanha o anel: é o que o leitor de tela anuncia.
            if let Some(i) = focus_item {
                SetFocus(GetDlgItem(hwnd, IDC_ITEM_FIRST + i as i32));
            }
            activate(hwnd, picked);
            return 0;
        }
        // Acionado pelo leitor de tela.
        WM_COMMAND if (wp >> 16) as u32 == BN_CLICKED => {
            let i = ((wp & 0xFFFF) as i32 - IDC_ITEM_FIRST) as usize;
            let picked = flyout_rc(hwnd)
                .and_then(|rc| rc.try_borrow().ok().and_then(|f| f.items.get(i).and_then(|it| it.action).map(|a| (f.owner, a))));
            activate(hwnd, picked);
            return 0;
        }
        // Clicou fora: fecha, como um menu.
        WM_ACTIVATE if (wp & 0xFFFF) as u32 == WA_INACTIVE => {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
            return 0;
        }
        _ => {}
    }
    let Some(rc) = flyout_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
    match msg {
        WM_TIMER if wp == FADE_TIMER => {
            let done = if let Ok(mut f) = rc.try_borrow_mut() {
                f.alpha = f.alpha.saturating_add(51);
                f.canvas.present_faded(hwnd, None, f.alpha);
                f.alpha == 255
            } else {
                false
            };
            if done {
                KillTimer(hwnd, FADE_TIMER);
            }
            0
        }
        WM_MOUSEMOVE => {
            let changed = if let Ok(mut f) = rc.try_borrow_mut() {
                let hover = f.hit((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                if hover != f.hover {
                    // Passou o mouse: ele assume o realce.
                    (f.hover, f.focus) = (hover, None);
                    f.redraw(hwnd);
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                TrackMouseEvent(&mut track);
            }
            0
        }
        WM_MOUSELEAVE => {
            if let Ok(mut f) = rc.try_borrow_mut() {
                if f.hover.take().is_some() {
                    f.redraw(hwnd);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let picked = rc.try_borrow().ok().and_then(|f| {
                let hit = f.hit((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
                hit.and_then(|i| f.items[i].action).map(|action| (f.owner, action))
            });
            activate(hwnd, picked);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(mascots: usize) -> Model {
        Model {
            name: "Jujubs".into(),
            pixels: vec![0; 256],
            hearts: 3,
            stats: String::new(),
            mascots: (0..mascots).map(|i| Choice { name: format!("m{i}"), pixels: vec![0; 256] }).collect(),
            current: 0,
            sizes: ["Mini", "P", "M", "G"],
            size: 2,
            ball_out: false,
            pomodoro: false,
            silenced: false,
            hidden: false,
            reminders_on: 2,
            water: 0,
            water_goal: 8,
        }
    }

    fn actions(m: &Model) -> Vec<Action> {
        layout(m, 96).0.into_iter().filter_map(|i| i.action).collect()
    }

    #[test]
    fn clickable_areas_never_overlap_and_fit_the_panel() {
        for dpi in [96, 144, 192] {
            let (items, height) = layout(&model(4), dpi);
            let panel = items[0].rect;
            let clickable: Vec<&Item> = items.iter().filter(|i| i.action.is_some()).collect();
            for (n, a) in clickable.iter().enumerate() {
                assert!(a.rect.left >= panel.left && a.rect.right <= panel.right && a.rect.bottom <= height, "{:?}", a.part);
                for b in &clickable[n + 1..] {
                    let overlap = a.rect.left < b.rect.right && b.rect.left < a.rect.right && a.rect.top < b.rect.bottom && b.rect.top < a.rect.bottom;
                    assert!(!overlap, "{:?} e {:?} se sobrepõem", a.part, b.part);
                }
            }
        }
    }

    #[test]
    fn mascot_slots_adapt_to_how_many_there_are() {
        assert!(actions(&model(4)).contains(&Action::NewMascot));
        let five = actions(&model(5));
        assert!(!five.contains(&Action::NewMascot) && five.contains(&Action::Mascot(4)));
        let many = actions(&model(9));
        assert!(many.contains(&Action::MoreMascots) && !many.contains(&Action::Mascot(4)));
    }

    fn find(items: &[Item], action: Action) -> usize {
        items.iter().position(|i| i.action == Some(action)).unwrap()
    }

    fn press(items: &[Item], from: Action, vk: u16) -> Action {
        let to = step(items, Some(find(items, from)), vk, false).unwrap();
        items[to].action.unwrap()
    }

    #[test]
    fn the_first_key_enters_the_panel() {
        let items = layout(&model(4), 96).0;
        for vk in [VK_DOWN, VK_TAB, VK_RIGHT, VK_HOME] {
            assert_eq!(step(&items, None, vk, false), Some(find(&items, Action::Feed)), "{vk}");
        }
        for (vk, shift) in [(VK_UP, false), (VK_TAB, true), (VK_END, false)] {
            assert_eq!(step(&items, None, vk, shift), Some(find(&items, Action::Quit)), "{vk}");
        }
        assert_eq!(step(&items, None, 0x41, false), None, "outra tecla não faz nada");
    }

    #[test]
    fn tab_visits_every_action_once_and_wraps() {
        for mascots in [1, 5, 9] {
            let items = layout(&model(mascots), 96).0;
            let count = items.iter().filter(|i| i.action.is_some()).count();
            for shift in [false, true] {
                let mut seen = Vec::new();
                let mut focus = None;
                for _ in 0..count {
                    focus = step(&items, focus, VK_TAB, shift);
                    let i = focus.unwrap();
                    assert!(items[i].action.is_some() && !seen.contains(&i), "{mascots} {shift}: {:?}", items[i].part);
                    seen.push(i);
                }
                assert_eq!(step(&items, focus, VK_TAB, shift), Some(seen[0]));
            }
        }
    }

    #[test]
    fn arrows_move_by_row_and_column() {
        let items = layout(&model(4), 96).0;
        assert_eq!(press(&items, Action::Feed, VK_RIGHT), Action::Ball);
        assert_eq!(press(&items, Action::Feed, VK_LEFT), Action::Pomodoro);
        assert_eq!(press(&items, Action::Feed, VK_DOWN), Action::Mascot(0));
        assert_eq!(press(&items, Action::Water, VK_DOWN), Action::Silence);
        assert_eq!(press(&items, Action::Water, VK_RIGHT), Action::Water);
        assert_eq!(press(&items, Action::Quit, VK_DOWN), Action::Ball);
        assert_eq!(press(&items, Action::Feed, VK_UP), Action::Quit);
        assert_eq!(press(&items, Action::Quit, VK_HOME), Action::Feed);
    }

    /// Todo item alcançável mostra um foco com contraste, nos dois temas.
    #[test]
    fn keyboard_focus_is_visible_on_every_action() {
        let _theme = theme::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut failures = Vec::new();
        for dark in [false, true] {
            theme::set_dark(dark);
            let mut m = model(4);
            m.ball_out = true;
            let (items, height) = layout(&m, 96);
            let mut f = Flyout {
                owner: null_mut(),
                model: m,
                dpi: 96,
                items,
                hover: None,
                focus: None,
                hovered_mascot: None,
                canvas: unsafe { Canvas::new(WIDTH + 2 * MARGIN, height) },
                fonts: unsafe { Fonts::new(96) },
                alpha: 255,
            };
            unsafe { f.paint() };
            let plain = f.canvas.pixels().to_vec();
            for i in 0..f.items.len() {
                if f.items[i].action.is_none() {
                    continue;
                }
                f.focus = Some(i);
                unsafe { f.paint() };
                let strong = f.canvas.pixels().iter().zip(&plain)
                    .filter(|(a, b)| theme::contrast(**a & 0xFF_FFFF, **b & 0xFF_FFFF) >= 3.0)
                    .count();
                if strong < 60 {
                    failures.push(format!("{:?} (escuro={dark}): {strong}", f.items[i].part));
                }
            }
        }
        theme::set_dark(false);
        assert!(failures.is_empty(), "{}", failures.join("; "));
    }

    fn described(m: &Model, action: Action) -> (String, Option<bool>) {
        let items = layout(m, 96).0;
        describe(m, &items[find(&items, action)].part)
    }

    #[test]
    fn every_action_has_its_own_name() {
        for mascots in [1, 5, 9] {
            let m = model(mascots);
            let names: Vec<String> =
                layout(&m, 96).0.iter().filter(|i| i.action.is_some()).map(|i| describe(&m, &i.part).0).collect();
            for (n, name) in names.iter().enumerate() {
                assert!(!name.is_empty() && !names[n + 1..].contains(name), "{mascots}: {names:?}");
            }
        }
    }

    #[test]
    fn names_carry_what_the_drawing_shows() {
        let mut m = model(4);
        m.silenced = true;
        assert_eq!(described(&m, Action::Mascot(0)), ("m0".into(), Some(true)));
        assert_eq!(described(&m, Action::Mascot(1)).1, Some(false));
        assert_eq!(described(&m, Action::Size(2)).1, Some(true));
        assert!(described(&m, Action::Size(2)).0.ends_with(": M"));
        assert_eq!(described(&m, Action::Silence).1, Some(true));
        assert_eq!(described(&m, Action::Hide).1, Some(false));
        assert!(described(&m, Action::Water).0.ends_with("0/8"));
        assert!(described(&m, Action::Reminders).0.contains('2'));
        assert_eq!(described(&m, Action::Feed).1, None);
    }

    #[test]
    fn each_action_gets_a_named_native_control() {
        unsafe {
            let m = model(4);
            let items = layout(&m, 96).0;
            let parent = CreateWindowExW(0, w("STATIC").as_ptr(), w("").as_ptr(), WS_POPUP, 0, 0, 400, 900, null_mut(), null_mut(), null_mut(), null());
            let controls = add_controls(parent, &m, &items);
            let got: Vec<(usize, String, bool)> =
                controls.iter().map(|&(i, c)| (i, win::text_of(c), SendMessageW(c, BM_GETCHECK, 0, 0) == 1)).collect();
            DestroyWindow(parent);
            let want: Vec<(usize, String, bool)> = (0..items.len())
                .filter(|&i| items[i].action.is_some())
                .map(|i| {
                    let (name, on) = describe(&m, &items[i].part);
                    (i, name, on == Some(true))
                })
                .collect();
            assert!(!want.is_empty());
            assert_eq!(got, want);
        }
    }

    #[test]
    fn every_quick_action_is_there() {
        let all = actions(&model(4));
        for action in [Action::Feed, Action::Ball, Action::Chat, Action::Pomodoro, Action::Silence, Action::Quit] {
            assert!(all.contains(&action), "{action:?}");
        }
    }
}
