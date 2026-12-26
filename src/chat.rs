//! Conversa com o mascote: uma caixinha de texto acima dele e o que vai para o
//! plugin de conversa (veja `plugins`), que responde em outro processo.
//!
//! O plugin recebe no stdin
//!   {"system": "...", "messages": [{"role": "user"|"assistant", "content": "..."}]}
//! e responde o texto no stdout (erro: mensagem no stderr e código != 0).

use std::sync::atomic::{AtomicBool, Ordering};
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
        Controls::{EM_LIMITTEXT, EM_SETCUEBANNER, EM_SETSEL, WM_MOUSELEAVE},
        Input::KeyboardAndMouse::{SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_RETURN},
        WindowsAndMessaging::*,
    },
};

use crate::{
    ai::json::quote,
    lang,
    gfx::Canvas,
    mailbox,
    theme::{self, argb, icon},
    win::{self, clean_line, text_of, ui_font, w},
};

/// Texto digitado na caixinha (`String` no `mailbox`), enviado ao app.
pub const WM_CHAT_SEND: u32 = WM_APP + 6;
/// Resposta do plugin de conversa (`child::Reply` no `mailbox`).
pub const WM_CHAT_REPLY: u32 = WM_APP + 7;

/// Quantas mensagens anteriores vão junto (a "memória" da conversa).
pub const HISTORY: usize = 12;
/// Respostas maiores que isso são cortadas: o balão é pequeno.
const MAX_REPLY: usize = 350;

const WIDTH: i32 = 340;
const HEIGHT: i32 = 48;

thread_local! {
    /// (janela, campo de texto) da caixinha aberta.
    static INPUT: Cell<(HWND, HWND)> = const { Cell::new((null_mut(), null_mut())) };
    /// O que foi digitado e não enviado quando a caixinha fechou (só na memória).
    static DRAFT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Um trecho da conversa: (é você?, texto).
pub type Turn = (bool, String);

pub fn system_prompt(name: &str, about: &str, female: bool) -> String {
    if lang::is_english() {
        return format!(
            "You are {name}, {about}. You live on the user's desktop as a virtual mascot and keep \
             them company during the day. Always answer in English, in at most two short sentences \
             (about 200 characters), with warmth, good humor and {name}'s personality. Don't use \
             emojis, markdown or lists: your words show up in a tiny speech bubble."
        );
    }
    let gender = if female { " Fale de si mesma sempre no feminino." } else { "" };
    format!(
        "Você é {name}, {about}. Você vive na área de trabalho do usuário como mascote \
         virtual e faz companhia durante o dia.{gender} Responda sempre em português do \
         Brasil, com acentuação correta, em no máximo duas frases curtas (até uns 200 caracteres), com carinho, bom \
         humor e o jeitinho de {name}. Não use emojis, markdown nem listas: sua fala aparece \
         num balãozinho pequeno."
    )
}

/// Pedido para a IA desenhar um mascote novo no formato do mascot.txt.
pub const DRAW_PROMPT: &str = "Você é um artista de pixel art. Desenhe um mascote fofo de 16x16 \
pixels, de frente e olhando um pouquinho para a direita, que vai ficar em pé em cima da barra \
de tarefas, a partir da descrição do usuário.
Responda SOMENTE neste formato, sem explicações e sem blocos de código:
name <nome curto do mascote>
article <o se for ele, a se for ela>
about <quem ele é em poucas palavras, ex.: um polvo roxo curioso>
color <letra> <RRGGBB>
(de 4 a 10 linhas color; use a letra k para o contorno escuro e a letra e para os olhos)
frame idle
<16 linhas com exatamente 16 caracteres cada: '.' é transparente, as letras são as cores>
Regras: contorno escuro em volta do corpo; os pés encostam na última linha; o personagem \
ocupa a maior parte da grade; olhos de 2 pixels de altura com a letra e; nada de texto na \
grade.";

/// O pedido de desenho, com o nome e a descrição no idioma atual.
pub fn draw_prompt() -> String {
    let language = if lang::is_english() { "\nWrite the name and the about line in English." } else { "" };
    format!("{DRAW_PROMPT}{language}")
}

/// Monta o JSON que o plugin recebe (`max_tokens` opcional pede mais espaço na resposta).
pub fn payload(system: &str, history: &[Turn], max_tokens: Option<u32>) -> String {
    let messages: Vec<String> = history
        .iter()
        .map(|(user, text)| {
            let role = if *user { "user" } else { "assistant" };
            format!("{{\"role\":\"{role}\",\"content\":{}}}", quote(text))
        })
        .collect();
    let extra = max_tokens.map_or(String::new(), |n| format!(",\"max_tokens\":{n}"));
    format!("{{\"system\":{},\"messages\":[{}]{extra}}}", quote(system), messages.join(","))
}

/// Corta a resposta num tamanho que cabe no balão (e tira caracteres de controle).
pub fn shorten(text: &str) -> String {
    let text = clean_line(text, usize::MAX);
    if text.chars().count() <= MAX_REPLY {
        return text;
    }
    let cut: String = text.chars().take(MAX_REPLY).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head).to_string();
    cut + "…"
}

// --- caixinha de texto --------------------------------------------------------
//
// Uma janela comum (campos de texto não aparecem em janelas em camadas), pintada
// no visual do painel: cantos arredondados e sombra do Windows, ícone de conversa
// à esquerda, campo sem borda e um botão redondo de enviar.

/// Id do campo de texto (para as notificações de mudança).
const IDC_EDIT: i32 = 1;

struct Input {
    owner: HWND,
    edit: HWND,
    dpi: u32,
    font: HFONT,
    icons: HFONT,
    /// Fundo do campo de texto (a cor do cartão).
    brush: HBRUSH,
    /// Mouse em cima do botão de enviar.
    hover: bool,
}

impl Drop for Input {
    fn drop(&mut self) {
        unsafe {
            for object in [self.font, self.icons, self.brush] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }
        }
    }
}

/// Botão de enviar, no canto direito.
fn send_rect_in(client: RECT, dpi: u32) -> RECT {
    let s = |v: i32| v * dpi as i32 / 96;
    let size = s(32);
    let (x, y) = (client.right - s(8) - size, (client.bottom - size) / 2);
    RECT { left: x, top: y, right: x + size, bottom: y + size }
}

unsafe fn input_rc(window: HWND) -> Option<Rc<RefCell<Input>>> {
    win::window_state(window)
}

fn submit_targets(rc: &Rc<RefCell<Input>>) -> Option<(HWND, HWND)> {
    rc.try_borrow().ok().map(|i| (i.edit, i.owner))
}

fn run_submit_with<F: FnOnce(HWND, HWND)>(rc: &Rc<RefCell<Input>>, send: F) -> bool {
    let Some((edit, owner)) = submit_targets(rc) else { return false };
    send(edit, owner);
    true
}

fn set_hover_state(rc: &Rc<RefCell<Input>>, hover: bool) -> Option<u32> {
    let mut input = rc.try_borrow_mut().ok()?;
    if input.hover != hover {
        input.hover = hover;
        Some(input.dpi)
    } else {
        None
    }
}

/// Retângulo da caixinha aberta (para o balão aparecer acima dela).
pub fn input_rect() -> Option<RECT> {
    let (window, _) = INPUT.with(Cell::get);
    if window.is_null() {
        return None;
    }
    let mut r: RECT = unsafe { zeroed() };
    unsafe { GetWindowRect(window, &mut r) };
    Some(r)
}

/// Abre a caixinha centralizada em `center_x`, com a base em `bottom`.
pub unsafe fn open(owner: HWND, placeholder: &str, center_x: i32, bottom: i32, work: RECT, dpi: u32) {
    let (existing, edit) = INPUT.with(Cell::get);
    if !existing.is_null() {
        SetForegroundWindow(existing);
        SetFocus(edit);
        return;
    }
    let s = |v: i32| v * dpi as i32 / 96;
    let hinstance = GetModuleHandleW(null());
    let class = w("StayAloneChatInput");
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_DROPSHADOW,
        lpfnWndProc: Some(proc),
        hInstance: hinstance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassExW(&wc);

    let (width, height) = (s(WIDTH), s(HEIGHT));
    let x = (center_x - width / 2).clamp(work.left, (work.right - width).max(work.left));
    let y = (bottom - height).max(work.top);
    let window = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        class.as_ptr(),
        w(lang::tr("Conversar")).as_ptr(),
        WS_POPUP | WS_CLIPCHILDREN,
        x,
        y,
        width,
        height,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    );
    if window.is_null() {
        return;
    }
    win::round_corners(window, theme::border());
    // Campo sem borda entre o ícone (à esquerda) e o botão de enviar (à direita).
    let font = ui_font(s(15), FW_NORMAL);
    let edit_h = s(22);
    let edit = CreateWindowExW(
        0,
        w("EDIT").as_ptr(),
        null(),
        WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
        s(52),
        (height - edit_h) / 2,
        width - s(52) - s(50),
        edit_h,
        window,
        IDC_EDIT as isize as HMENU,
        hinstance,
        null(),
    );
    SendMessageW(edit, WM_SETFONT, font as WPARAM, 1);
    crate::ui::theme_control(edit, "EDIT");
    SendMessageW(edit, EM_SETCUEBANNER, 1, w(placeholder).as_ptr() as LPARAM);
    SendMessageW(edit, EM_LIMITTEXT, 500, 0);
    restore_draft(edit);
    let input = Rc::new(RefCell::new(Input {
        owner,
        edit,
        dpi,
        font,
        icons: theme::icon_font(s(16)),
        brush: CreateSolidBrush(theme::colorref(theme::card())),
        hover: false,
    }));
    win::set_window_state(window, input);
    INPUT.with(|i| i.set((window, edit)));
    ShowWindow(window, SW_SHOW);
    SetForegroundWindow(window);
    SetFocus(edit);
}

/// Devolve ao campo o que ficou sem enviar, com o cursor no fim.
unsafe fn restore_draft(edit: HWND) {
    DRAFT.with_borrow(|draft| {
        if !draft.is_empty() {
            SetWindowTextW(edit, w(draft).as_ptr());
            let end = draft.encode_utf16().count();
            SendMessageW(edit, EM_SETSEL, end, end as LPARAM);
        }
    });
}

/// Há uma resposta a caminho?
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn set_busy(busy: bool) {
    BUSY.store(busy, Ordering::SeqCst);
}

/// (o que mandar ao app, limpar a caixa?). Ocupado: o texto fica na caixa e o
/// app só recebe um toque vazio, para avisar que ainda está pensando.
pub fn outgoing(typed: String, busy: bool) -> Option<(String, bool)> {
    if typed.is_empty() {
        None
    } else if busy {
        Some((String::new(), false))
    } else {
        Some((typed, true))
    }
}

/// Manda o que foi digitado para o app e limpa o campo.
unsafe fn submit(window: HWND) {
    let Some(rc) = input_rc(window) else { return };
    run_submit_with(&rc, |edit, owner| {
        if let Some((message, clear)) = outgoing(text_of(edit), BUSY.load(Ordering::SeqCst)) {
            if clear {
                SetWindowTextW(edit, w("").as_ptr());
            }
            mailbox::post(owner, WM_CHAT_SEND, message);
        }
    });
}

/// Enter envia, Esc fecha. Chamado no laço de mensagens antes de despachar.
pub fn pre_translate(msg: &MSG) -> bool {
    let (window, edit) = INPUT.with(Cell::get);
    if window.is_null() || msg.hwnd != edit || msg.message != WM_KEYDOWN {
        return false;
    }
    unsafe {
        match msg.wParam as u16 {
            VK_RETURN => {
                submit(window);
                true
            }
            VK_ESCAPE => {
                // Esc é desistir: fecha sem guardar.
                SetWindowTextW(edit, w("").as_ptr());
                DestroyWindow(window);
                true
            }
            _ => false,
        }
    }
}

unsafe fn paint(window: HWND) {
    let Some(rc) = input_rc(window) else { return };
    let Ok((dpi, edit, icons, hover)) = rc.try_borrow().map(|i| (i.dpi, i.edit, i.icons, i.hover)) else { return };
    let s = |v: i32| v * dpi as i32 / 96;
    let mut ps: PAINTSTRUCT = zeroed();
    let dc = BeginPaint(window, &mut ps);
    let mut client: RECT = zeroed();
    GetClientRect(window, &mut client);
    let mut c = Canvas::new(client.right.max(1), client.bottom.max(1));
    c.fill(0, 0, c.width, c.height, argb(theme::card()));
    let center = DT_CENTER | DT_VCENTER | DT_SINGLELINE;

    // Ícone de conversa num círculo suave.
    let bubble = s(30);
    let (bx, by) = (s(12), (client.bottom - bubble) / 2);
    c.round_rect(bx, by, bubble, bubble, bubble / 2, argb(theme::accent_soft()));
    let icon_rect = RECT { left: bx, top: by, right: bx + bubble, bottom: by + bubble };
    c.text(icons, &icon::CHAT.to_string(), icon_rect, theme::accent(), center);

    // Botão de enviar: laranja quando há texto, apagado quando o campo está vazio.
    let send = send_rect_in(client, dpi);
    let size = send.right - send.left;
    let empty = GetWindowTextLengthW(edit) == 0;
    let (fill, ink) = match (empty, hover) {
        (true, _) => (theme::soft(), theme::disabled()),
        (false, true) => (theme::accent_dark(), theme::on_accent()),
        (false, false) => (theme::accent(), theme::on_accent()),
    };
    c.round_rect(send.left, send.top, size, size, size / 2, argb(fill));
    c.text(icons, &icon::SEND.to_string(), send, ink, center);

    c.blit(dc, 0, 0);
    EndPaint(window, &ps);
    drop(rc);
}

unsafe fn over_send(window: HWND, lp: LPARAM) -> bool {
    let Some(dpi) = input_rc(window).and_then(|rc| rc.try_borrow().ok().map(|i| i.dpi)) else { return false };
    let mut client: RECT = zeroed();
    GetClientRect(window, &mut client);
    let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
    let r = send_rect_in(client, dpi);
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe fn set_hover(window: HWND, hover: bool) {
    let Some(rc) = input_rc(window) else { return };
    if let Some(dpi) = set_hover_state(&rc, hover) {
        let mut client: RECT = zeroed();
        GetClientRect(window, &mut client);
        let r = send_rect_in(client, dpi);
        InvalidateRect(window, &r, 0);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        // O campo com o fundo do cartão.
        WM_CTLCOLOREDIT => {
            let Some(brush) = input_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|i| i.brush)) else {
                return DefWindowProcW(hwnd, msg, wp, lp);
            };
            SetBkColor(wp as HDC, theme::colorref(theme::card()));
            SetTextColor(wp as HDC, theme::colorref(theme::text()));
            brush as LRESULT
        }
        // Digitou ou apagou: o botão de enviar acende ou apaga.
        WM_COMMAND if (wp & 0xFFFF) as i32 == IDC_EDIT && ((wp >> 16) & 0xFFFF) as u32 == EN_CHANGE => {
            if let Some(dpi) = input_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|i| i.dpi)) {
                let mut client: RECT = zeroed();
                GetClientRect(hwnd, &mut client);
                let r = send_rect_in(client, dpi);
                InvalidateRect(hwnd, &r, 0);
            }
            0
        }
        WM_MOUSEMOVE => {
            set_hover(hwnd, over_send(hwnd, lp));
            let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            TrackMouseEvent(&mut track);
            0
        }
        WM_MOUSELEAVE => {
            set_hover(hwnd, false);
            0
        }
        WM_SETCURSOR if input_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|i| i.hover)).unwrap_or(false) => {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            1
        }
        WM_LBUTTONUP => {
            if over_send(hwnd, lp) {
                submit(hwnd);
            }
            if let Some(edit) = input_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|i| i.edit)) {
                SetFocus(edit);
            }
            0
        }
        // Clicou fora: some.
        WM_ACTIVATE if (wp & 0xFFFF) as u32 == WA_INACTIVE => {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
            0
        }
        WM_DESTROY => {
            // O campo ainda existe aqui: guarda o que não foi enviado.
            if let Some(edit) = input_rc(hwnd).and_then(|rc| rc.try_borrow().ok().map(|i| i.edit)) {
                DRAFT.set(text_of(edit));
            }
            INPUT.with(|i| i.set((null_mut(), null_mut())));
            0
        }
        WM_NCDESTROY => {
            win::take_window_state::<Input>(hwnd);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_escapes_text() {
        let p = payload("Seja o \"Lance\"", &[(true, "oi\nde novo".into()), (false, "au!".into())], None);
        assert_eq!(
            p,
            r#"{"system":"Seja o \"Lance\"","messages":[{"role":"user","content":"oi\nde novo"},{"role":"assistant","content":"au!"}]}"#
        );
    }

    #[test]
    fn long_replies_are_cut_at_a_word() {
        let long = "palavra ".repeat(100);
        let cut = shorten(&long);
        assert!(cut.ends_with('…'));
        assert!(cut.chars().count() <= MAX_REPLY + 1);
        assert!(!cut.contains("  "));
        assert_eq!(shorten("  curta\n  "), "curta");
    }

    fn blank_input() -> Input {
        Input {
            owner: null_mut(),
            edit: null_mut(),
            dpi: 96,
            font: null_mut(),
            icons: null_mut(),
            brush: null_mut(),
            hover: false,
        }
    }

    #[test]
    fn input_state_rejects_mutable_aliasing_and_allows_reentrant_submit() {
        let rc = Rc::new(RefCell::new(blank_input()));
        let guard = rc.try_borrow_mut().expect("primeiro borrow");
        assert!(rc.try_borrow_mut().is_err(), "alias mutável deve ser recusado");
        assert_eq!(set_hover_state(&rc, true), None);
        assert_eq!(submit_targets(&rc), None);
        drop(guard);

        let mut reentered = false;
        let ran = run_submit_with(&rc, |_, _| {
            assert_eq!(rc.try_borrow().expect("EN_CHANGE reentrante").dpi, 96);
            assert_eq!(set_hover_state(&rc, true), Some(96));
            reentered = true;
        });
        assert!(ran);
        assert!(reentered);
        assert!(rc.borrow().hover);
    }

    #[test]
    fn input_state_survives_slot_removal_while_in_use() {
        let rc = Rc::new(RefCell::new(blank_input()));
        let raw = Rc::into_raw(rc);
        let holder = unsafe {
            Rc::increment_strong_count(raw);
            Rc::from_raw(raw)
        };
        let removed = unsafe { Rc::from_raw(raw) };
        drop(removed);
        assert_eq!(holder.borrow().dpi, 96);
        assert_eq!(set_hover_state(&holder, true), Some(96));
        assert!(holder.borrow().hover);
    }

    #[test]
    fn real_window_submit_and_teardown_are_reentrancy_safe() {
        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class = w("StayAloneChatInput");
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(proc),
                hInstance: hinstance,
                lpszClassName: class.as_ptr(),
                ..zeroed()
            };
            RegisterClassExW(&wc);

            let window = CreateWindowExW(
                0,
                class.as_ptr(),
                w("ChatTest").as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            assert!(!window.is_null());
            let edit = CreateWindowExW(
                0,
                w("EDIT").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                0,
                0,
                100,
                22,
                window,
                IDC_EDIT as isize as HMENU,
                hinstance,
                null(),
            );
            assert!(!edit.is_null());

            let state = Rc::new(RefCell::new(Input {
                owner: window,
                edit,
                dpi: 96,
                font: null_mut(),
                icons: null_mut(),
                brush: CreateSolidBrush(theme::colorref(theme::card())),
                hover: false,
            }));
            win::set_window_state(window, state);

            // Empty submit posts nothing.
            submit(window);
            assert_eq!(mailbox::take::<String>(window, WM_CHAT_SEND), None);

            // Non-empty submit triggers synchronous SetWindowTextW -> EN_CHANGE -> proc.
            SetWindowTextW(edit, w("ola").as_ptr());
            submit(window);
            assert!(text_of(edit).is_empty());
            assert_eq!(mailbox::take::<String>(window, WM_CHAT_SEND).as_deref(), Some("ola"));

            // Teardown while another Rc holder lives keeps state valid until last drop.
            let held = input_rc(window).expect("estado ativo");
            DestroyWindow(window);
            assert!(input_rc(window).is_none());
            assert_eq!(held.borrow().dpi, 96);
            drop(held);
            mailbox::discard(window);
        }
    }

    /// Uma caixinha que nunca aparece, com o campo, registrada como a aberta.
    unsafe fn hidden_box() -> (HWND, HWND) {
        let hinstance = GetModuleHandleW(null());
        let class = w("StayAloneChatInput");
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: hinstance,
            lpszClassName: class.as_ptr(),
            ..zeroed()
        };
        RegisterClassExW(&wc);
        let window = CreateWindowExW(0, class.as_ptr(), w("x").as_ptr(), WS_POPUP, 0, 0, WIDTH, HEIGHT, null_mut(), null_mut(), hinstance, null());
        let edit = CreateWindowExW(0, w("EDIT").as_ptr(), null(), WS_CHILD | WS_VISIBLE, 0, 0, 100, 22, window, IDC_EDIT as isize as HMENU, hinstance, null());
        win::set_window_state(window, Rc::new(RefCell::new(Input { edit, ..blank_input() })));
        INPUT.with(|i| i.set((window, edit)));
        (window, edit)
    }

    /// O texto que a próxima caixinha mostra ao abrir.
    unsafe fn reopened_text() -> String {
        let (window, edit) = hidden_box();
        restore_draft(edit);
        let text = text_of(edit);
        SetWindowTextW(edit, w("").as_ptr());
        DestroyWindow(window);
        text
    }

    #[test]
    fn clicking_away_keeps_the_draft() {
        unsafe {
            let (window, edit) = hidden_box();
            SetWindowTextW(edit, w("quase pronto").as_ptr());
            SendMessageW(window, WM_CLOSE, 0, 0);
            assert_eq!(reopened_text(), "quase pronto");
        }
    }

    #[test]
    fn escape_discards_the_draft() {
        unsafe {
            let (_, edit) = hidden_box();
            SetWindowTextW(edit, w("deixa pra lá").as_ptr());
            let mut esc: MSG = zeroed();
            (esc.hwnd, esc.message, esc.wParam) = (edit, WM_KEYDOWN, VK_ESCAPE as WPARAM);
            assert!(pre_translate(&esc));
            assert_eq!(reopened_text(), "");
        }
    }

    #[test]
    fn chat_title_has_english_translation() {
        assert!(!lang::tr("Conversar").is_empty());
    }
}
