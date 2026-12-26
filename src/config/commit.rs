//! SA-036: primeiro grava, depois vale. Uma gravação que falha não muda nada.

use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use super::{ChatSettings, Config};

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("stayalone-sa036-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Dá para ler, mas não para substituir: só a gravação falha.
fn hold(path: &Path) -> fs::File {
    fs::OpenOptions::new().read(true).share_mode(1).open(path).unwrap()
}

#[test]
fn a_failed_save_leaves_the_running_config_equal_to_the_file() {
    let t = Temp::new("config");
    let path = t.0.join("config.ini");
    let mut config = Config::parse("");
    config.save_to(&path).unwrap();
    let before = fs::read(&path).unwrap();
    {
        let _lock = hold(&path);
        assert!(config.commit_to(&path, |c| c.speed = 4).is_err());
        assert_eq!(config.speed, 1);
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(config.to_text().into_bytes(), before);
    // Passado o problema, a mesma mudança vale, na memória e no arquivo.
    config.commit_to(&path, |c| c.speed = 4).unwrap();
    assert_eq!(config.speed, 4);
    assert_eq!(Config::load_from(&path).unwrap().speed, 4);
}

#[test]
fn a_failed_save_leaves_the_chat_settings_alone() {
    let t = Temp::new("chat");
    let path = t.0.join("chat.ini");
    let mut chat = ChatSettings::provider(0);
    chat.save_to(&path).unwrap();
    let _lock = hold(&path);
    assert!(chat.commit_to(&path, |c| c.model = "outro".into()).is_err());
    assert_eq!(chat, ChatSettings::provider(0));
}

fn source(name: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(name)).unwrap()
}

/// O app (com janela, não testável aqui) só muda a configuração por `commit`.
#[test]
fn the_app_never_changes_first_and_saves_later() {
    assert!(!source("main.rs").contains("config.save("));
}

#[test]
fn settings_ok_saves_before_telling_the_app() {
    let text = source("settings/mod.rs");
    let save = text.find("Config::save_edit(&st.opened, &st.draft)").expect("OK grava o rascunho");
    let post = text.find("mailbox::post(owner, WM_SETTINGS_APPLY").unwrap();
    assert!(save < post);
}

fn readonly(path: &Path, on: bool) {
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_readonly(on);
    fs::set_permissions(path, permissions).unwrap();
}

/// Arquivo gravado e a cópia que o app tem em uso.
fn running(t: &Temp) -> (PathBuf, Config) {
    let path = t.0.join("config.ini");
    let config = Config::parse("");
    config.save_to(&path).unwrap();
    (path, config)
}

#[test]
fn ok_publishes_what_was_written() {
    let t = Temp::new("ok");
    let (path, app) = running(&t);
    let mut draft = app.clone();
    draft.companion.away_minutes = 6;
    let published = Config::save_edit_to(&path, &app, &draft).unwrap();
    assert_eq!(published.companion.away_minutes, 6);
    assert_eq!(fs::read(&path).unwrap(), published.to_text().into_bytes());
}

#[test]
fn a_read_only_file_publishes_nothing_and_reopening_shows_the_saved_value() {
    let t = Temp::new("readonly");
    let (path, app) = running(&t);
    let before = fs::read(&path).unwrap();
    let mut draft = app.clone();
    draft.companion.away_minutes = 6;
    readonly(&path, true);
    let result = Config::save_edit_to(&path, &app, &draft);
    readonly(&path, false);
    assert!(!result.err().expect("a falha chega a quem chamou").is_empty());
    assert_eq!(fs::read(&path).unwrap(), before);
    // O rascunho é descartado (Cancelar) e a janela reaberta lê o que ficou.
    assert_eq!(app.companion.away_minutes, 5);
    assert_eq!(Config::load_from(&path).unwrap().companion.away_minutes, 5);
}

#[test]
fn the_second_save_failing_keeps_the_first() {
    let t = Temp::new("second");
    let (path, mut app) = running(&t);
    app.commit_to(&path, |c| c.speed = 2).unwrap();
    let before = fs::read(&path).unwrap();
    let _lock = hold(&path);
    assert!(app.commit_to(&path, |c| c.speed = 3).is_err());
    assert_eq!(app.speed, 2);
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn an_unreadable_or_malformed_file_is_never_replaced() {
    for (name, bytes) in [("ansi", &b"mascot=jo\xe3o\n"[..]), ("malformed", &b"size=enorme\n"[..])] {
        let t = Temp::new(name);
        let path = t.0.join("config.ini");
        fs::write(&path, bytes).unwrap();
        let mut app = Config::parse("");
        let mut draft = app.clone();
        draft.speed = 4;
        assert!(Config::save_edit_to(&path, &app, &draft).is_err(), "{name}");
        assert!(app.commit_to(&path, |c| c.speed = 4).is_err(), "{name}");
        assert_eq!(app.speed, 1);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

/// A janela fica aberta enquanto o painel continua mudando coisas.
#[test]
fn ok_keeps_what_changed_elsewhere_while_the_window_was_open() {
    let t = Temp::new("stale");
    let (path, mut app) = running(&t);
    let opened = app.clone();
    app.commit_to(&path, |c| {
        c.size = super::Size::Large;
        c.mascot = "lance".into();
        c.companion.water_goal = 3;
    })
    .unwrap();
    let mut draft = opened.clone();
    draft.companion.away_minutes = 6;
    draft.companion.water_goal = 9; // você mexeu neste: vale o da janela
    let published = Config::save_edit_to(&path, &opened, &draft).unwrap();
    assert!(published.size == super::Size::Large);
    assert_eq!(published.mascot, "lance");
    assert_eq!((published.companion.away_minutes, published.companion.water_goal), (6, 9));
    assert_eq!(fs::read(&path).unwrap(), published.to_text().into_bytes());
}

#[test]
fn an_untouched_autostart_switch_asks_nothing() {
    assert_eq!(super::autostart_change(false, false), None);
    assert_eq!(super::autostart_change(true, true), None);
    assert_eq!(super::autostart_change(false, true), Some(true));
}

#[test]
fn a_refused_autostart_is_reported_after_the_file_was_saved() {
    let warning = super::sync_autostart(Some(true), false, |_| Err("acesso negado".into())).expect("avisa");
    assert!(warning.contains("acesso negado") && warning.contains(crate::lang::tr("As configurações foram salvas.")), "{warning}");
    assert_eq!(super::sync_autostart(Some(true), false, |_| Ok(())), None);
    assert_eq!(super::sync_autostart(None, false, |_| panic!("não mexer")), None);
}

/// Na memória só entra o que veio do arquivo ou foi gravado nele.
#[test]
fn a_mascot_that_fails_to_load_does_not_replace_your_choice() {
    assert!(!source("main.rs").contains("config.mascot = "));
}
