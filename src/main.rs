#![windows_subsystem = "windows"]
#![allow(non_snake_case)] // nome do binário: dontStayAlone.exe

mod accessory;
mod ask;
mod ai;
mod bubble;
mod buddy;
mod chat;
mod delivery;
mod child;
mod companion;
mod config;
mod flyout;
mod folders;
mod gallery;
mod gfx;
mod guide;
mod lang;
mod mailbox;
mod maker;
mod mascot;
mod memory;
mod net;
mod notices;
mod pack;
mod permissions;
mod phrases;
mod plugins;
mod prop;
mod resources;
mod rng;
mod sandbox;
mod secret;
mod settings;
mod sha256;
mod sprite;
mod system;
mod theme;
mod tray;
mod ui;
mod uninstall;
mod welcome;
mod win;

use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{
        Shell::NIN_BALLOONUSERCLICK,
        HiDpi::{GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        Input::KeyboardAndMouse::{
            RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        },
        WindowsAndMessaging::*,
    },
};

use bubble::{Bubble, WM_BUBBLE_CLICK};
use buddy::{Arrived, Buddy, WM_BUDDY_MOUSE};
use chat::{WM_CHAT_REPLY, WM_CHAT_SEND};
use companion::{Companion, Event, Now, TypingSensor};
use flyout::{Action, Choice, WM_FLYOUT_ACTION};
use config::{Config, Size};
use gfx::Canvas;
use lang::{fill, tr};
use mascot::{Bounds, Mascot, SLEEPY_DAY, SLEEPY_NIGHT};
use pack::PackInfo;
use phrases::{Phrases, Topic};
use child::Reply;
use plugins::{Kind as PluginKind, Plugin};
use prop::{Kind, Prop};
use rng::Rng;
use settings::{Draft, Page, WM_MASCOT_SAVED, WM_SETTINGS_APPLY};
use sprite::{Art, Frame, Sheet, PIXELS, SPRITE};
use system::{bounds_at, clock, cursor, fullscreen_app_running, idle_secs, last_input, ms_since, power};
use tray::{Tray, WM_TRAY};
use welcome::{WM_WELCOME_DONE, WM_WELCOME_MASCOT};
use win::{message, w};

/// Id do atalho Ctrl+Alt+M (conversa).
const HOTKEY_CHAT: i32 = 1;

const TIMER_ANIM: usize = 1;
const TIMER_WATCH: usize = 2;
const TIMER_BUBBLE: usize = 3;
const TIMER_PROP: usize = 4;
const TIMER_SENSE: usize = 5;
/// Contagem da pausa guiada (1 s).
const TIMER_GUIDE: usize = 6;
const WATCH_MS: u32 = 2000;
const SENSE_MS: u32 = 500;
const PROP_MS: u32 = 16;
/// Bateria: checa a cada 15 rodadas do watch (30 s).
const POWER_EVERY: u32 = 15;
const SAVE_EVERY_SECS: u64 = 300;
/// Por quanto tempo depois da última tecla ele fica quieto no lugar.
const TYPING_QUIET_MS: u32 = 2500;
/// Mouse na janela do objeto, repassado para a do mascote (wparam = mensagem original).
const WM_PROP_MOUSE: u32 = WM_APP + 3;
/// Comando vindo de outra instância (`dontStayAlone.exe --bolinha`); wparam = id do menu.
const WM_REMOTE: u32 = WM_APP + 4;
/// Um plugin de avisos respondeu (`(id, Reply)` no `mailbox`).
const WM_PLUGIN_SAY: u32 = WM_APP + 9;
/// Primeiro aviso de cada plugin: um minuto depois de abrir (ou de ligar o plugin).
const NOTICE_FIRST_SECS: u64 = 60;
/// Programas que mais pesam, medidos numa thread (`Vec<resources::Hog>` no `mailbox`).
const WM_HOGS: u32 = WM_APP + 21;
/// Uso do PC: lido a cada 3 rodadas do watch (6 s).
const LOAD_EVERY: u32 = 3;
/// "O PC tá pesado" no máximo a cada 20 min.
const HEAVY_QUIET_SECS: u64 = 20 * 60;
/// Argumentos aceitos na linha de comando (úteis em atalhos do Windows).
/// Outra instância repassa o índice nesta lista com `WM_REMOTE`.
const COMMANDS: [(&str, Action); 7] = [
    ("--petisco", Action::Feed),
    ("--bolinha", Action::Ball),
    ("--resumo", Action::Summary),
    ("--esconder", Action::Hide),
    ("--configurar", Action::Settings),
    ("--conversar", Action::Chat),
    ("--agua", Action::Water),
];

// Build de teste/debug não conversa com o app instalado: sem isto, um comando dele iria
// para o app de verdade, que usa as chaves reais.
const INSTANCE_MUTEX: &str = if secret::ISOLATED { "Local\\StayAlone.Instance.Test" } else { "Local\\StayAlone.Instance" };
const MASCOT_CLASS: &str = if secret::ISOLATED { "StayAloneMascot.Test" } else { "StayAloneMascot" };

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    // O modo portátil só liga com `--portable` explícito (arquivos ao lado do .exe não sobrepõem nada sozinhos).
    if std::env::args().skip(1).any(|a| a == "--portable") {
        config::enable_portable();
    }
    // O idioma vale também para os modos internos (as mensagens de erro deles aparecem no app).
    lang::set(Config::load().language);
    if arg(1) == "--uninstall" {
        std::process::exit(uninstall::command(INSTANCE_MUTEX));
    }
    // Modos internos: o app abre a si mesmo para as tarefas de rede (sem janela).
    match arg(1) {
        ai::ARG => std::process::exit(ai::serve()),
        gallery::ARG_LIST => std::process::exit(gallery::serve_list()),
        gallery::ARG_INSTALL => std::process::exit(gallery::serve_install(arg(2))),
        _ => {}
    }
    let command = COMMANDS.iter().position(|(a, _)| *a == arg(1));
    unsafe {
        let _instance = CreateMutexW(null(), 0, w(INSTANCE_MUTEX).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // Já está aberto: só repassa o comando (útil para atalhos do Windows).
            let running = FindWindowW(w(MASCOT_CLASS).as_ptr(), null());
            if let (Some(cmd), false) = (command, running.is_null()) {
                PostMessageW(running, WM_REMOTE, cmd, 0);
            }
            return;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hinstance = GetModuleHandleW(null());
        let Some(hwnd) = create_window(hinstance, MASCOT_CLASS, Some(wndproc), null_mut()) else { return };
        let Some(prop_hwnd) = create_window(hinstance, "StayAloneProp", Some(prop_proc), hwnd) else { return };
        SetWindowLongPtrW(prop_hwnd, GWLP_USERDATA, hwnd as isize);
        let Some(buddy_hwnd) = create_window(hinstance, "StayAloneBuddy", Some(buddy::proc), hwnd) else { return };
        SetWindowLongPtrW(buddy_hwnd, GWLP_USERDATA, hwnd as isize);

        let first_run = !config::exists();
        // Arquivos seus que não abriram: avisa agora; nenhum deles é regravado.
        let mut unusable = Vec::new();
        let mut config_readable = true;
        let config = Config::try_load().unwrap_or_else(|e| {
            config_readable = false;
            unusable.push(e);
            Config::fallback()
        });
        unusable.extend(config::ChatSettings::try_load().err());
        unusable.extend(memory::try_load().err());
        let state = config::read_state();
        unusable.extend(state.as_ref().err().cloned());
        if !unusable.is_empty() {
            message(&unusable.join("\n\n"));
        }
        apply_theme(config.theme);
        let base_phrases = load_asset(pack::phrases_file(), phrases::embedded(), Phrases::parse);
        let props = Sheet::parse(sprite::PROPS).expect("props embutidos válidos");
        let (_, art, phrases) = match load_mascot(&config.mascot, &base_phrases) {
            Ok(loaded) => loaded,
            Err(e) => {
                message(&fill(tr("Não consegui carregar o mascote '{}', usando o padrão.\n\n{}"), &[&config.mascot, &e]));
                load_mascot(pack::DEFAULT, &base_phrases).expect("mascote padrão válido")
            }
        };

        let bubble = Bubble::new(hwnd, hinstance);
        let app = App::new(hwnd, prop_hwnd, art, props, base_phrases, phrases, bubble, config, state.ok());
        let app = Rc::new(RefCell::new(app));
        {
            let mut a = app.borrow_mut();
            a.buddy_hwnd = buddy_hwnd;
            a.start();
            // Sem conseguir ler o config não se sabe o que está aprovado: não mexe.
            if config_readable {
                permissions::retry(hwnd, &a.config.plugins);
            }
        }
        win::set_window_state(hwnd, Rc::clone(&app));
        if first_run {
            let (mascot, icon) = {
                let a = app.borrow();
                (a.config.mascot.clone(), a.app_icon)
            };
            welcome::open(hwnd, &mascot, icon);
        }
        if let Some(cmd) = command {
            PostMessageW(hwnd, WM_REMOTE, cmd, 0);
        }

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if chat::pre_translate(&msg) || settings::is_dialog_message(&msg) || welcome::is_dialog_message(&msg) {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Se não foi possível persistir ao sair normalmente, ainda dá para avisar.
        // Nunca abre esse diálogo durante o encerramento da sessão do Windows.
        let problem = app.try_borrow().ok().and_then(|a| a.pending_warnings.exit_problem());
        if let Some(problem) = problem { message(&problem); }
        win::take_window_state::<App>(hwnd);
        drop(app);
    }
}

/// Janela em camadas, transparente, sem botão na barra de tarefas.
unsafe fn create_window(hinstance: HINSTANCE, class: &str, proc: WNDPROC, owner: HWND) -> Option<HWND> {
    let class = w(class);
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: proc,
        hInstance: hinstance,
        hCursor: LoadCursorW(null_mut(), IDC_HAND),
        lpszClassName: class.as_ptr(),
        ..zeroed()
    };
    RegisterClassExW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
        class.as_ptr(),
        w("!StayAlone").as_ptr(),
        WS_POPUP,
        0,
        0,
        1,
        1,
        owner,
        null_mut(),
        hinstance,
        null(),
    );
    (!hwnd.is_null()).then_some(hwnd)
}

fn load_asset_checked_in<T>(
    name: &str,
    embedded: &str,
    parse: fn(&str) -> Result<T, String>,
    portable: bool,
    exe_dir: Option<&std::path::Path>,
) -> (T, Option<String>) {
    let mut warning = None;
    let custom = if portable { exe_dir.and_then(|d| config::read_file(&d.join(name))) } else { None };
    if let Some(src) = custom {
        match parse(&src) {
            Ok(value) => return (value, None),
            Err(e) => warning = Some(fill(tr("{} inválido, usando o padrão.\n\n{}"), &[&name, &e])),
        }
    }
    let value = parse(embedded).unwrap_or_else(|e| panic!("{name} embutido inválido: {e}"));
    (value, warning)
}

/// Usa o arquivo `name` ao lado do .exe apenas em modo portátil (`--portable`); senão, o embutido.
/// Retorna também um aviso caso o arquivo personalizado seja inválido.
fn load_asset_checked<T>(name: &str, embedded: &str, parse: fn(&str) -> Result<T, String>) -> (T, Option<String>) {
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::PathBuf::from));
    load_asset_checked_in(name, embedded, parse, config::is_portable(), exe_dir.as_deref())
}

/// Usa o arquivo `name` ao lado do .exe se existir e for válido; senão, o embutido.
fn load_asset<T>(name: &str, embedded: &str, parse: fn(&str) -> Result<T, String>) -> T {
    let (value, warning) = load_asset_checked(name, embedded, parse);
    if let Some(warning) = warning {
        message(&warning);
    }
    value
}

/// Carrega um mascote pelo id: (id, arte, falas padrão + falas próprias).
fn load_mascot(id: &str, base: &Phrases) -> Result<(String, Art, Phrases), String> {
    let info = pack::list().into_iter().find(|p| p.id == id).ok_or(tr("não encontrado"))?;
    load_pack(&info, base)
}

fn load_pack(info: &PackInfo, base: &Phrases) -> Result<(String, Art, Phrases), String> {
    let pack = pack::load(info)?;
    let mut phrases = base.clone();
    // Falas padrão → no feminino (se for "ela") → falas próprias do mascote.
    if pack.art.female() && !lang::is_english() {
        phrases.overlay(&Phrases::parse_partial(pack::FEMININE).expect("falas femininas válidas"));
    }
    if let Some(src) = &pack.phrases {
        let own = Phrases::parse_partial(src).map_err(|e| format!("phrases.txt: {e}"))?;
        phrases.overlay(&own);
    }
    Ok((pack.id, pack.art, phrases))
}

unsafe fn pixel_scale(size: Size) -> i32 {
    ((size.factor() * GetDpiForSystem() as i32 + 48) / 96).max(1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Grab {
    Mascot,
    Toy,
    Buddy,
}

struct Press {
    what: Grab,
    start: POINT,
    grab: POINT,
    dragging: bool,
    last: (f32, f32, Instant),
    vel: (f32, f32),
}

/// Plugin de avisos ligado e quando ele roda de novo.
struct Notice {
    plugin: Plugin,
    next: u64,
    running: bool,
}

/// Bolinha ou petisco na tela.
struct Toy {
    prop: Prop,
    bounds: Bounds,
    canvas: Canvas,
    /// (índice do frame, veio da arte do mascote?)
    rendered: Option<(usize, bool)>,
    shown_at: (i32, i32),
    kicks: u32,
    until: u64,
}

struct App {
    hwnd: HWND,
    prop_hwnd: HWND,
    /// Janela do amigo na tela (escondida quando não há amigo).
    buddy_hwnd: HWND,
    buddy: Option<Buddy>,
    art: Art,
    props: Sheet,
    base_phrases: Phrases,
    phrases: Phrases,
    bubble: Bubble,
    config: Config,
    companion: Companion,
    mascot: Mascot,
    toy: Option<Toy>,
    typing: TypingSensor,
    rng: Rng,
    bounds: Bounds,
    scale: i32,
    /// Escala do desenho do mascote (`scale` para 16×16, a metade para 32×32).
    draw_scale: i32,
    dpi: u32,
    canvas: Canvas,
    tray: Tray,
    /// Ícone do .exe (recurso 1), usado na janela de configurações.
    app_icon: HICON,
    /// (frame, virado, gota de suor: 0 = sem, 1 a 3 = quanto desceu)
    rendered: Option<(Frame, bool, u8)>,
    shown_at: (i32, i32),
    user_hidden: bool,
    busy_hidden: bool,
    timers: [u32; 6],
    started: Instant,
    last_tick: Instant,
    last_prop_tick: Instant,
    last_save: u64,
    /// Falha de leitura/gravação do state.ini já avisada nesta sessão.
    state_warning_shown: bool,
    watch_count: u32,
    press: Option<Press>,
    cursor_seen: (i32, i32),
    /// `last_input()` da última vez que o cursor se mexeu.
    mouse_input: u32,
    /// Fala que chegou numa hora ruim (caindo, tela cheia); sai assim que der.
    pending: Option<(Topic, Option<String>)>,
    /// Pausa guiada em andamento.
    guide: Option<guide::Guide>,
    /// Chapéu do dia (acessórios de época), se houver.
    hat: Option<accessory::Hat>,
    hearts: u32,
    taskbar_created: u32,
    /// Conversa com a IA: histórico recente e se há resposta a caminho.
    chat_history: Vec<chat::Turn>,
    delivery: delivery::Delivery,
    /// Plugin que responde à conversa (nenhum = conversa desligada).
    chat_plugin: Option<Plugin>,
    notices: Vec<Notice>,
    /// Programa de reunião em primeiro plano (com a opção ligada).
    meeting: bool,
    /// Uso do PC (processador e memória) e se ele está pesado.
    meter: resources::Meter,
    /// Quando ele falou do PC pesado pela última vez (e se ainda falta dizer "ufa").
    heavy_said: Option<u64>,
    owes_relief: bool,
    /// Medindo os programas que mais pesam agora.
    hogs_busy: bool,
    /// Efeitos Win32 reentrantes adiados até soltar o `RefMut<App>`.
    needs_release: bool,
    pending_warnings: notices::Warnings,
    /// Última falha da memória já mostrada.
    memory_problem: Option<String>,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    unsafe fn new(
        hwnd: HWND,
        prop_hwnd: HWND,
        art: Art,
        props: Sheet,
        base_phrases: Phrases,
        phrases: Phrases,
        bubble: Bubble,
        config: Config,
        state: Option<String>,
    ) -> App {
        let scale = pixel_scale(config.size);
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        let mut mascot = Mascot::new(scale as f32, config.speed as f32, seed);
        // Sprites 32×32 desenham com meia escala: ocupam o mesmo espaço, com mais detalhe.
        let draw_scale = art.scale_for(scale);
        let body = art.size() as i32 * draw_scale;
        let bounds = bounds_at(POINT { x: 0, y: 0 }); // monitor principal
        mascot.resize(scale as f32, body as f32, &bounds);
        mascot.drop_in(&bounds);

        let (day, hour, _) = clock();
        let mut companion = Companion::new(config.companion.clone(), day);
        // O erro de leitura já entrou no aviso inicial, antes de criar o App.
        let state_warning_shown = state.is_none();
        if let Some(state) = state {
            companion.load_string(&state);
        }
        let mut pending_warnings = notices::Warnings::new(config::data_dir().map(|d| d.join("avisos-saida.json")));
        if let Err(error) = pending_warnings.load() { pending_warnings.push(error); }

        App {
            hwnd,
            prop_hwnd,
            buddy_hwnd: null_mut(),
            buddy: None,
            tray: Tray::new(hwnd, &art),
            app_icon: LoadIconW(GetModuleHandleW(null()), 1 as _),
            art,
            props,
            base_phrases,
            phrases,
            bubble,
            config,
            companion,
            mascot,
            toy: None,
            typing: TypingSensor::default(),
            rng: Rng::new(seed.rotate_left(17)),
            bounds,
            scale,
            dpi: GetDpiForSystem(),
            canvas: Canvas::new(body, body),
            draw_scale,
            rendered: None,
            shown_at: (i32::MIN, i32::MIN),
            user_hidden: false,
            busy_hidden: false,
            timers: [0; 6],
            started: Instant::now(),
            last_tick: Instant::now(),
            last_prop_tick: Instant::now(),
            last_save: 0,
            state_warning_shown,
            watch_count: 0,
            press: None,
            cursor_seen: (i32::MIN, 0),
            mouse_input: 0,
            pending: Some((Companion::greeting(hour), None)), // diz oi assim que pousar
            hearts: 0,
            taskbar_created: 0,
            chat_history: Vec::new(),
            delivery: Default::default(),
            guide: None,
            hat: None,
            chat_plugin: None,
            notices: Vec::new(),
            meeting: false,
            meter: resources::Meter::default(),
            heavy_said: None,
            owes_relief: false,
            hogs_busy: false,
            needs_release: false,
            pending_warnings,
            memory_problem: None,
        }
    }

    unsafe fn start(&mut self) {
        self.taskbar_created = RegisterWindowMessageW(w("TaskbarCreated").as_ptr());
        self.tray.show(&self.tip());
        if config::autostart_enabled() {
            if let Err(e) = config::set_autostart(true) {
                self.pending_warnings.push(e);
            }
        }
        self.load_plugins();
        self.sync_hotkey();
        self.update_hat();
        SetTimer(self.hwnd, TIMER_WATCH, WATCH_MS, None);
        self.busy_hidden = fullscreen_app_running();
        self.update_visibility();
        if !self.config.buddy.is_empty() {
            self.set_buddy(&self.config.buddy.clone());
        }
    }

    fn secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    fn visible(&self) -> bool {
        !self.user_hidden && !self.busy_hidden
    }

    /// Só redesenha quando o frame muda; se só a posição mudou, apenas move a janela.
    unsafe fn present(&mut self) {
        // Suando: a gota desce ao lado da cabeça e recomeça.
        let drop = if self.mascot.sweating() { (self.started.elapsed().as_millis() / 300 % 3) as u8 + 1 } else { 0 };
        let frame = (self.mascot.frame(), self.mascot.facing_left, drop);
        let pos = (self.mascot.x.round() as i32, self.mascot.y.round() as i32);
        if self.rendered != Some(frame) {
            self.art.draw(frame.0, frame.1, self.draw_scale as usize, self.canvas.pixels());
            if let Some(hat) = self.hat {
                hat.draw(self.canvas.pixels(), self.art.size(), self.draw_scale as usize, frame.1);
            }
            if drop > 0 {
                accessory::sweat(self.canvas.pixels(), self.art.size(), self.draw_scale as usize, frame.1, drop as usize - 1);
            }
            self.canvas.present(self.hwnd, (pos != self.shown_at).then_some(pos));
            self.rendered = Some(frame);
        } else if pos != self.shown_at {
            SetWindowPos(self.hwnd, null_mut(), pos.0, pos.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        self.shown_at = pos;
        if let Some(b) = self.buddy.as_mut() {
            b.present(self.hat);
        }
    }

    unsafe fn present_toy(&mut self) {
        let Some(toy) = self.toy.as_mut() else { return };
        let sprite = match (toy.prop.kind, self.art.food) {
            (Kind::Food, Some(food)) => (food, true),
            (Kind::Food, None) => (self.props.find("food").unwrap_or(0), false),
            (Kind::Ball, _) => (self.props.find(["ball1", "ball2"][toy.prop.roll_frame()]).unwrap_or(0), false),
        };
        let pos = (toy.prop.x.round() as i32, toy.prop.y.round() as i32);
        let moved = pos != toy.shown_at;
        if toy.rendered != Some(sprite) {
            let sheet = if sprite.1 { &self.art.sheet } else { &self.props };
            if sheet.size == SPRITE {
                sheet.draw(sprite.0, false, self.scale as usize, toy.canvas.pixels());
            } else {
                // Petisco de um mascote 32×32: reduzido ao tamanho do objeto.
                let pixels = sheet.draw_fit(sprite.0, toy.canvas.width as usize);
                toy.canvas.pixels().copy_from_slice(&pixels);
            }
            toy.rendered = Some(sprite);
            toy.canvas.present(self.prop_hwnd, moved.then_some(pos));
        } else if moved {
            SetWindowPos(self.prop_hwnd, null_mut(), pos.0, pos.1, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        toy.shown_at = pos;
    }

    /// Você está usando o teclado agora? (atividade recente sem o cursor se mexer)
    unsafe fn typing_now(&mut self) -> bool {
        let input = last_input();
        let p = cursor();
        if (p.x, p.y) != self.cursor_seen {
            self.cursor_seen = (p.x, p.y);
            self.mouse_input = input;
        }
        input != self.mouse_input && ms_since(input) < TYPING_QUIET_MS
    }

    /// Algo (fora as nossas próprias janelas) está acima do mascote?
    unsafe fn covered(&self) -> bool {
        let mut above = GetWindow(self.hwnd, GW_HWNDPREV);
        while !above.is_null() {
            let ours = above == self.prop_hwnd || above == self.buddy_hwnd || GetWindow(above, GW_OWNER) == self.hwnd;
            if !ours && IsWindowVisible(above) != 0 {
                return true;
            }
            above = GetWindow(above, GW_HWNDPREV);
        }
        false
    }

    /// Liga/desliga cada timer conforme a necessidade: nada roda à toa.
    unsafe fn sync_timer(&mut self) {
        let visible = self.visible();
        let toy_moving = self.toy.as_ref().is_some_and(|t| !t.prop.held && !t.prop.resting(&t.bounds));
        let wanted = [
            (TIMER_ANIM, if visible { self.anim_interval() } else { 0 }),
            (TIMER_PROP, if visible && toy_moving { PROP_MS } else { 0 }),
            (TIMER_SENSE, if visible && !self.companion.away() { SENSE_MS } else { 0 }),
        ];
        for (id, ms) in wanted {
            if self.timers[id] == ms {
                continue;
            }
            if ms == 0 {
                KillTimer(self.hwnd, id);
            } else {
                if self.timers[id] == 0 && id == TIMER_PROP {
                    self.last_prop_tick = Instant::now();
                }
                SetTimer(self.hwnd, id, ms, None);
            }
            self.timers[id] = ms;
        }
    }

    unsafe fn on_tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;
        if let Some(toy) = &self.toy {
            self.mascot.move_target(toy.prop.center_x());
        }
        let typing = self.typing_now();
        self.mascot.set_still(typing);
        self.mascot.update(dt, &self.bounds);
        if self.mascot.take_arrived() {
            self.on_arrive(false);
        }
        let toy_x = self.toy.as_ref().map(|t| t.prop.center_x());
        let friend = (self.mascot.x + self.mascot.size() / 2.0, self.mascot.size());
        let arrived = self.buddy.as_mut().and_then(|b| {
            b.mascot.set_still(typing);
            b.tick(dt, &self.bounds, toy_x, friend)
        });
        match arrived {
            Some(Arrived::Friend) => self.on_friend(),
            Some(Arrived::Toy) => self.on_arrive(true),
            None => {}
        }
        self.present();
        self.sync_timer();
    }

    /// Ritmo da animação: o mais rápido que algum dos dois mascotes precisa.
    fn anim_interval(&self) -> u32 {
        let buddy = self.buddy.as_ref().map_or(u32::MAX, |b| b.mascot.interval_ms());
        self.mascot.interval_ms().min(buddy)
    }

    // --- amigo na tela -------------------------------------------------------

    /// Troca (ou tira, com `id` vazio) o amigo na tela.
    /// Só a tela: `config.buddy` já foi gravado por quem chama.
    unsafe fn set_buddy(&mut self, id: &str) {
        let info = pack::list().into_iter().find(|p| !id.is_empty() && p.id == id);
        self.buddy = info.and_then(|info| pack::load(&info).ok()).map(|p| {
            let seed = self.rng.range(1, u32::MAX) as u64;
            Buddy::new(self.buddy_hwnd, p.art, self.scale, self.config.speed, seed, &self.bounds)
        });
        self.update_visibility();
    }

    /// O amigo (se houver) ou o principal.
    fn body_mut(&mut self, buddy: bool) -> &mut Mascot {
        match self.buddy.as_mut().filter(|_| buddy) {
            Some(b) => &mut b.mascot,
            None => &mut self.mascot,
        }
    }

    unsafe fn on_prop_tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_prop_tick).as_secs_f32().min(0.05);
        self.last_prop_tick = now;
        if let Some(toy) = self.toy.as_mut() {
            toy.prop.update(dt, &toy.bounds);
        }
        self.present_toy();
        self.sync_timer();
    }

    unsafe fn on_sense(&mut self) {
        let p = cursor();
        if self.typing.sample(last_input(), (p.x, p.y)) {
            self.mascot.cheer();
            if let Some(topic) = self.companion.on_typing(self.secs()) {
                self.say(topic);
            }
            self.present();
            self.sync_timer();
        }
    }

    unsafe fn on_watch(&mut self) {
        self.watch_count += 1;
        self.update_hat();
        let busy = fullscreen_app_running();
        if busy != self.busy_hidden {
            self.busy_hidden = busy;
            self.update_visibility();
        }
        let typing = self.typing_now();
        if self.visible() && self.press.is_none() && !typing {
            // A barra de tarefas também é "topmost"; volta para a frente só se algo passou por cima
            // (mexer na ordem das janelas faz o Windows reexibir o ponteiro escondido).
            if self.covered() {
                SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            if self.bubble.topic.is_none() {
                self.on_display_change();
            }
        }

        let (day, hour, weekday) = clock();
        // Em reunião (se você pediu), ele segura as falas como numa tela cheia.
        self.meeting = self.config.quiet_in_meetings && system::meeting_in_front();
        let now = Now {
            secs: self.secs(),
            day,
            hour,
            idle_secs: idle_secs(),
            hidden: self.user_hidden,
            busy: self.busy_hidden || self.meeting,
            weekday,
            birthday: self.config.birthday == Some((day % 100, day / 100 % 100)),
        };
        for event in self.companion.update(&now) {
            match event {
                Event::Say(topic) => self.say(topic),
                Event::Remind(i) => self.remind(i),
                Event::Doze => {
                    self.hide_bubble();
                    self.remove_toy();
                    self.mascot.doze();
                    if let Some(b) = self.buddy.as_mut() {
                        b.stop_visiting();
                        b.mascot.doze();
                    }
                }
                Event::WakeUp => {
                    self.mascot.wake_happy();
                    if let Some(b) = self.buddy.as_mut() {
                        b.mascot.wake_happy();
                    }
                }
            }
        }
        if self.watch_count % POWER_EVERY == 1 {
            if let Some(topic) = power().and_then(|(battery, pct)| self.companion.on_power(battery, pct)) {
                self.say(topic);
            }
            self.mascot.set_tired(self.companion.low_battery);
            if let Some(b) = self.buddy.as_mut() {
                b.mascot.set_tired(self.companion.low_battery);
            }
        }
        if self.watch_count.is_multiple_of(LOAD_EVERY) {
            self.check_load(now.secs);
        }
        self.deliver_chat();
        if let Some((topic, text)) = self.pending.take() {
            self.speak(topic, text);
        }
        self.check_toy_done(now.secs);
        self.run_notices(now.secs, hour);

        let night = !(6..22).contains(&hour);
        let cheer = match self.companion.affection {
            a if a >= 70.0 => 8,
            a if a >= 40.0 => 3,
            _ => 0,
        };
        let sleepy = if night || self.companion.low_battery { SLEEPY_NIGHT } else { SLEEPY_DAY };
        self.mascot.set_mood(sleepy, cheer);
        if let Some(b) = self.buddy.as_mut() {
            b.mascot.set_mood(sleepy, cheer);
        }
        if self.companion.hearts() != self.hearts {
            self.hearts = self.companion.hearts();
            self.tray.set_tip(&self.tip());
        }
        if now.secs >= self.last_save + SAVE_EVERY_SECS {
            self.save_state();
        }
        self.present();
        self.sync_timer();
    }

    unsafe fn on_display_change(&mut self) {
        self.refresh_bounds();
        self.mascot.settle(&self.bounds);
        if let Some(b) = self.buddy.as_mut() {
            b.mascot.settle(&self.bounds);
        }
        self.present();
        self.sync_timer();
    }

    unsafe fn refresh_bounds(&mut self) {
        let half = self.mascot.size() / 2.0;
        let center = POINT { x: (self.mascot.x + half) as i32, y: (self.mascot.y + half) as i32 };
        self.bounds = bounds_at(center);
    }

    unsafe fn update_visibility(&mut self) {
        if self.visible() {
            self.last_tick = Instant::now();
            self.rendered = None;
            self.present();
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if self.toy.is_some() {
                self.present_toy();
                ShowWindow(self.prop_hwnd, SW_SHOWNOACTIVATE);
            }
            match self.buddy.as_mut() {
                Some(b) => {
                    b.invalidate();
                    b.present(self.hat);
                    ShowWindow(self.buddy_hwnd, SW_SHOWNOACTIVATE);
                }
                None => {
                    ShowWindow(self.buddy_hwnd, SW_HIDE);
                }
            }
        } else {
            self.hide_bubble();
            ShowWindow(self.hwnd, SW_HIDE);
            ShowWindow(self.prop_hwnd, SW_HIDE);
            ShowWindow(self.buddy_hwnd, SW_HIDE);
        }
        self.sync_timer();
    }

    unsafe fn toggle_hidden(&mut self) {
        self.user_hidden = !self.user_hidden;
        self.update_visibility();
    }

    unsafe fn set_size(&mut self, size: Size) {
        match self.config.commit(|c| c.size = size) {
            Ok(()) => self.apply_size(size),
            Err(e) => self.warn_not_saved(&e),
        }
    }

    fn warn_not_saved(&mut self, error: &str) {
        self.pending_warnings.push(fill(tr("Não salvei as configurações; continuam valendo as anteriores.\n\n{}"), &[&error]));
    }

    /// Só a tela: quem chama já gravou.
    unsafe fn apply_size(&mut self, size: Size) {
        self.hide_bubble();
        self.remove_toy();
        self.scale = pixel_scale(size);
        self.fit_body();
        if let Some(b) = self.buddy.as_mut() {
            b.resize(self.scale, &self.bounds);
        }
        self.present();
        self.sync_timer();
    }

    /// Ajusta a janela e o corpo do mascote ao tamanho e à arte atuais.
    unsafe fn fit_body(&mut self) {
        self.draw_scale = self.art.scale_for(self.scale);
        let body = self.art.size() as i32 * self.draw_scale;
        if self.canvas.width != body {
            self.canvas = Canvas::new(body, body);
        }
        self.mascot.resize(self.scale as f32, body as f32, &self.bounds);
        self.rendered = None;
    }

    unsafe fn set_mascot(&mut self, info: &PackInfo) {
        let Some((id, art, phrases)) = self.load_or_warn(info) else { return };
        // O mesmo mascote (desenho salvo de novo) não precisa regravar nada.
        if id != self.config.mascot {
            if let Err(e) = self.config.commit(|c| c.mascot = id) {
                return self.warn_not_saved(&e);
            }
        }
        self.show_mascot(art, phrases);
    }

    fn load_or_warn(&mut self, info: &PackInfo) -> Option<(String, Art, Phrases)> {
        load_pack(info, &self.base_phrases)
            .map_err(|e| self.pending_warnings.push(fill(tr("Não consegui carregar '{}'.\n\n{}"), &[&info.name, &e])))
            .ok()
    }

    unsafe fn show_mascot(&mut self, art: Art, phrases: Phrases) {
        self.hide_bubble();
        self.art = art;
        self.phrases = phrases;
        self.tray.set_art(&self.art, &self.tip());
        self.fit_body(); // o mascote novo pode ser 32×32
        if let Some(toy) = self.toy.as_mut() {
            toy.rendered = None;
        }
        self.present();
        self.present_toy();
        self.delivery.new_conversation();
        self.chat_history.clear(); // outro mascote, outra conversa
        self.say(Topic::Hello);
    }

    /// Outro idioma: recarrega as falas padrão e as do mascote.
    unsafe fn reload_phrases(&mut self) {
        let (base, warning) = load_asset_checked(pack::phrases_file(), phrases::embedded(), Phrases::parse);
        if let Some(warning) = warning {
            self.pending_warnings.push(warning);
        }
        self.base_phrases = base;
        if let Ok((_, _, phrases)) = load_mascot(&self.config.mascot, &self.base_phrases) {
            self.phrases = phrases;
        }
        self.delivery.new_conversation();
        self.chat_history.clear(); // a conversa recomeça no idioma novo
    }

    /// Acessório de época: confere a data (e o seu aniversário) e redesenha se mudou.
    unsafe fn update_hat(&mut self) {
        let (day, ..) = clock();
        let (month, dom) = (day / 100 % 100, day % 100);
        let birthday = self.config.birthday == Some((dom, month));
        let hat = if self.config.accessories { accessory::Hat::for_date(month, dom, birthday) } else { None };
        if hat != self.hat {
            self.hat = hat;
            self.rendered = None;
            if let Some(b) = self.buddy.as_mut() {
                b.invalidate();
            }
            self.present();
        }
    }

    // --- conversa -----------------------------------------------------------

    /// Liga ou desliga o Ctrl+Alt+M. `RegisterHotKey` só avisa quando essa
    /// combinação é apertada — o app nunca vê o resto do teclado. Se outro
    /// programa já usa o atalho, fica sem (e tudo segue funcionando).
    unsafe fn sync_hotkey(&mut self) {
        UnregisterHotKey(self.hwnd, HOTKEY_CHAT);
        if self.config.chat_hotkey {
            RegisterHotKey(self.hwnd, HOTKEY_CHAT, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'M' as u32);
        }
    }

    /// Prepara os dados para abrir a caixinha de conversa sem segurar borrow durante `chat::open`.
    unsafe fn prepare_chat(&mut self) -> (String, i32, i32, RECT, u32) {
        if self.user_hidden {
            self.toggle_hidden();
        }
        let size = self.mascot.size();
        let center = (self.mascot.x + size / 2.0) as i32;
        let work = RECT {
            left: self.bounds.left as i32,
            top: self.bounds.top as i32,
            right: self.bounds.right as i32,
            bottom: self.bounds.floor as i32,
        };
        let to = if self.art.female() { tr("Diga algo para a {}...") } else { tr("Diga algo para o {}...") };
        let placeholder = fill(to, &[&self.art.name]);
        self.hide_bubble();
        (placeholder, center, self.mascot.y as i32 - 4, work, self.dpi)
    }

    /// Você mandou uma mensagem na caixinha.
    unsafe fn on_chat_send(&mut self, text: String) {
        // Vazia = você apertou Enter com uma resposta ainda a caminho (o texto ficou na caixa).
        let id = if text.is_empty() { None } else { self.delivery.send() };
        let Some(id) = id else {
            if self.delivery.thinking() {
                self.speak(Topic::Chat, Some(tr("Ainda estou pensando na anterior...").into()));
                self.delivery.covered();
            }
            return;
        };
        let Some(plugin) = self.chat_plugin.clone() else {
            let tip = tr("Para conversar comigo, ligue um plugin de conversa em Configurações → Plugins.");
            self.delivery.arrived(id);
            self.delivery.ready(tip.into(), true);
            return self.deliver_chat();
        };
        self.chat_history.push((true, text));
        let excess = self.chat_history.len().saturating_sub(chat::HISTORY);
        self.chat_history.drain(..excess);
        let about = self.art.sheet.about.as_deref().unwrap_or(tr("um mascote fofinho"));
        let mut system = chat::system_prompt(&self.art.name, about, self.art.female());
        if self.config.memory {
            system += &memory::prompt(&memory::load(), &today());
        } else {
            system += memory::off_prompt();
        }
        let payload = chat::payload(&system, &self.chat_history, None);
        chat::set_busy(true);
        self.tray.set_tip(&self.tip());
        self.hide_bubble();
        self.deliver_chat(); // "..." (ou espera dar para mostrar)
        let approved = plugin.approved(&self.config.plugins);
        plugins::request(self.hwnd, WM_CHAT_REPLY, &plugin, approved, payload, move |reply| (id, reply));
    }

    /// Mostra o que der para mostrar da conversa; chamada de novo a cada segundo.
    unsafe fn deliver_chat(&mut self) {
        let can_show = self.visible() && self.mascot.grounded() && self.press.is_none();
        let step = self.delivery.step(can_show, !self.visible(), self.bubble.topic.is_none());
        match step {
            delivery::Step::Nothing => {}
            delivery::Step::Thinking => self.speak(Topic::Chat, Some("...".into())),
            delivery::Step::Show(text) => self.speak(Topic::Chat, Some(text)),
            // Sem o texto da resposta: a tela pode estar sendo compartilhada.
            delivery::Step::Notify { failed } => {
                let text = if failed {
                    tr("Não consegui responder. Clique para ver o motivo.")
                } else {
                    tr("A resposta chegou. Clique para ver.")
                };
                self.tray.notify("!StayAlone", text);
            }
        }
    }

    /// Mostra o motivo da falha uma vez (de novo só se mudar ou depois de um sucesso).
    fn note_memory_problem(&mut self, kept: &memory::Kept) {
        match kept {
            memory::Kept::Failed(e) | memory::Kept::Unavailable(e) => {
                if self.memory_problem.as_ref() != Some(e) {
                    self.memory_problem = Some(e.clone());
                    self.pending_warnings.extend(kept.warning());
                }
            }
            memory::Kept::Saved { .. } => self.memory_problem = None,
            _ => {}
        }
    }

    unsafe fn on_chat_reply(&mut self, id: u64, reply: Reply) {
        // Resposta repetida ou desconhecida não entra na conversa.
        let Some(current) = self.delivery.arrived(id) else { return };
        chat::set_busy(false);
        self.tray.set_tip(&self.tip());
        let (bubble, failed) = match reply {
            Ok(text) => {
                // A linha "LEMBRAR: ..." vai para a memória, não para o balão.
                let (shown, facts, rejected) = memory::split_reply(&text);
                let kept = memory::keep(memory::path().as_deref(), self.config.memory, &facts, rejected, &today());
                self.note_memory_problem(&kept);
                let shown = if shown.is_empty() { shown } else { chat::shorten(&shown) };
                let (bubble, history) = memory::reply_text(&shown, &kept);
                // De outra conversa (mascote ou idioma mudou): mostra, mas não guarda no histórico.
                if current {
                    self.chat_history.push((false, history));
                }
                (bubble, false)
            }
            Err(e) => {
                if current {
                    self.chat_history.pop(); // a pergunta ficou sem resposta
                }
                (chat::shorten(&fill(tr("Hmm, não consegui responder: {}"), &[&e])), true)
            }
        };
        self.delivery.ready(bubble, failed);
        self.deliver_chat();
    }

    // --- plugins ------------------------------------------------------------

    /// Lê quais plugins estão ligados (ao abrir e depois de mudar as configurações).
    unsafe fn load_plugins(&mut self) {
        let enabled = &self.config.plugins;
        let on = |p: &Plugin| enabled.iter().any(|e| e.id == p.id) && p.program.is_file();
        let all: Vec<Plugin> = plugins::list().into_iter().filter(on).collect();
        self.chat_plugin = all.iter().find(|p| p.kind == PluginKind::Chat).cloned();
        let first = self.secs() + NOTICE_FIRST_SECS;
        let old = std::mem::take(&mut self.notices);
        self.notices = all
            .into_iter()
            .filter(|p| p.kind == PluginKind::Notice)
            .map(|plugin| {
                // Quem já estava ligado mantém o próprio relógio.
                let kept = old.iter().find(|n| n.plugin == plugin);
                Notice { next: kept.map_or(first, |n| n.next), running: kept.is_some_and(|n| n.running), plugin }
            })
            .collect();
    }

    /// Roda os plugins de avisos que chegaram na hora — só com você por perto e sem silêncio.
    unsafe fn run_notices(&mut self, secs: u64, hour: u32) {
        let quiet = !self.visible() || self.companion.away() || self.companion.silenced(secs);
        if quiet || self.notices.iter().all(|n| n.running || secs < n.next) {
            return;
        }
        let input = plugins::notice_input(&self.art.name, self.art.female(), hour);
        for n in self.notices.iter_mut().filter(|n| !n.running && secs >= n.next) {
            n.next = secs + n.plugin.every as u64 * 60;
            n.running = true;
            let id = n.plugin.id.clone();
            let approved = n.plugin.approved(&self.config.plugins);
            plugins::request(self.hwnd, WM_PLUGIN_SAY, &n.plugin, approved, input.clone(), move |reply| (id, reply));
        }
    }

    unsafe fn on_plugin_say(&mut self, id: String, reply: Reply) {
        let Some(i) = self.notices.iter().position(|n| n.plugin.id == id) else { return };
        self.notices[i].running = false;
        match reply {
            Ok(text) => {
                let text = win::clean_line(&text, plugins::MAX_NOTICE);
                if !text.is_empty() {
                    self.speak(Topic::Plugin, Some(text));
                }
            }
            // Arquivo trocado depois de aprovado: pausa e avisa (uma vez).
            Err(e) if e == plugins::CHANGED => {
                let notice = self.notices.remove(i);
                self.speak(Topic::Plugin, Some(format!("Plugin \"{}\": {}", notice.plugin.name, tr(plugins::CHANGED))));
            }
            Err(_) => {} // falhas de um aviso não interrompem você; o Testar da aba Plugins mostra o erro
        }
    }

    /// Terminou (ou fechou) as boas-vindas.
    unsafe fn on_welcome(&mut self, choices: welcome::Choices) {
        let chosen = pack::list().into_iter().find(|p| p.id == choices.mascot && p.id != self.config.mascot);
        let chosen = chosen.and_then(|info| self.load_or_warn(&info));
        let id = chosen.as_ref().map(|(id, ..)| id.clone());
        let saved = self.config.commit(|c| {
            for (reminder, on) in c.companion.reminders.iter_mut().zip(choices.reminders) {
                reminder.on = on;
            }
            if let Some(id) = id {
                c.mascot = id;
            }
        });
        if let Err(e) = saved {
            self.warn_not_saved(&e);
            return self.say(Topic::Hello);
        }
        self.companion.set_settings(self.config.companion.clone());
        self.pending_warnings.extend(config::sync_autostart(Some(choices.autostart), config::autostart_enabled(), config::set_autostart));
        match chosen {
            Some((_, art, phrases)) => self.show_mascot(art, phrases), // já diz "oi"
            None => self.say(Topic::Hello),
        }
    }

    /// OK na janela de configurações: ela já gravou o arquivo; aqui só se aplica.
    unsafe fn apply_settings(&mut self, draft: &Draft) {
        let new = &draft.config;
        let old = std::mem::replace(&mut self.config, new.clone());
        // Se não carregar, avisa e continua desenhando o anterior; a escolha gravada fica.
        if new.mascot != old.mascot {
            let info = pack::list().into_iter().find(|p| p.id == new.mascot);
            if let Some((_, art, phrases)) = info.and_then(|info| self.load_or_warn(&info)) {
                self.show_mascot(art, phrases);
            }
        }
        if new.size != old.size {
            self.apply_size(new.size);
        }
        self.mascot.set_speed(new.speed as f32);
        if let Some(b) = self.buddy.as_mut() {
            b.mascot.set_speed(new.speed as f32);
        }
        if new.buddy != old.buddy {
            self.set_buddy(&new.buddy);
        }
        if new.pc_mood != old.pc_mood {
            // Muda o limite: recomeça a contar do zero (e desligado, acalma na hora).
            self.meter.reset();
            self.mascot.set_agitated(false);
            self.rendered = None;
            self.present();
        }
        if new.accessories != old.accessories {
            self.update_hat();
        }
        if new.chat_hotkey != old.chat_hotkey {
            self.sync_hotkey();
        }
        if new.theme != old.theme {
            apply_theme(new.theme);
        }
        if new.language != old.language {
            lang::set(new.language);
            self.reload_phrases();
        }
        self.companion.set_settings(new.companion.clone());
        self.pending_warnings.extend(config::sync_autostart(draft.autostart, config::autostart_enabled(), config::set_autostart));
        // Sempre: o "Testar" pode ter liberado algo que não foi salvo.
        permissions::sync(self.hwnd, &old.plugins, &new.plugins);
        if new.plugins != old.plugins {
            self.load_plugins();
        }
    }

    unsafe fn save_state(&mut self) {
        self.last_save = self.secs();
        let result = config::write_state(&self.companion.save_string());
        self.pending_warnings.extend(config::state_save_warning(result, &mut self.state_warning_shown));
    }

    // --- PC pesado --------------------------------------------------------

    /// Lê o uso do PC e muda o humor dele quando o PC fica pesado (ou alivia).
    unsafe fn check_load(&mut self, secs: u64) {
        if self.config.pc_mood == resources::Sensitivity::Off {
            return;
        }
        let Some(load) = self.meter.sample() else { return };
        let Some(heavy) = self.meter.feed(load, self.config.pc_mood) else { return };
        self.mascot.set_agitated(heavy);
        self.rendered = None;
        // Fora da tela, longe do PC ou em silêncio: só muda o jeito, sem falar.
        let quiet = !self.visible() || self.companion.away() || self.companion.silenced(secs) || self.meeting;
        if heavy {
            let recent = self.heavy_said.is_some_and(|t| secs < t + HEAVY_QUIET_SECS);
            if !quiet && !recent && self.bubble.topic.is_none() {
                self.heavy_said = Some(secs);
                self.owes_relief = true;
                let line = self.phrases.pick(Topic::Heavy, &mut self.rng).to_string();
                let mut text = self.companion.fill(&line, &self.art.name);
                if self.config.pc_helper {
                    text = format!("{text} {}", tr("(Me dá um petisco que eu ajudo!)"));
                }
                self.speak(Topic::Heavy, Some(text));
            }
        } else if std::mem::take(&mut self.owes_relief) && !quiet && self.bubble.topic.is_none() {
            self.mascot.cheer();
            self.say(Topic::Relieved);
        }
    }

    /// Mede (numa thread, ~1 s) os programas que mais pesam; a lista volta em `WM_HOGS`.
    unsafe fn request_hogs(&mut self) {
        if self.hogs_busy {
            return;
        }
        self.hogs_busy = true;
        let (hwnd, by_cpu) = (self.hwnd as isize, self.meter.by_cpu);
        std::thread::spawn(move || mailbox::post(hwnd as HWND, WM_HOGS, resources::measure(by_cpu)));
    }

    /// Você escolheu o que fazer com um programa da lista (`close` = fechar, senão deixar mais leve).
    unsafe fn on_hog_chosen(&mut self, hog: &resources::Hog, close: bool) {
        let done = if close { resources::close(hog) } else { resources::lighten(hog) };
        let text = match (done, close) {
            (0, _) => fill(tr("Não consegui mexer em {} (é protegido ou roda como administrador)."), &[&hog.name]),
            (_, true) => fill(tr("Nhac! Pedi para {} fechar. Se ele perguntar algo, é com você!"), &[&hog.name]),
            (_, false) => fill(tr("Pronto! {} agora roda com menos prioridade."), &[&hog.name]),
        };
        if done > 0 {
            self.mascot.eat();
        }
        self.speak(Topic::App, Some(text));
    }

    // --- brincadeiras -----------------------------------------------------

    unsafe fn spawn_toy(&mut self, kind: Kind) {
        self.remove_toy();
        let (size, b, scale) = (self.mascot.size(), self.bounds, self.scale as f32);
        let center = self.mascot.x + size / 2.0;
        // Aparece do lado com mais espaço, um pouco acima do chão.
        let dir = if center - b.left > b.right - center { -1.0 } else { 1.0 };
        let x = (center + dir * size * 3.0 - size / 2.0).clamp(b.left, (b.right - size).max(b.left));
        let mut prop = Prop::new(kind, x, b.floor - size * 4.0, scale);
        prop.calm = !win::animations_enabled();
        let k = scale / 4.0;
        if kind == Kind::Ball {
            prop.throw(dir * 350.0 * k, -300.0 * k);
        }
        let px = SPRITE as i32 * self.scale;
        let until = self.secs() + if kind == Kind::Ball { 90 } else { 60 };
        let canvas = Canvas::new(px, px);
        self.toy = Some(Toy { prop, bounds: b, canvas, rendered: None, shown_at: (i32::MIN, 0), kicks: 0, until });
        self.present_toy();
        ShowWindow(self.prop_hwnd, SW_SHOWNOACTIVATE);
        self.hide_bubble();
        self.mascot.set_target(Some(x + size / 2.0));
        if let Some(b) = self.buddy.as_mut() {
            b.stop_visiting();
            b.mascot.set_target(Some(x + size / 2.0));
        }
        self.present();
        self.sync_timer();
    }

    unsafe fn remove_toy(&mut self) {
        if self.toy.take().is_some() {
            ShowWindow(self.prop_hwnd, SW_HIDE);
            self.mascot.set_target(None);
            if let Some(b) = self.buddy.as_mut() {
                b.mascot.set_target(None);
            }
            if matches!(self.press, Some(Press { what: Grab::Toy, .. })) {
                self.press = None;
                self.needs_release = true;
            }
            self.sync_timer();
        }
    }

    /// Um mascote (o principal ou o amigo, `buddy`) alcançou o objeto.
    /// O amigo chegou perto: se o principal está dormindo, cochila junto; senão os
    /// dois comemoram e, às vezes, o principal cumprimenta o amigo.
    unsafe fn on_friend(&mut self) {
        let Some(b) = self.buddy.as_mut() else { return };
        if self.mascot.sleeping() {
            b.mascot.nap();
            return;
        }
        b.mascot.cheer();
        self.mascot.cheer();
        let name = b.art.name.clone();
        let quiet = self.companion.silenced(self.secs()) || self.bubble.topic.is_some();
        if !quiet && self.rng.range(0, 100) < 35 {
            let line = self.phrases.pick(Topic::Friend, &mut self.rng).replace("{amigo}", &name);
            let text = self.companion.fill(&line, &self.art.name);
            self.speak(Topic::Friend, Some(text));
        }
    }

    unsafe fn on_arrive(&mut self, buddy: bool) {
        let Some(toy) = self.toy.as_ref() else { return };
        let held = toy.prop.held;
        let (kind, on_floor, prop_y, prop_center, floor) =
            (toy.prop.kind, toy.prop.on_floor(&toy.bounds), toy.prop.y, toy.prop.center_x(), toy.bounds.floor);
        let body = self.body_mut(buddy);
        if held {
            body.hop(); // pulando para pegar da sua mão
            return;
        }
        let size = body.size();
        let low = prop_y + size >= floor - size * 0.6;
        let side = (prop_center - (body.x + size / 2.0)).signum();
        match kind {
            Kind::Food if on_floor => {
                self.remove_toy();
                self.body_mut(buddy).eat();
                // Dividem o petisco: o outro, se estiver pertinho e acordado, ganha um pedaço.
                if let Some(b) = self.buddy.as_mut() {
                    let (eater, other) = if buddy { (&b.mascot, &mut self.mascot) } else { (&self.mascot, &mut b.mascot) };
                    let near = (eater.x - other.x).abs() < eater.size() * 3.0;
                    if near && other.grounded() && !other.sleeping() {
                        other.eat();
                    }
                }
                self.companion.on_fed(self.secs());
                if self.meter.heavy && self.config.pc_helper {
                    // PC pesado: o petisco vira energia para ele caçar o que está pesando.
                    self.speak(Topic::App, Some(tr("Nhac! Energia! Deixa eu ver o que está pesando...").into()));
                    self.request_hogs();
                } else if !buddy {
                    self.say(Topic::Yummy); // quem fala é o principal
                }
            }
            Kind::Ball if low => {
                let dir = if side == 0.0 { 1.0 } else { side };
                let k = self.scale as f32 / 4.0;
                let (vx, vy) = (self.rng.range(500, 950) as f32, self.rng.range(350, 750) as f32);
                if let Some(toy) = self.toy.as_mut() {
                    toy.prop.throw(dir * vx * k, -vy * k);
                    toy.kicks += 1;
                }
                self.body_mut(buddy).hop();
            }
            _ => {}
        }
    }

    unsafe fn check_toy_done(&mut self, secs: u64) {
        let Some(toy) = &self.toy else { return };
        let tired = toy.prop.kind == Kind::Ball && toy.kicks >= 10 && toy.prop.resting(&toy.bounds);
        if toy.prop.held || (secs < toy.until && !tired) {
            return;
        }
        let ball = toy.prop.kind == Kind::Ball;
        self.remove_toy();
        if ball {
            self.companion.on_played();
            self.mascot.wake_happy();
            self.say(Topic::BallDone);
        }
    }

    // --- fala -------------------------------------------------------------

    unsafe fn say(&mut self, topic: Topic) {
        self.speak(topic, None);
    }

    /// Lembrete `i` da configuração: os embutidos usam as falas do mascote, os seus o seu texto.
    unsafe fn remind(&mut self, i: usize) {
        let Some(r) = self.config.companion.reminders.get(i) else { return };
        match r.kind.topic() {
            // Olhos e alongar: o balão convida para a pausa guiada.
            Some(topic @ (Topic::Eyes | Topic::Stretch)) => {
                let line = self.phrases.pick(topic, &mut self.rng).to_string();
                let text = format!("{} {}", self.companion.fill(&line, &self.art.name), tr("(Clique e eu te guio!)"));
                self.speak(topic, Some(text));
            }
            Some(topic) => self.say(topic),
            None => self.speak(Topic::Reminder, Some(r.kind.label().to_string())),
        }
    }

    unsafe fn start_guide(&mut self, kind: guide::Kind) {
        let g = guide::Guide::new(kind);
        let text = g.text();
        self.guide = Some(g);
        self.speak(Topic::Guide, Some(text));
        SetTimer(self.hwnd, TIMER_GUIDE, 1000, None);
    }

    unsafe fn on_guide_tick(&mut self) {
        let Some(g) = self.guide.as_mut() else {
            KillTimer(self.hwnd, TIMER_GUIDE);
            return;
        };
        if g.tick() {
            let text = g.text();
            self.speak(Topic::Guide, Some(text));
            return;
        }
        // Terminou: conta como lembrete atendido.
        let topic = if g.kind == guide::Kind::Eyes { Topic::Eyes } else { Topic::Stretch };
        self.stop_guide();
        self.hide_bubble();
        if let Some(reply) = self.companion.on_ack(topic) {
            self.say(reply);
        }
    }

    unsafe fn stop_guide(&mut self) {
        self.guide = None;
        KillTimer(self.hwnd, TIMER_GUIDE);
    }

    /// Mostra o balão com uma fala sorteada do tópico (ou com `text`, se vier).
    unsafe fn speak(&mut self, topic: Topic, text: Option<String>) {
        if self.user_hidden {
            return;
        }
        // Não interrompe: espera pousar, sair da tela cheia e você dar uma pausa na digitação.
        let interrupting = topic != Topic::Chat && (self.meeting || self.typing_now());
        // Uma resposta da conversa na tela não é coberta por um aviso.
        let answering = !matches!(topic, Topic::Chat | Topic::Guide) && self.bubble.topic == Some(Topic::Chat);
        if self.busy_hidden || !self.mascot.grounded() || self.press.is_some() || interrupting || answering {
            self.pending = Some((topic, text));
            return;
        }
        let text = match text {
            Some(text) => text,
            None => {
                let line = self.phrases.pick(topic, &mut self.rng);
                self.companion.fill(line, &self.art.name)
            }
        };
        self.mascot.talk();
        self.present();
        let size = self.mascot.size();
        // A ponta do balão encosta no topo da cabeça.
        let mut anchor = ((self.mascot.x + size / 2.0) as i32, (self.mascot.y + self.scale as f32 * 2.0) as i32);
        // Com a caixinha de conversa aberta, o balão sobe para ficar acima dela.
        if let Some(input) = chat::input_rect() {
            anchor.1 = anchor.1.min(input.top - 2);
        }
        let ms = self.bubble.show(&text, topic, anchor, &self.bounds, self.dpi);
        SetTimer(self.hwnd, TIMER_BUBBLE, ms, None);
        self.sync_timer();
    }

    unsafe fn hide_bubble(&mut self) {
        KillTimer(self.hwnd, TIMER_BUBBLE);
        self.bubble.hide();
        self.mascot.quiet();
    }

    unsafe fn on_bubble_click(&mut self) {
        let topic = self.bubble.topic;
        self.hide_bubble();
        match topic {
            // Clique durante a pausa guiada: encerra.
            Some(Topic::Guide) => self.stop_guide(),
            Some(Topic::Eyes) => self.start_guide(guide::Kind::Eyes),
            Some(Topic::Stretch) => self.start_guide(guide::Kind::Stretch),
            // "O PC tá pesado": clicar no balão também pede a lista.
            Some(Topic::Heavy) if self.config.pc_helper => self.request_hogs(),
            _ => {
                if let Some(reply) = topic.and_then(|t| self.companion.on_ack(t)) {
                    self.say(reply);
                }
            }
        }
    }

    // --- mouse (mascote e objeto) -------------------------------------------

    unsafe fn on_press(&mut self, what: Grab) {
        let origin = match (what, &self.toy, &self.buddy) {
            (Grab::Toy, Some(toy), _) => (toy.prop.x, toy.prop.y),
            (Grab::Buddy, _, Some(b)) => (b.mascot.x, b.mascot.y),
            (Grab::Mascot, ..) => (self.mascot.x, self.mascot.y),
            _ => return,
        };
        let p = cursor();
        SetCapture(match what {
            Grab::Toy => self.prop_hwnd,
            Grab::Buddy => self.buddy_hwnd,
            Grab::Mascot => self.hwnd,
        });
        self.press = Some(Press {
            what,
            start: p,
            grab: POINT { x: p.x - origin.0.round() as i32, y: p.y - origin.1.round() as i32 },
            dragging: false,
            last: (p.x as f32, p.y as f32, Instant::now()),
            vel: (0.0, 0.0),
        });
    }

    unsafe fn on_drag(&mut self) {
        let Some(press) = self.press.as_mut() else { return };
        let p = cursor();
        if !press.dragging {
            if (p.x - press.start.x).abs() < 5 && (p.y - press.start.y).abs() < 5 {
                return;
            }
            press.dragging = true;
            if press.what == Grab::Mascot {
                self.mascot.grab();
                KillTimer(self.hwnd, TIMER_BUBBLE);
                self.bubble.hide();
                self.mascot.quiet();
            }
            if let (Grab::Buddy, Some(b)) = (press.what, self.buddy.as_mut()) {
                b.stop_visiting();
                b.mascot.grab();
            }
        }
        let now = Instant::now();
        let dt = now.duration_since(press.last.2).as_secs_f32();
        if dt > 0.001 {
            let vx = (p.x as f32 - press.last.0) / dt;
            let vy = (p.y as f32 - press.last.1) / dt;
            press.vel = (press.vel.0 * 0.4 + vx * 0.6, press.vel.1 * 0.4 + vy * 0.6);
            press.last = (p.x as f32, p.y as f32, now);
        }
        let pos = ((p.x - press.grab.x) as f32, (p.y - press.grab.y) as f32);
        match press.what {
            Grab::Mascot => {
                (self.mascot.x, self.mascot.y) = pos;
                self.present();
            }
            Grab::Toy => {
                if let Some(toy) = self.toy.as_mut() {
                    toy.prop.held = true;
                    (toy.prop.x, toy.prop.y) = pos;
                }
                self.present_toy();
            }
            Grab::Buddy => {
                if let Some(b) = self.buddy.as_mut() {
                    (b.mascot.x, b.mascot.y) = pos;
                    b.present(self.hat);
                }
            }
        }
        self.sync_timer();
    }

    /// Retorna `true` se havia um clique em andamento (e a captura deve ser liberada).
    unsafe fn on_release(&mut self) -> bool {
        let Some(press) = self.press.take() else { return false };
        // Se o mouse parou antes de soltar, não arremessa.
        let still = press.last.2.elapsed().as_millis() > 80;
        let vel = if still { (0.0, 0.0) } else { press.vel };
        match (press.what, press.dragging) {
            (Grab::Mascot, true) => self.drop_mascot(vel.0, vel.1),
            (Grab::Toy, true) => self.drop_toy(vel.0, vel.1),
            (Grab::Buddy, true) => self.drop_buddy(vel.0, vel.1),
            (Grab::Buddy, false) => {
                // Carinho no amigo também conta no afeto (ele não fala).
                if let Some(b) = self.buddy.as_mut() {
                    b.mascot.pet();
                }
                self.companion.on_pet(self.secs(), 100);
                self.sync_timer();
            }
            (Grab::Mascot, false) => {
                self.mascot.pet();
                let roll = self.rng.range(0, 100);
                match self.companion.on_pet(self.secs(), roll) {
                    Some(topic) => self.say(topic),
                    None => {
                        self.hide_bubble();
                        self.present();
                        self.sync_timer();
                    }
                }
            }
            (Grab::Toy, false) => {
                // Clique na bolinha: um tapinha para cima.
                if let Some(toy) = self.toy.as_mut().filter(|t| t.prop.kind == Kind::Ball) {
                    let k = self.scale as f32 / 4.0;
                    let side = self.rng.range(0, 400) as f32 - 200.0;
                    toy.prop.throw(side * k, -700.0 * k);
                }
                self.sync_timer();
            }
        }
        true
    }

    unsafe fn on_capture_lost(&mut self) {
        if let Some(press) = self.press.take() {
            match (press.what, press.dragging) {
                (Grab::Mascot, true) => self.drop_mascot(0.0, 0.0),
                (Grab::Toy, true) => self.drop_toy(0.0, 0.0),
                (Grab::Buddy, true) => self.drop_buddy(0.0, 0.0),
                _ => {}
            }
        }
    }

    unsafe fn drop_buddy(&mut self, vx: f32, vy: f32) {
        if let Some(b) = self.buddy.as_mut() {
            b.mascot.release(vx, vy);
        }
        self.last_tick = Instant::now();
        self.sync_timer();
    }

    unsafe fn drop_mascot(&mut self, vx: f32, vy: f32) {
        self.refresh_bounds();
        self.mascot.release(vx, vy);
        self.last_tick = Instant::now();
        self.present();
        self.sync_timer();
    }

    unsafe fn drop_toy(&mut self, vx: f32, vy: f32) {
        if let Some(toy) = self.toy.as_mut() {
            let half = toy.canvas.width / 2;
            toy.bounds = bounds_at(POINT { x: toy.prop.x as i32 + half, y: toy.prop.y as i32 + half });
            toy.prop.throw(vx, vy);
        }
        self.sync_timer();
    }

    /// Dica do ícone da bandeja: nome e corações de afeto.
    fn tip(&self) -> String {
        let full = self.companion.hearts() as usize;
        let thinking = if self.delivery.thinking() { format!("  {}", tr("pensando…")) } else { String::new() };
        format!("{}  {}{}{thinking}", self.art.name, "♥".repeat(full), "♡".repeat(5 - full))
    }

    unsafe fn shutdown(&mut self) {
        self.pending_warnings.close(false);
        for id in [TIMER_ANIM, TIMER_WATCH, TIMER_BUBBLE, TIMER_PROP, TIMER_SENSE, TIMER_GUIDE] {
            KillTimer(self.hwnd, id);
        }
        self.save_state();
        // A falha fica na fila e em exit_problem; não é tratada como persistida.
        let _ = self.pending_warnings.persist();
        self.tray.remove();
    }
}

unsafe fn app_rc(hwnd: HWND) -> Option<Rc<RefCell<App>>> {
    win::window_state::<App>(hwnd)
}

/// Executa efeitos Win32 que podem reentrar (`ReleaseCapture`, `MessageBoxW`) sem nenhum borrow ativo.
unsafe fn flush(rc: &Rc<RefCell<App>>) {
    let release = match rc.try_borrow_mut() {
        Ok(mut app) => std::mem::take(&mut app.needs_release),
        Err(_) => return,
    };
    if release {
        ReleaseCapture();
    }
    loop {
        let warning = match rc.try_borrow_mut() {
            Ok(mut app) => {
                if app.pending_warnings.is_closing() {
                    let _ = app.pending_warnings.persist();
                    return;
                }
                app.pending_warnings.begin_display()
            }
            Err(_) => return,
        };
        let Some(warning) = warning else { return };
        // Não retire da fila antes do diálogo: ele pode receber o logoff enquanto aberto.
        let displayed = MessageBoxW(null_mut(), w(&warning).as_ptr(), w("!StayAlone").as_ptr(), MB_ICONWARNING) == IDOK;
        if let Ok(mut app) = rc.try_borrow_mut() {
            if let Err(error) = app.pending_warnings.finish_display(displayed) {
                app.pending_warnings.push(error);
            }
        }
        if !displayed { return; }
    }
}

/// Liga o tema claro ou escuro das janelas desenhadas pelo app.
unsafe fn apply_theme(theme: config::Theme) {
    let dark = theme::resolve(theme);
    theme::set_dark(dark);
    ui::allow_dark_mode(dark);
}

/// Hoje, para a memória e a conversa: "28/09, domingo".
fn today() -> String {
    const WEEKDAYS: [&str; 7] = ["domingo", "segunda", "terça", "quarta", "quinta", "sexta", "sábado"];
    const WEEKDAYS_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let (day, _, weekday) = unsafe { clock() };
    let names = if lang::is_english() { WEEKDAYS_EN } else { WEEKDAYS };
    format!("{:02}/{:02}, {}", day % 100, day / 100 % 100, names[weekday as usize % 7])
}

/// Sprite parado de um mascote (0xAARRGGBB), para o painel.
fn idle_pixels(art: &Art) -> Vec<u32> {
    art.pixels(Frame::Idle)
}

/// Abre o painel do mascote (clique direito nele ou no ícone da bandeja).
unsafe fn open_flyout(hwnd: HWND) {
    let Some(rc) = app_rc(hwnd) else { return };
    let model = {
        let Ok(app) = rc.try_borrow() else { return };
        let packs = pack::list();
        let mascots = packs
            .iter()
            .map(|info| {
                let pixels = if info.id == app.config.mascot {
                    idle_pixels(&app.art)
                } else {
                    pack::load(info).map_or_else(|_| vec![0; PIXELS], |p| idle_pixels(&p.art))
                };
                Choice { name: info.name.clone(), pixels }
            })
            .collect();
        let secs = app.secs();
        flyout::Model {
            name: app.art.name.clone(),
            pixels: idle_pixels(&app.art),
            hearts: app.companion.hearts(),
            stats: app.companion.fill(tr("Hoje: {juntos} juntos · {pausas}"), &app.art.name),
            mascots,
            current: packs.iter().position(|p| p.id == app.config.mascot).unwrap_or(usize::MAX),
            sizes: Size::ALL.map(Size::short),
            size: Size::ALL.iter().position(|s| *s == app.config.size).unwrap_or(0),
            ball_out: app.toy.as_ref().is_some_and(|t| t.prop.kind == Kind::Ball),
            pomodoro: app.companion.pomodoro_active(),
            silenced: app.companion.silenced(secs),
            hidden: app.user_hidden,
            reminders_on: app.config.companion.reminders.iter().filter(|r| r.on).count(),
            water: app.companion.stats.water,
            water_goal: app.companion.settings.water_goal,
        }
    };
    flyout::open(hwnd, model, cursor());
}

/// Menu com os programas que mais pesam: para cada um, fechar ou deixar mais leve.
/// O menu bombeia mensagens enquanto está aberto: não segura borrow do App.
unsafe fn show_hogs(hwnd: HWND, hogs: Vec<resources::Hog>) {
    let Some(rc) = app_rc(hwnd) else { return };
    let at = {
        let Ok(mut app) = rc.try_borrow_mut() else { return };
        app.hogs_busy = false;
        if hogs.is_empty() {
            app.speak(Topic::App, Some(tr("Não achei nenhum programa seu pesando. Deve ser o próprio Windows trabalhando.").into()));
            None
        } else {
            let size = app.mascot.size();
            let at = POINT { x: (app.mascot.x + size / 2.0) as i32, y: app.mascot.y as i32 };
            app.hide_bubble();
            Some(at)
        }
    };
    flush(&rc);
    let Some(at) = at else { return };
    const CLOSE: usize = 100;
    const LIGHTEN: usize = 200;
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w(tr("O que está pesando agora:")).as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    for (i, hog) in hogs.iter().enumerate() {
        let sub = CreatePopupMenu();
        AppendMenuW(sub, MF_STRING, CLOSE + i, w(tr("Fechar (como clicar no X)")).as_ptr());
        AppendMenuW(sub, MF_STRING, LIGHTEN + i, w(tr("Deixar mais leve (menos prioridade)")).as_ptr());
        AppendMenuW(menu, MF_POPUP, sub as usize, w(&hog.label()).as_ptr());
    }
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, 1, w(tr("Deixa quieto")).as_ptr());
    // Sem isto o menu não fecha ao clicar fora.
    SetForegroundWindow(hwnd);
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_CENTERALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON;
    let chosen = TrackPopupMenu(menu, flags, at.x, at.y, 0, hwnd, null()) as usize;
    DestroyMenu(menu); // leva os submenus junto
    if let Ok(mut app) = rc.try_borrow_mut() {
        match chosen {
            c if (CLOSE..CLOSE + hogs.len()).contains(&c) => app.on_hog_chosen(&hogs[c - CLOSE], true),
            c if (LIGHTEN..LIGHTEN + hogs.len()).contains(&c) => app.on_hog_chosen(&hogs[c - LIGHTEN], false),
            _ => {}
        }
    }
    flush(&rc);
}

enum Deferred {
    Settings(Config, HICON, Page),
    Chat(String, i32, i32, RECT, u32),
}

/// Executa uma escolha do painel (ou da linha de comando, via `WM_REMOTE`).
unsafe fn run_action(hwnd: HWND, action: Action) {
    if matches!(action, Action::Quit) {
        DestroyWindow(hwnd);
        return;
    }
    let Some(rc) = app_rc(hwnd) else { return };
    let deferred = {
        let Ok(mut app) = rc.try_borrow_mut() else { return };
        let secs = app.secs();
        let silenced = app.companion.silenced(secs);
        let ball_out = app.toy.as_ref().is_some_and(|t| t.prop.kind == Kind::Ball);
        match action {
            Action::Hide => {
                app.toggle_hidden();
                None
            }
            Action::Summary => {
                app.companion.stats.summary_shown = true;
                app.say(Topic::Summary);
                None
            }
            Action::Water => {
                if app.bubble.topic == Some(Topic::Water) {
                    app.hide_bubble(); // o lembrete que estava na tela já foi atendido
                }
                let reply = app.companion.drank_water();
                app.say(reply);
                None
            }
            Action::Pomodoro if app.companion.pomodoro_active() => {
                app.companion.stop_pomodoro();
                None
            }
            Action::Pomodoro => {
                app.companion.start_pomodoro(secs);
                app.say(Topic::PomodoroStart);
                None
            }
            Action::Silence if silenced => {
                app.companion.unsilence();
                None
            }
            Action::Silence => {
                app.companion.silence(secs);
                app.say(Topic::Silence);
                None
            }
            // PC pesado com a ajuda ligada: ele sempre aceita (o petisco é o jeito de pedir ajuda).
            Action::Feed if app.companion.hungry(secs) || (app.meter.heavy && app.config.pc_helper) => {
                app.spawn_toy(Kind::Food);
                None
            }
            Action::Feed => {
                app.say(Topic::Full);
                None
            }
            Action::Ball if ball_out => {
                app.remove_toy();
                None
            }
            Action::Ball => {
                app.spawn_toy(Kind::Ball);
                None
            }
            // Sem plugin de conversa ligado: leva direto para onde se liga um.
            Action::Chat if app.chat_plugin.is_none() => Some(Deferred::Settings(app.config.clone(), app.app_icon, Page::Plugins)),
            Action::Chat => {
                let (placeholder, center, bottom, work, dpi) = app.prepare_chat();
                Some(Deferred::Chat(placeholder, center, bottom, work, dpi))
            }
            Action::Mascot(i) => {
                if let Some(info) = pack::list().get(i) {
                    app.set_mascot(info);
                }
                None
            }
            Action::Size(i) => {
                if let Some(&size) = Size::ALL.get(i) {
                    app.set_size(size);
                }
                None
            }
            Action::Settings | Action::MoreMascots => Some(Deferred::Settings(app.config.clone(), app.app_icon, Page::General)),
            Action::Reminders => Some(Deferred::Settings(app.config.clone(), app.app_icon, Page::Reminders)),
            Action::NewMascot => Some(Deferred::Settings(app.config.clone(), app.app_icon, Page::Maker)),
            Action::Quit => None,
        }
    };
    flush(&rc);
    match deferred {
        Some(Deferred::Settings(config, icon, page)) => settings::open(hwnd, &config, icon, page),
        Some(Deferred::Chat(placeholder, center, bottom, work, dpi)) => chat::open(hwnd, &placeholder, center, bottom, work, dpi),
        None => {}
    }
}

/// A janela do objeto só repassa o mouse para a janela do mascote.
unsafe extern "system" fn prop_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CAPTURECHANGED => {
            let owner = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HWND;
            SendMessageW(owner, WM_PROP_MOUSE, msg as WPARAM, 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Estes podem abrir janelas/diálogos que bombeiam mensagens ou destruir `hwnd`: não seguram borrow.
    match msg {
        WM_NCDESTROY => {
            win::take_window_state::<App>(hwnd);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_DESTROY => {
            UnregisterHotKey(hwnd, HOTKEY_CHAT);
            if let Some(rc) = app_rc(hwnd) {
                if let Ok(mut app) = rc.try_borrow_mut() {
                    app.shutdown();
                }
            }
            permissions::wait();
            // O worker pode ter postado falhas enquanto a UI esperava por ele.
            if let Some(rc) = app_rc(hwnd) {
                if let Ok(mut app) = rc.try_borrow_mut() {
                    while let Some(problems) = mailbox::take::<Vec<String>>(hwnd, permissions::WM_PERMISSIONS) {
                        app.pending_warnings.push(problems.join("\n\n"));
                    }
                    let _ = app.pending_warnings.persist();
                }
            }
            PostQuitMessage(0);
            return 0;
        }
        WM_ENDSESSION if wp != 0 => {
            if let Some(rc) = app_rc(hwnd) {
                if let Ok(mut app) = rc.try_borrow_mut() {
                    app.pending_warnings.close(true);
                    app.shutdown();
                }
            }
            return 0; // Não abre caixas de mensagem durante logoff/desligamento.
        }
        WM_RBUTTONUP => {
            open_flyout(hwnd);
            return 0;
        }
        WM_BUDDY_MOUSE if wp as u32 == WM_RBUTTONUP => {
            open_flyout(hwnd);
            return 0;
        }
        // Clique (esquerdo ou direito) no ícone da bandeja abre o painel.
        // Clique no aviso "a resposta chegou": mostra o mascote.
        WM_TRAY if lp as u32 == NIN_BALLOONUSERCLICK => {
            if let Some(rc) = app_rc(hwnd) {
                if let Ok(mut app) = rc.try_borrow_mut() {
                    if app.user_hidden {
                        app.toggle_hidden();
                    }
                    app.deliver_chat();
                }
            }
            return 0;
        }
        WM_TRAY if matches!(lp as u32, WM_LBUTTONUP | WM_RBUTTONUP | WM_CONTEXTMENU) => {
            SetForegroundWindow(hwnd);
            open_flyout(hwnd);
            return 0;
        }
        WM_REMOTE => {
            if let Some(&(_, action)) = COMMANDS.get(wp) {
                run_action(hwnd, action);
            }
            return 0;
        }
        WM_FLYOUT_ACTION => {
            if let Some(action) = mailbox::take::<Action>(hwnd, msg) {
                run_action(hwnd, action);
            }
            return 0;
        }
        WM_HOTKEY if wp as i32 == HOTKEY_CHAT => {
            run_action(hwnd, Action::Chat);
            return 0;
        }
        WM_HOGS => {
            if let Some(hogs) = mailbox::take::<Vec<resources::Hog>>(hwnd, msg) {
                show_hogs(hwnd, hogs);
            }
            return 0;
        }
        _ => {}
    }

    let Some(rc) = app_rc(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let handled = match rc.try_borrow_mut() {
        Ok(mut app) => match msg {
            WM_TIMER => {
                match wp {
                    TIMER_ANIM => app.on_tick(),
                    TIMER_WATCH => app.on_watch(),
                    TIMER_BUBBLE => app.hide_bubble(),
                    TIMER_PROP => app.on_prop_tick(),
                    TIMER_SENSE => app.on_sense(),
                    TIMER_GUIDE => app.on_guide_tick(),
                    _ => {}
                }
                true
            }
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
            WM_LBUTTONDOWN => {
                app.on_press(Grab::Mascot);
                true
            }
            WM_MOUSEMOVE => {
                app.on_drag();
                true
            }
            WM_LBUTTONUP => {
                if app.on_release() {
                    app.needs_release = true;
                }
                true
            }
            WM_CAPTURECHANGED => {
                app.on_capture_lost();
                true
            }
            WM_BUDDY_MOUSE => {
                match wp as u32 {
                    WM_LBUTTONDOWN => app.on_press(Grab::Buddy),
                    WM_MOUSEMOVE => app.on_drag(),
                    WM_LBUTTONUP => {
                        if app.on_release() {
                            app.needs_release = true;
                        }
                    }
                    WM_CAPTURECHANGED => app.on_capture_lost(),
                    _ => {}
                }
                true
            }
            WM_PROP_MOUSE => {
                match wp as u32 {
                    WM_LBUTTONDOWN => app.on_press(Grab::Toy),
                    WM_MOUSEMOVE => app.on_drag(),
                    WM_LBUTTONUP => {
                        if app.on_release() {
                            app.needs_release = true;
                        }
                    }
                    WM_CAPTURECHANGED => app.on_capture_lost(),
                    _ => {}
                }
                true
            }
            WM_BUBBLE_CLICK => {
                app.on_bubble_click();
                true
            }
            // Dados vêm pelo `mailbox`: mensagem forjada por outro programa acha a caixa vazia.
            permissions::WM_PERMISSIONS => {
                if let Some(problems) = mailbox::take::<Vec<String>>(hwnd, msg) {
                    app.pending_warnings.push(problems.join("\n\n"));
                }
                true
            }
            WM_SETTINGS_APPLY => {
                if let Some(draft) = mailbox::take::<Draft>(hwnd, msg) {
                    app.apply_settings(&draft);
                }
                true
            }
            WM_MASCOT_SAVED => {
                let saved = mailbox::take::<String>(hwnd, msg).and_then(|id| pack::list().into_iter().find(|p| p.id == id));
                if let Some(info) = saved {
                    app.set_mascot(&info);
                }
                true
            }
            WM_CHAT_SEND => {
                if let Some(text) = mailbox::take::<String>(hwnd, msg) {
                    app.on_chat_send(text);
                }
                true
            }
            WM_WELCOME_MASCOT => {
                if let Some(id) = mailbox::take::<String>(hwnd, msg) {
                    if let Some(info) = pack::list().into_iter().find(|p| p.id == id && p.id != app.config.mascot) {
                        app.set_mascot(&info); // já aparece e diz "oi"
                    }
                }
                true
            }
            WM_WELCOME_DONE => {
                if let Some(choices) = mailbox::take::<welcome::Choices>(hwnd, msg) {
                    app.on_welcome(choices);
                }
                true
            }
            WM_PLUGIN_SAY => {
                if let Some((id, reply)) = mailbox::take::<(String, Reply)>(hwnd, msg) {
                    app.on_plugin_say(id, reply);
                }
                true
            }
            WM_CHAT_REPLY => {
                if let Some((id, reply)) = mailbox::take::<(u64, Reply)>(hwnd, msg) {
                    app.on_chat_reply(id, reply);
                }
                true
            }
            WM_DISPLAYCHANGE => {
                app.hide_bubble();
                app.on_display_change();
                true
            }
            WM_SETTINGCHANGE => {
                match win::setting_change_action(wp, SPI_SETWORKAREA) {
                    win::SettingChange::WorkArea => app.on_display_change(),
                    // Não desreferencia `lParam`: uma mensagem forjada de outro processo não pode derrubar o app.
                    win::SettingChange::Theme => {
                        if theme::resolve(app.config.theme) != theme::is_dark() {
                            apply_theme(app.config.theme);
                        }
                    }
                }
                true
            }
            m if m != 0 && m == app.taskbar_created => {
                app.tray.show(&app.tip()); // Explorer reiniciou
                true
            }
            _ => false,
        },
        Err(_) => return DefWindowProcW(hwnd, msg, wp, lp),
    };
    flush(&rc);
    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_non_empty(s: &str) -> Result<String, String> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            Err("vazio".into())
        } else {
            Ok(trimmed.to_string())
        }
    }

    #[test]
    fn portable_mode_controls_exe_dir_asset_override() {
        let dir = std::env::temp_dir().join("stayalone-portable-asset-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.txt");
        std::fs::write(&file, "custom").unwrap();

        // Normal mode ignores files beside the executable.
        let (val, warn) = load_asset_checked_in("sample.txt", "embedded", parse_non_empty, false, Some(&dir));
        assert_eq!(val, "embedded");
        assert!(warn.is_none());

        // Portable mode loads valid files beside the executable.
        let (val, warn) = load_asset_checked_in("sample.txt", "embedded", parse_non_empty, true, Some(&dir));
        assert_eq!(val, "custom");
        assert!(warn.is_none());

        // Portable mode falls back safely to embedded on invalid files.
        std::fs::write(&file, "   ").unwrap();
        let (val, warn) = load_asset_checked_in("sample.txt", "embedded", parse_non_empty, true, Some(&dir));
        assert_eq!(val, "embedded");
        assert!(warn.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
