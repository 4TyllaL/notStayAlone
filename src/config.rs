//! Configurações em %APPDATA%\StayAlone\config.ini e o "Iniciar com o Windows".

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock,
    },
};

use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_SUCCESS},
    Storage::FileSystem::{MoveFileExW, ReplaceFileW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
    System::Registry::*,
};

use crate::companion::{Reminder, ReminderKind, Settings};
use crate::{
    folders::Access,
    plugins::{Enabled, NATIVE_ID},
};
use crate::lang::{fill, tr};
use crate::resources::Sensitivity;
use crate::win::{clean_line, w};

/// Nenhum arquivo de texto do app (configurações, mods, falas) passa disso:
/// um arquivo gigante ou corrompido não consegue esgotar a memória.
pub const MAX_FILE: u64 = 256 * 1024;
/// Lembretes seus, no máximo — e o tamanho do texto de cada um.
pub const MAX_REMINDERS: usize = 50;
pub const MAX_REMINDER_TEXT: usize = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    Tiny,
    Small,
    Medium,
    Large,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Tiny, Size::Small, Size::Medium, Size::Large];

    /// Pixels de tela por pixel de sprite em 100% de escala (96 DPI).
    pub fn factor(self) -> i32 {
        match self {
            Size::Tiny => 2,
            Size::Small => 3,
            Size::Medium => 4,
            Size::Large => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Size::Tiny => tr("Extra pequeno"),
            Size::Small => tr("Pequeno"),
            Size::Medium => tr("Médio"),
            Size::Large => tr("Grande"),
        }
    }

    /// Rótulo curto, para o seletor do painel.
    pub fn short(self) -> &'static str {
        match self {
            Size::Tiny => "Mini",
            Size::Small => tr("P"),
            Size::Medium => "M",
            Size::Large => tr("G"),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Size::Tiny => "tiny",
            Size::Small => "small",
            Size::Medium => "medium",
            Size::Large => "large",
        }
    }
}

#[derive(Clone)]
pub struct Config {
    pub size: Size,
    /// Pixels de sprite por passo (1 a 4).
    pub speed: u32,
    /// Pasta/id do mascote escolhido.
    pub mascot: String,
    /// Plugins ligados (com a impressão digital que você aprovou).
    pub plugins: Vec<Enabled>,
    pub companion: Settings,
    /// Seu aniversário (dia, mês), para o mascote comemorar.
    pub birthday: Option<(u32, u32)>,
    /// Ficar quieto enquanto um programa de reunião está em primeiro plano
    /// (olha só o nome do programa, nunca o conteúdo).
    pub quiet_in_meetings: bool,
    /// Segundo mascote na tela (id do pacote; vazio = nenhum).
    pub buddy: String,
    /// O mascote lembra de coisas que você contou na conversa.
    pub memory: bool,
    pub theme: Theme,
    pub language: Language,
    /// Ctrl+Alt+M abre a conversa (atalho só dessa combinação, sem ler o teclado).
    pub chat_hotkey: bool,
    /// Acessórios de época (gorro no Natal, chapéu de bruxa no Halloween...).
    pub accessories: bool,
    /// Fica agitado quando o PC está pesado (e quão fácil).
    pub pc_mood: Sensitivity,
    /// Com o PC pesado, sugere o que fechar (sempre pergunta antes).
    pub pc_helper: bool,
}

/// Claro, escuro ou o mesmo do Windows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Auto,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Theme; 3] = [Theme::Auto, Theme::Light, Theme::Dark];

    pub fn key(self) -> &'static str {
        match self {
            Theme::Auto => "auto",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }
}

/// Idioma da interface: o do Windows, português ou inglês.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Auto,
    Portuguese,
    English,
}

impl Language {
    pub const ALL: [Language; 3] = [Language::Auto, Language::Portuguese, Language::English];

    pub fn key(self) -> &'static str {
        match self {
            Language::Auto => "auto",
            Language::Portuguese => "pt",
            Language::English => "en",
        }
    }
}

/// "25/12" → (25, 12), só datas que existem.
pub fn parse_birthday(text: &str) -> Option<(u32, u32)> {
    let (day, month) = text.trim().split_once('/')?;
    let (day, month) = (day.trim().parse::<u32>().ok()?, month.trim().parse::<u32>().ok()?);
    let days = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    (1..=12).contains(&month).then_some(())?;
    (1..=days[month as usize - 1]).contains(&day).then_some((day, month))
}

/// Chaves dos lembretes embutidos no config.ini, na ordem de `ReminderKind::BUILT_IN`.
const REMINDER_KEYS: [&str; 3] = ["water", "stretch", "eyes"];

static PORTABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ativa o modo portátil explicitamente (`--portable`), permitindo assets ao lado do `.exe`.
pub fn enable_portable() {
    PORTABLE.store(true, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_portable() -> bool {
    PORTABLE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Pasta raiz de dados do usuário: `%APPDATA%\StayAlone`.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("StayAlone"))
}

fn dir() -> Option<PathBuf> {
    data_dir()
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn lock_for(path: &Path) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let key = path.to_string_lossy().to_lowercase();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

fn unique_tmp_path(target: &Path) -> Result<PathBuf, String> {
    let parent = target.parent().ok_or_else(|| format!("caminho sem diretório pai: {}", target.display()))?;
    let name = target.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let pid = std::process::id();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!(".{name}.{pid}.{seq}.tmp")))
}

/// Substitui `target` por `tmp` usando APIs nativas do Windows:
/// - `ReplaceFileW` (flags = `0`; `REPLACEFILE_WRITE_THROUGH` não é suportado pelo Windows)
///   quando `target` já existe (preserva ACLs e evita janela sem arquivo);
/// - `MoveFileExW` com `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` quando `target`
///   ainda não existe.
///
/// Limitação: substituição atômica evita truncamento/leitura parcial do destino, mas **não**
/// equivale a garantia absoluta de durabilidade após queda de energia — isso depende do NTFS
/// e do cache de escrita do dispositivo de armazenamento.
fn replace_file_native(tmp: &Path, target: &Path) -> Result<(), String> {
    let tmp_w = w(&tmp.to_string_lossy());
    let target_w = w(&target.to_string_lossy());
    let ok = unsafe {
        if target.exists() {
            ReplaceFileW(target_w.as_ptr(), tmp_w.as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null())
        } else {
            MoveFileExW(tmp_w.as_ptr(), target_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
        }
    };
    if ok != 0 {
        Ok(())
    } else {
        let code = unsafe { GetLastError() };
        let detail = match code {
            5 => crate::lang::tr("acesso negado"),
            32 => crate::lang::tr("arquivo em uso por outro processo"),
            87 => crate::lang::tr("parâmetro inválido ao substituir arquivo"),
            _ => crate::lang::tr("falha ao substituir arquivo"),
        };
        Err(crate::lang::fill(crate::lang::tr("{} (erro {}): {}"), &[&detail, &code, &target.display()]))
    }
}

fn write_atomic_with<F>(path: &Path, bytes: &[u8], replace: F) -> Result<(), String>
where
    F: FnOnce(&Path, &Path) -> Result<(), String>,
{
    let path_lock = lock_for(path);
    let _guard = path_lock.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = unique_tmp_path(path)?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| crate::lang::fill(crate::lang::tr("não consegui criar arquivo temporário ({})"), &[&e]))?;
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(crate::lang::fill(crate::lang::tr("não consegui gravar arquivo ({})"), &[&e]));
    }
    drop(file);
    if let Err(e) = replace(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Copia `path` para o primeiro nome livre (`.bak`, `.bak2`...): cópia antiga não é apagada.
fn backup(path: &Path) -> Result<(), String> {
    // Confere se dá para ler e copia os bytes como estão.
    if read_user_text(path)?.is_none() {
        return Ok(());
    }
    let bytes = fs::read(path).map_err(|e| fill(tr("o Windows não deixou ler ({})"), &[&e]))?;
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    let mut copy = PathBuf::from(&name);
    let mut n = 1;
    while copy.try_exists().unwrap_or(true) {
        n += 1;
        if n > 99 {
            return Err(tr("há cópias antigas demais; apague alguns arquivos .bak").into());
        }
        let mut next = name.clone();
        next.push(n.to_string());
        copy = PathBuf::from(next);
    }
    write_atomic(&copy, &bytes)
}

/// Grava `bytes` em `path` de forma atômica (arquivo temporário no mesmo diretório + `sync_all` + substituição Windows).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic_with(path, bytes, replace_file_native)
}

/// Lê um arquivo de texto de até `MAX_FILE` bytes (maior que isso é ignorado).
pub fn read_file(path: &Path) -> Option<String> {
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FILE {
        return None;
    }
    String::from_utf8(bytes).ok()
}

// --- arquivos que não podem ser perdidos (config.ini, chat.ini, state.ini, memoria.txt) ----
//
// "Não existe" vale o padrão. "Existe mas não deu para entender" é erro, e o
// arquivo fica exatamente como está: nada de gravar o padrão por cima.

/// Lê um arquivo do usuário: `Ok(None)` só se ele não existe. O BOM do UTF-8 sai.
/// O erro é o motivo, pronto para mostrar.
pub fn read_user_text(path: &Path) -> Result<Option<String>, String> {
    let fail = |reason: String| unusable(path, &reason);
    let io = |e: std::io::Error| fail(fill(tr("o Windows não deixou ler ({})"), &[&e]));
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io(e)),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut bytes).map_err(io)?;
    if bytes.len() as u64 > MAX_FILE {
        return Err(fail(tr("é grande demais (passa de 256 KB)").into()));
    }
    // Um byte zero é UTF-8 "válido", mas é sinal de UTF-16 ou de arquivo corrompido.
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Ok(Some(text.strip_prefix('\u{feff}').map(str::to_string).unwrap_or(text))),
        _ => Err(fail(tr("não está em UTF-8 (no Bloco de Notas: Salvar como → UTF-8)").into())),
    }
}

/// Mensagem de "não mexi no seu arquivo".
pub fn unusable(path: &Path, reason: &str) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    fill(tr("Não consegui usar o arquivo {}: {}.\nEle continua como está e não será alterado. Corrija-o (ou tire-o da pasta) e abra o app de novo."), &[&name, &reason])
}

/// Arquivos que falharam ao carregar neste processo. O que o app tem na memória
/// veio do padrão, então gravar fica proibido até reabrir, mesmo que o arquivo
/// volte a abrir depois.
static BLOCKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn block(path: &Path) {
    let mut blocked = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    blocked.get_or_insert_with(HashSet::new).insert(path.to_string_lossy().to_lowercase());
}

fn is_blocked(path: &Path) -> bool {
    let blocked = BLOCKED.lock().unwrap_or_else(|e| e.into_inner());
    blocked.as_ref().is_some_and(|b| b.contains(&path.to_string_lossy().to_lowercase()))
}

/// Lê e confere (`bad_line` devolve a primeira linha que o app perderia ao regravar).
fn load_settings(path: &Path, bad_line: fn(&str) -> Option<usize>) -> Result<String, String> {
    let result = read_user_text(path).and_then(|text| {
        let text = text.unwrap_or_default();
        match bad_line(&text) {
            None => Ok(text),
            Some(line) => Err(unusable(path, &fill(tr("não entendi a linha {}"), &[&line]))),
        }
    });
    if result.is_err() {
        block(path);
    }
    result
}

/// Grava só se o que está no disco agora também puder ser carregado.
fn save_settings(path: &Path, text: &str, bad_line: fn(&str) -> Option<usize>) -> Result<(), String> {
    if is_blocked(path) {
        return Err(unusable(path, tr("ele não pôde ser lido antes")));
    }
    load_settings(path, bad_line)?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| crate::lang::fill(crate::lang::tr("não consegui criar pasta de dados ({})"), &[&e]))?;
    }
    write_atomic(path, text.as_bytes())
}

/// Caminho de um arquivo do usuário na pasta de dados.
fn user_file(name: &str) -> Result<PathBuf, String> {
    dir().map(|d| d.join(name)).ok_or_else(|| "pasta de dados indisponível (%APPDATA%)".to_string())
}

/// Linhas que valem (nem vazias nem comentário), numeradas a partir de 1.
fn settings_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
}

fn config_bad_line(text: &str) -> Option<usize> {
    let mut reminders = 0;
    let mut plugins = HashSet::new();
    settings_lines(text).find_map(|(number, line)| {
        let ok = line.split_once('=').is_some_and(|(key, value)| {
            let (key, value) = (key.trim(), value.trim());
            match key {
                "size" => Size::ALL.iter().any(|s| s.key() == value),
                "theme" => Theme::ALL.iter().any(|t| t.key() == value),
                "language" => Language::ALL.iter().any(|l| l.key() == value),
                "pc_mood" => Sensitivity::ALL.iter().any(|s| s.key() == value),
                "speed" | "away_minutes" | "water_goal" | "focus_minutes" | "break_minutes" => value.parse::<u32>().is_ok(),
                "quiet_in_meetings" | "memory" | "focus_quiet" | "chat_hotkey" | "accessories" | "pc_helper" => {
                    matches!(value, "on" | "off")
                }
                "birthday" => value.is_empty() || parse_birthday(value).is_some(),
                "mascot" => !value.is_empty(),
                "buddy" | "plugins" => true,
                "summary_hour" | "updates" => true, // não são mais usados
                "plugin" => {
                    let mut parts = value.split('|');
                    let (id, fingerprint) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                    let fingerprint_ok = fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit());
                    (id == NATIVE_ID || fingerprint_ok)
                        && plugins.insert(id.to_string())
                        && parts.all(|p| p == "internet" || matches!(p.split_once('='), Some(("r" | "w", path)) if !path.is_empty()))
                }
                "reminder" => {
                    let mut parts = value.splitn(3, '|');
                    reminders += 1;
                    reminders <= MAX_REMINDERS
                        && matches!(parts.next().map(str::trim), Some("on" | "off"))
                        && parts.next().is_some_and(|m| m.trim().parse::<u32>().is_ok())
                        && parts.next().is_some_and(|t| {
                            let clean = clean_line(t, usize::MAX);
                            !clean.is_empty() && clean.chars().count() <= MAX_REMINDER_TEXT
                        })
                }
                _ => REMINDER_KEYS.iter().any(|name| {
                    (key == *name && matches!(value, "on" | "off"))
                        || (key.strip_suffix("_minutes") == Some(name) && value.parse::<u32>().is_ok())
                }),
            }
        });
        (!ok).then_some(number)
    })
}

fn chat_bad_line(text: &str) -> Option<usize> {
    settings_lines(text).find_map(|(number, line)| {
        let ok = line.split_once('=').is_some_and(|(key, value)| match key.trim() {
            "api_base" | "model" | "api_key_env" | "reasoning_effort" => true,
            "max_tokens" => value.trim().parse::<u32>().is_ok(),
            _ => false,
        });
        (!ok).then_some(number)
    })
}

/// Já existe um config.ini? (senão, é a primeira vez: o app mostra as boas-vindas)
pub fn exists() -> bool {
    dir().is_some_and(|d| d.join("config.ini").is_file())
}

/// Afeto e estatísticas: ausente vale o padrão; ilegível bloqueia gravações até reabrir.
pub fn read_state() -> Result<String, String> {
    read_state_from(&user_file("state.ini")?)
}

fn read_state_from(path: &Path) -> Result<String, String> {
    // Mantém o parser tolerante de Companion; aqui se protege a leitura dos bytes.
    load_settings(path, |_| None)
}

pub fn write_state(text: &str) -> Result<(), String> {
    write_state_to(&user_file("state.ini")?, text)
}

fn write_state_to(path: &Path, text: &str) -> Result<(), String> {
    save_settings(path, text, |_| None)
}

/// Autosave não abre diálogos a cada tentativa; avisa no máximo uma vez por sessão.
pub fn state_save_warning(result: Result<(), String>, warned: &mut bool) -> Option<String> {
    let error = result.err()?;
    if *warned {
        return None;
    }
    *warned = true;
    Some(fill(tr("Não consegui salvar o histórico e o carinho. As mudanças desta sessão podem se perder ao fechar o app.\n\n{}"), &[&error]))
}

impl Config {
    /// Se o config.ini não puder ser usado, vale um padrão cauteloso (e ele não é regravado).
    pub fn load() -> Config {
        Config::try_load().unwrap_or_else(|_| Config::fallback())
    }

    pub fn try_load() -> Result<Config, String> {
        match user_file("config.ini") {
            Ok(path) => Config::load_from(&path),
            Err(_) => Ok(Config::parse("")),
        }
    }

    /// Primeiro grava, depois vale: se a gravação falhar, nada muda aqui.
    pub fn commit_to(&mut self, path: &Path, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut next = self.clone();
        change(&mut next);
        next.save_to(path)?;
        *self = next;
        Ok(())
    }

    /// OK nas configurações: grava o que você editou e devolve o que passa a valer.
    /// `opened` é o que a janela mostrava ao abrir: o que você não mexeu fica como
    /// está no arquivo agora (o painel pode ter mudado nesse meio-tempo).
    pub fn save_edit_to(path: &Path, opened: &Config, edited: &Config) -> Result<Config, String> {
        let current = if path.exists() { Config::load_from(path)? } else { opened.clone() };
        let next = edited.rebase(opened, &current);
        next.save_to(path)?;
        Ok(next)
    }

    pub fn save_edit(opened: &Config, edited: &Config) -> Result<Config, String> {
        Config::save_edit_to(&user_file("config.ini")?, opened, edited)
    }

    /// Campo a campo (os literais obrigam a tratar todo campo novo).
    fn rebase(&self, opened: &Config, current: &Config) -> Config {
        fn pick<T: PartialEq + Clone>(edited: &T, opened: &T, current: &T) -> T {
            if edited == opened { current.clone() } else { edited.clone() }
        }
        macro_rules! keep {
            ($($field:ident).+) => {
                pick(&self.$($field).+, &opened.$($field).+, &current.$($field).+)
            };
        }
        Config {
            size: keep!(size),
            speed: keep!(speed),
            mascot: keep!(mascot),
            plugins: keep!(plugins),
            companion: Settings {
                reminders: keep!(companion.reminders),
                away_minutes: keep!(companion.away_minutes),
                water_goal: keep!(companion.water_goal),
                focus_minutes: keep!(companion.focus_minutes),
                break_minutes: keep!(companion.break_minutes),
                focus_holds_reminders: keep!(companion.focus_holds_reminders),
            },
            birthday: keep!(birthday),
            quiet_in_meetings: keep!(quiet_in_meetings),
            buddy: keep!(buddy),
            memory: keep!(memory),
            theme: keep!(theme),
            language: keep!(language),
            chat_hotkey: keep!(chat_hotkey),
            accessories: keep!(accessories),
            pc_mood: keep!(pc_mood),
            pc_helper: keep!(pc_helper),
        }
    }

    pub fn commit(&mut self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        self.commit_to(&user_file("config.ini")?, change)
    }

    pub fn load_from(path: &Path) -> Result<Config, String> {
        load_settings(path, config_bad_line).map(|text| Config::parse(&text))
    }

    /// Volta config.ini e chat.ini ao padrão, guardando cópia dos atuais.
    /// Os plugins aprovados ficam.
    pub fn reset_at(config: &Path, chat: &Path) -> Result<Config, String> {
        // Lê os dois antes de mexer: um arquivo ilegível fica exatamente como está.
        let next = Config { plugins: Config::load_from(config)?.plugins, ..Config::parse("") };
        ChatSettings::load_from(chat)?;
        backup(config)?;
        backup(chat)?;
        ChatSettings::provider(0).save_to(chat)?;
        next.save_to(config)?;
        Ok(next)
    }

    pub fn reset() -> Result<Config, String> {
        Config::reset_at(&user_file("config.ini")?, &user_file("chat.ini")?)
    }

    /// Sem saber o que você escolheu: nada de lembrar ou rodar plugin.
    pub fn fallback() -> Config {
        Config { memory: false, plugins: Vec::new(), ..Config::parse("") }
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        save_settings(path, &self.to_text(), config_bad_line)
    }

    fn parse(text: &str) -> Config {
        let mut config = Config {
            size: Size::Medium,
            speed: 1,
            mascot: crate::pack::DEFAULT.to_string(),
            plugins: Vec::new(),
            companion: Settings::default(),
            birthday: None,
            quiet_in_meetings: false,
            buddy: String::new(),
            memory: true,
            theme: Theme::Auto,
            language: Language::Auto,
            chat_hotkey: true,
            accessories: true,
            pc_mood: Sensitivity::Normal,
            pc_helper: false,
        };
        // Config de antes dos plugins: vale o padrão (só a conversa nativa ligada).
        let mut plugins_saved = false;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            let number = value.parse::<u32>().ok();
            match key {
                "size" => {
                    if let Some(size) = Size::ALL.into_iter().find(|s| s.key() == value) {
                        config.size = size;
                    }
                }
                "speed" => config.speed = number.unwrap_or(1).clamp(1, 4),
                "mascot" if !value.is_empty() => config.mascot = value.to_lowercase(),
                "birthday" => config.birthday = parse_birthday(value),
                "quiet_in_meetings" => config.quiet_in_meetings = value == "on",
                "buddy" => config.buddy = value.to_lowercase(),
                "memory" => config.memory = value != "off",
                "theme" => config.theme = Theme::ALL.into_iter().find(|t| t.key() == value).unwrap_or(Theme::Auto),
                "language" => config.language = Language::ALL.into_iter().find(|l| l.key() == value).unwrap_or(Language::Auto),
                "plugins" => plugins_saved = true,
                // plugin=id|impressão digital[|internet][|r=pasta][|w=pasta] (o nativo não tem)
                "plugin" => {
                    let mut parts = value.split('|');
                    let (id, fingerprint) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
                    let (mut internet, mut folders) = (false, Vec::new());
                    for part in parts {
                        match part.split_once('=') {
                            None if part == "internet" => internet = true,
                            Some(("r", path)) if !path.is_empty() => folders.push(Access { path: path.into(), write: false }),
                            Some(("w", path)) if !path.is_empty() => folders.push(Access { path: path.into(), write: true }),
                            _ => {}
                        }
                    }
                    let fingerprint_ok = fingerprint.len() == 64 && fingerprint.bytes().all(|b| b.is_ascii_hexdigit());
                    if (id == NATIVE_ID || fingerprint_ok) && !config.plugins.iter().any(|e| e.id == id) {
                        config.plugins.push(Enabled { id: id.to_string(), fingerprint: fingerprint.to_lowercase(), internet, folders });
                    }
                }
                "away_minutes" => config.companion.away_minutes = number.unwrap_or(5).clamp(1, 120),
                "water_goal" => config.companion.water_goal = number.unwrap_or(8).min(30),
                "focus_minutes" => config.companion.focus_minutes = number.unwrap_or(25).clamp(1, 180),
                "break_minutes" => config.companion.break_minutes = number.unwrap_or(5).clamp(1, 60),
                "focus_quiet" => config.companion.focus_holds_reminders = value != "off",
                "chat_hotkey" => config.chat_hotkey = value != "off",
                "accessories" => config.accessories = value != "off",
                "pc_mood" => config.pc_mood = Sensitivity::ALL.into_iter().find(|s| s.key() == value).unwrap_or(Sensitivity::Normal),
                "pc_helper" => config.pc_helper = value == "on",
                // reminder=on|30|Conferir o e-mail
                "reminder" => {
                    let mut parts = value.splitn(3, '|');
                    if let (Some(on), Some(Ok(minutes)), Some(text)) =
                        (parts.next(), parts.next().map(|m| m.trim().parse::<u32>()), parts.next())
                    {
                        let text = clean_line(text, MAX_REMINDER_TEXT);
                        let custom = config.companion.reminders.len() - ReminderKind::BUILT_IN.len();
                        if !text.is_empty() && custom < MAX_REMINDERS {
                            config.companion.reminders.push(Reminder {
                                on: on.trim() == "on",
                                minutes: minutes.clamp(1, 24 * 60),
                                kind: ReminderKind::Custom(text),
                            });
                        }
                    }
                }
                _ => {
                    for (i, name) in REMINDER_KEYS.iter().enumerate() {
                        let r = &mut config.companion.reminders[i];
                        if key == *name {
                            r.on = value == "on";
                        } else if key.strip_suffix("_minutes") == Some(name) {
                            r.minutes = number.unwrap_or(r.minutes).clamp(1, 24 * 60);
                        }
                    }
                }
            }
        }
        if !plugins_saved {
            config.plugins = vec![Enabled { id: NATIVE_ID.into(), ..Default::default() }];
        }
        config
    }

    fn to_text(&self) -> String {
        let mut text = format!(
            "# !StayAlone\n\
             # mascot: calcifer | lance | zeze | jujubs | nome da pasta de um mod\n\
             mascot={}\n\
             # size: tiny | small | medium | large\n\
             size={}\n\
             # speed: 1 a 4 (velocidade da caminhada)\n\
             speed={}\n\
             # minutos parado para ele entender que você saiu\n\
             away_minutes={}\n\
             # lembretes: on | off, e o intervalo em minutos de uso\n",
            self.mascot,
            self.size.key(),
            self.speed,
            self.companion.away_minutes
        );
        let on = |r: &Reminder| if r.on { "on" } else { "off" };
        for (name, r) in REMINDER_KEYS.iter().zip(&self.companion.reminders) {
            text += &format!("{name}={}\n{name}_minutes={}\n", on(r), r.minutes);
        }
        text += "# lembretes seus: reminder=on|minutos|texto\n";
        for r in &self.companion.reminders {
            if let ReminderKind::Custom(label) = &r.kind {
                text += &format!("reminder={}|{}|{}\n", on(r), r.minutes, clean_line(label, MAX_REMINDER_TEXT));
            }
        }
        let on_off = |on: bool| if on { "on" } else { "off" };
        let birthday = self.birthday.map_or(String::new(), |(d, m)| format!("{d:02}/{m:02}"));
        text += &format!(
            "# seu aniversário (dia/mês), para o mascote comemorar\n\
             birthday={birthday}\n\
             # ficar quieto com programa de reunião aberto (Teams, Zoom...): on | off\n\
             quiet_in_meetings={}\n\
             # segundo mascote na tela (vazio = nenhum)\n\
             buddy={}\n\
             # o mascote lembra do que você contou na conversa: on | off\n\
             memory={}\n\
             # tema: auto | light | dark    idioma: auto | pt | en\n\
             theme={}\n\
             language={}\n\
             # meta de copos d'água por dia (0 = sem meta)\n\
             water_goal={}\n\
             # foco (pomodoro): minutos de foco e de pausa; focus_quiet = lembretes esperam a pausa\n\
             focus_minutes={}\n\
             break_minutes={}\n\
             focus_quiet={}\n\
             # Ctrl+Alt+M abre a conversa: on | off\n\
             chat_hotkey={}\n\
             # acessórios de época no mascote (Natal, Halloween, aniversário...): on | off\n\
             accessories={}\n\
             # ficar agitado com o PC pesado: off | low | normal | high\n\
             pc_mood={}\n\
             # com o PC pesado, sugerir o que fechar (sempre pergunta antes): on | off\n\
             pc_helper={}\n",
            on_off(self.quiet_in_meetings),
            self.buddy,
            on_off(self.memory),
            self.theme.key(),
            self.language.key(),
            self.companion.water_goal,
            self.companion.focus_minutes,
            self.companion.break_minutes,
            on_off(self.companion.focus_holds_reminders),
            on_off(self.chat_hotkey),
            on_off(self.accessories),
            self.pc_mood.key(),
            on_off(self.pc_helper)
        );
        text += "# plugins ligados (Configurações → Plugins): plugin=pasta|impressão digital SHA-256[|internet][|r=pasta lida][|w=pasta gravada]\nplugins=\n";
        for e in &self.plugins {
            text += &format!("plugin={}", e.id);
            if !e.fingerprint.is_empty() {
                text += &format!("|{}", e.fingerprint);
                if e.internet {
                    text += "|internet";
                }
                for a in &e.folders {
                    text += &format!("|{}={}", if a.write { "w" } else { "r" }, a.path);
                }
            }
            text += "\n";
        }
        text
    }
}


// --- conversa (chat.ini, lido pelo plugin padrão) -------------------------------

/// Serviços prontos: (nome, api_base, modelo, nome da chave, reasoning_effort, onde pegar a chave).
pub const PROVIDERS: [(&str, &str, &str, &str, &str, &str); 4] = [
    (
        "Gemini (Google) — recomendado",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "gemini-3.8-flash",
        "GEMINI_API_KEY",
        "low",
        "https://aistudio.google.com/apikey",
    ),
    ("OpenAI", "https://api.openai.com/v1", "gpt-5-mini", "OPENAI_API_KEY", "low", "https://platform.openai.com/api-keys"),
    ("OpenRouter", "https://openrouter.ai/api/v1", "openrouter/auto", "OPENROUTER_API_KEY", "", "https://openrouter.ai/keys"),
    ("Ollama (roda no seu PC, sem chave)", "http://localhost:11434/v1", "llama3.2", "", "", "https://ollama.com"),
];

#[derive(Clone, PartialEq, Debug)]
pub struct ChatSettings {
    pub api_base: String,
    pub model: String,
    pub key_env: String,
    pub effort: String,
    pub max_tokens: u32,
}

impl ChatSettings {
    pub fn provider(i: usize) -> ChatSettings {
        let (_, base, model, env, effort, _) = PROVIDERS[i];
        ChatSettings { api_base: base.into(), model: model.into(), key_env: env.into(), effort: effort.into(), max_tokens: 1024 }
    }

    /// Qual dos serviços prontos é este (None = personalizado).
    pub fn provider_index(&self) -> Option<usize> {
        PROVIDERS.iter().position(|p| p.1 == self.api_base)
    }

    /// Para mostrar na tela: se o chat.ini não puder ser usado, aparece o padrão
    /// (e ele não é regravado). Quem vai **enviar** algo usa `try_load`.
    pub fn load() -> ChatSettings {
        ChatSettings::try_load().unwrap_or_else(|_| ChatSettings::provider(0))
    }

    pub fn try_load() -> Result<ChatSettings, String> {
        match user_file("chat.ini") {
            Ok(path) => ChatSettings::load_from(&path),
            Err(_) => Ok(ChatSettings::provider(0)),
        }
    }

    /// `Err` se salvar seria recusado (o arquivo não pôde ser lido).
    pub fn writable() -> Result<(), String> {
        user_file("chat.ini").map_or(Ok(()), |path| ChatSettings::writable_at(&path))
    }

    pub fn writable_at(path: &Path) -> Result<(), String> {
        if is_blocked(path) {
            return Err(unusable(path, tr("ele não pôde ser lido antes")));
        }
        ChatSettings::load_from(path).map(drop)
    }

    /// Primeiro grava, depois vale: se a gravação falhar, nada muda aqui.
    pub fn commit_to(&mut self, path: &Path, change: impl FnOnce(&mut ChatSettings)) -> Result<(), String> {
        let mut next = self.clone();
        change(&mut next);
        next.save_to(path)?;
        *self = next;
        Ok(())
    }

    pub fn commit(&mut self, change: impl FnOnce(&mut ChatSettings)) -> Result<(), String> {
        self.commit_to(&user_file("chat.ini")?, change)
    }

    pub fn load_from(path: &Path) -> Result<ChatSettings, String> {
        load_settings(path, chat_bad_line).map(|text| ChatSettings::parse(&text))
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        save_settings(path, &self.to_text(), chat_bad_line)
    }

    fn parse(text: &str) -> ChatSettings {
        let mut c = ChatSettings::provider(0);
        for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim().to_string();
            match key.trim() {
                "api_base" => c.api_base = value.trim_end_matches('/').to_string(),
                "model" => c.model = value,
                "api_key_env" => c.key_env = value,
                "reasoning_effort" => c.effort = value,
                "max_tokens" => c.max_tokens = value.parse().unwrap_or(c.max_tokens),
                _ => {}
            }
        }
        c
    }

    fn to_text(&self) -> String {
        format!(
            "# Plugin de conversa do !StayAlone (editável também em Configurações → Conversa)\n\
             # Funciona com qualquer API compatível com OpenAI (/chat/completions).\n\
             # A chave NUNCA fica aqui: ela fica no Gerenciador de Credenciais do Windows\n\
             # (como \"StayAlone:<api_key_env>\") ou numa variável de ambiente com esse nome.\n\
             # Endereços http:// só são aceitos para serviços no seu PC (localhost).\n\
             api_base={}\n\
             model={}\n\
             api_key_env={}\n\
             # Quanto o modelo \"pensa\" antes de responder (vazio = não enviar).\n\
             reasoning_effort={}\n\
             max_tokens={}\n\
             \n\
             # Outros provedores (troque as três primeiras linhas):\n\
             #   Gemini:     api_base=https://generativelanguage.googleapis.com/v1beta/openai  api_key_env=GEMINI_API_KEY\n\
             #   OpenAI:     api_base=https://api.openai.com/v1         api_key_env=OPENAI_API_KEY\n\
             #   OpenRouter: api_base=https://openrouter.ai/api/v1      api_key_env=OPENROUTER_API_KEY\n\
             #   Ollama:     api_base=http://localhost:11434/v1         api_key_env=   (sem chave)\n",
            self.api_base, self.model, self.key_env, self.effort, self.max_tokens
        )
    }
}

/// Endereço aceito para a API: HTTPS sempre; HTTP só para serviços no próprio PC
/// (a chave nunca viaja sem criptografia pela rede). O plugin confere de novo.
pub fn endpoint_allowed(url: &str) -> bool {
    if let Some(rest) = url.strip_prefix("https://") {
        return !rest.is_empty();
    }
    let Some(rest) = url.strip_prefix("http://") else { return false };
    let authority = rest.split('/').next().unwrap_or("");
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host,
        _ => authority,
    };
    matches!(host.to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

// --- iniciar com o Windows ------------------------------------------------------

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "StayAlone";

pub fn autostart_enabled() -> bool {
    let mut len = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w(RUN_KEY).as_ptr(),
            w(RUN_VALUE).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut len,
        )
    };
    status == ERROR_SUCCESS
}

fn autostart_status_result(status: i32, on: bool) -> Result<(), String> {
    if status == ERROR_SUCCESS as i32 {
        Ok(())
    } else if on {
        Err(crate::lang::fill(crate::lang::tr("não consegui ativar o início com o Windows (erro {})"), &[&status]))
    } else {
        Err(crate::lang::fill(crate::lang::tr("não consegui desativar o início com o Windows (erro {})"), &[&status]))
    }
}

/// O que pedir ao Windows: só se você mexeu no interruptor.
pub fn autostart_change(opened: bool, checked: bool) -> Option<bool> {
    (opened != checked).then_some(checked)
}

/// Aplica depois de gravar; devolve o aviso se o Windows recusar.
pub fn sync_autostart(wanted: Option<bool>, current: bool, set: impl FnOnce(bool) -> Result<(), String>) -> Option<String> {
    let on = wanted.filter(|on| *on != current)?;
    set(on).err().map(|e| format!("{}\n\n{e}", tr("As configurações foram salvas.")))
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| crate::lang::fill(crate::lang::tr("não consegui localizar o executável ({})"), &[&e]))?;
            // Entre aspas: um caminho com espaços não pode ser lido como outro programa.
            let data = w(&format!("\"{}\"", exe.display()));
            let status = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                w(RUN_KEY).as_ptr(),
                w(RUN_VALUE).as_ptr(),
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            );
            autostart_status_result(status as i32, true)
        } else {
            let status = RegDeleteKeyValueW(HKEY_CURRENT_USER, w(RUN_KEY).as_ptr(), w(RUN_VALUE).as_ptr());
            autostart_status_result(status as i32, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_restores_defaults_and_keeps_every_earlier_copy() {
        let dir = std::env::temp_dir().join(format!("stayalone-reset-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (config, chat) = (dir.join("config.ini"), dir.join("chat.ini"));
        let mut mine = Config::parse("");
        mine.speed = 3;
        mine.plugins = vec![Enabled { id: "clima".into(), fingerprint: "a".repeat(64), internet: false, folders: Vec::new() }];
        mine.save_to(&config).unwrap();
        ChatSettings::provider(1).save_to(&chat).unwrap();
        let (old_config, old_chat) = (fs::read(&config).unwrap(), fs::read(&chat).unwrap());

        let reset = Config::reset_at(&config, &chat).unwrap();

        assert_eq!(reset.speed, 1);
        assert_eq!(reset.plugins, mine.plugins);
        assert_eq!(Config::load_from(&config).unwrap().speed, 1);
        assert_eq!(ChatSettings::load_from(&chat).unwrap(), ChatSettings::provider(0));
        assert_eq!(fs::read(dir.join("config.ini.bak")).unwrap(), old_config);
        assert_eq!(fs::read(dir.join("chat.ini.bak")).unwrap(), old_chat);
        // Restaurar de novo não apaga a primeira cópia.
        Config::reset_at(&config, &chat).unwrap();
        assert_eq!(fs::read(dir.join("config.ini.bak")).unwrap(), old_config);
        assert!(dir.join("config.ini.bak2").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn round_trip_with_custom_reminders() {
        let mut c = Config::parse("");
        c.size = Size::Tiny;
        c.mascot = "lance".into();
        c.companion.reminders[2].on = true;
        c.companion.reminders.push(Reminder {
            on: false,
            minutes: 30,
            kind: ReminderKind::Custom("Conferir | o e-mail".into()),
        });
        let back = Config::parse(&c.to_text());
        assert_eq!(back.companion, c.companion);
        assert!(back.size == Size::Tiny && back.mascot == "lance");
    }

    #[test]
    fn custom_reminders_are_cleaned_and_capped() {
        let many = "reminder=on|10|oi\u{7}\n".repeat(MAX_REMINDERS + 10);
        let c = Config::parse(&many);
        assert_eq!(c.companion.reminders.len(), ReminderKind::BUILT_IN.len() + MAX_REMINDERS);
        assert_eq!(c.companion.reminders[3].kind.label(), "oi");
    }

    #[test]
    fn chat_settings_round_trip_and_default_to_gemini() {
        let default = ChatSettings::parse("");
        assert_eq!(default.provider_index(), Some(0));
        assert_eq!(default.key_env, "GEMINI_API_KEY");
        let mut c = ChatSettings::provider(3);
        c.model = "qwen3".into();
        let back = ChatSettings::parse(&c.to_text());
        assert_eq!(back, c);
        assert_eq!(back.provider_index(), Some(3));
    }

    #[test]
    fn keys_never_travel_unencrypted_over_the_network() {
        assert!(PROVIDERS.iter().all(|p| endpoint_allowed(p.1)));
        assert!(endpoint_allowed("http://127.0.0.1/v1") && endpoint_allowed("http://[::1]:8080"));
        assert!(!endpoint_allowed("http://api.openai.com/v1"));
        assert!(!endpoint_allowed("http://localhost.evil.com/v1"));
        assert!(!endpoint_allowed("http://localhost@evil.com/v1"));
        assert!(!endpoint_allowed("ftp://x") && !endpoint_allowed("https://"));
    }

    #[test]
    fn plugins_round_trip_and_default_to_native_chat() {
        assert_eq!(Config::parse("").plugins, vec![Enabled { id: NATIVE_ID.into(), ..Default::default() }]);
        let mut c = Config::parse("");
        c.plugins = vec![
            Enabled { id: "clima".into(), fingerprint: "ab".repeat(32), ..Default::default() },
            Enabled { id: "tempo".into(), fingerprint: "cd".repeat(32), internet: true, ..Default::default() },
            Enabled {
                id: "notas".into(),
                fingerprint: "ef".repeat(32),
                internet: false,
                folders: vec![
                    Access { path: r"C:\Users\ana\Documents\Notas".into(), write: false },
                    Access { path: r"D:\Fotos = férias".into(), write: true },
                ],
            },
        ];
        assert_eq!(Config::parse(&c.to_text()).plugins, c.plugins);
        c.plugins.clear(); // tudo desligado continua desligado
        assert!(Config::parse(&c.to_text()).plugins.is_empty());
        // Sem impressão digital válida, um plugin de terceiros não liga.
        assert!(Config::parse("plugins=\nplugin=clima|123\n").plugins.is_empty());
    }

    #[test]
    fn oversized_files_are_ignored() {
        let path = std::env::temp_dir().join("stayalone-big-test.txt");
        fs::write(&path, vec![b'a'; MAX_FILE as usize + 1]).unwrap();
        assert!(read_file(&path).is_none());
        fs::write(&path, "ok").unwrap();
        assert_eq!(read_file(&path).as_deref(), Some("ok"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn new_options_round_trip() {
        let mut c = Config::parse("");
        assert!(c.memory && !c.quiet_in_meetings && c.birthday.is_none());
        c.birthday = Some((7, 3));
        c.quiet_in_meetings = true;
        c.buddy = "lance".into();
        c.memory = false;
        c.theme = Theme::Dark;
        c.language = Language::English;
        c.pc_mood = Sensitivity::High;
        c.pc_helper = true;
        let back = Config::parse(&c.to_text());
        assert!(back.pc_mood == Sensitivity::High && back.pc_helper);
        assert!(!back.memory && back.quiet_in_meetings);
        assert_eq!((back.birthday, back.buddy.as_str(), back.theme, back.language), (Some((7, 3)), "lance", Theme::Dark, Language::English));
    }

    /// Chaves fora de uso não invalidam o arquivo e somem ao salvar.
    #[test]
    fn retired_keys_are_accepted_and_dropped() {
        for line in ["updates=on", "summary_hour=18"] {
            let old = format!("speed=3\n{line}\n");
            assert_eq!(config_bad_line(&old), None);
            let c = Config::parse(&old);
            assert_eq!(c.speed, 3);
            assert!(!c.to_text().contains(line));
        }
    }

    #[test]
    fn birthdays_must_exist() {
        assert_eq!(parse_birthday("29/2"), Some((29, 2)));
        assert_eq!(parse_birthday(" 5 / 12 "), Some((5, 12)));
        assert!(parse_birthday("31/4").is_none() && parse_birthday("0/1").is_none() && parse_birthday("1/13").is_none());
        assert!(parse_birthday("amanhã").is_none());
    }

    #[test]
    fn old_config_without_new_keys_still_loads() {
        let c = Config::parse("size=small\nwater=off\nwater_minutes=30\n");
        assert!(c.size == Size::Small && c.mascot == crate::pack::DEFAULT);
        assert_eq!((c.companion.reminders[0].on, c.companion.reminders[0].minutes), (false, 30));
        assert_eq!(c.companion.reminders.len(), 3);
    }

    #[test]
    fn autostart_status_errors_are_reported() {
        assert_eq!(autostart_status_result(ERROR_SUCCESS as i32, true), Ok(()));
        assert_eq!(autostart_status_result(ERROR_SUCCESS as i32, false), Ok(()));
        assert!(autostart_status_result(5, true).is_err());
        assert!(autostart_status_result(5, false).is_err());
    }

    #[test]
    fn data_dir_shares_root_across_modules() {
        let Some(root) = data_dir() else { return };
        assert_eq!(crate::memory::path(), Some(root.join("memoria.txt")));
        assert_eq!(crate::pack::user_dir(), Some(root.join("mascots")));
        assert_eq!(crate::plugins::dir(), Some(root.join("plugins")));
    }

    #[test]
    fn write_atomic_creates_replaces_and_preserves_on_failure() {
        let dir = std::env::temp_dir().join("stayalone-atomic-write-test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("config.ini");

        // 1. Unique temp names
        let t1 = unique_tmp_path(&target).unwrap();
        let t2 = unique_tmp_path(&target).unwrap();
        assert_ne!(t1, t2);

        // 2. Create new file
        write_atomic(&target, b"size=medium\n").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "size=medium\n");

        // 3. Replace existing file and verify readability
        let serialized = Config::parse("size=large\nmascot=lance\n").to_text();
        write_atomic(&target, serialized.as_bytes()).unwrap();
        let loaded = Config::parse(&fs::read_to_string(&target).unwrap());
        assert!(loaded.size == Size::Large && loaded.mascot == "lance");

        // 4. Failed replacement preserves destination and removes temp file
        let err = write_atomic_with(&target, b"corrupt", |_, _| Err("falha simulada".into()));
        assert!(err.is_err());
        let after = Config::parse(&fs::read_to_string(&target).unwrap());
        assert!(after.size == Size::Large && after.mascot == "lance");
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "tmp")).collect();
        assert!(leftovers.is_empty(), "temp file leaked after failed replacement");

        // 4b. Real native ReplaceFileW failure (missing temp file) preserves destination
        let missing_tmp = dir.join("does-not-exist.tmp");
        assert!(replace_file_native(&missing_tmp, &target).is_err());
        let after_native = Config::parse(&fs::read_to_string(&target).unwrap());
        assert!(after_native.size == Size::Large && after_native.mascot == "lance");

        // 5. Invalid parent directory fails cleanly
        let bad = dir.join("missing-parent").join("file.ini");
        assert!(write_atomic(&bad, b"x").is_err());

        // 6. Concurrent writes to same destination and independent destinations
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let target_a = a.clone();
                let target_b = b.clone();
                std::thread::spawn(move || {
                    write_atomic(&target_a, format!("payload-{i}-valid").as_bytes()).unwrap();
                    write_atomic(&target_b, format!("other-{i}").as_bytes()).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let got_a = fs::read_to_string(&a).unwrap();
        assert!(got_a.starts_with("payload-") && got_a.ends_with("-valid"));
        assert!(fs::read_to_string(&b).unwrap().starts_with("other-"));

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod load_safety;
#[cfg(test)]
mod commit;
