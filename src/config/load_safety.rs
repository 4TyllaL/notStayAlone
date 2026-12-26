//! SA-048 / SA-034: arquivos ilegíveis não são sobrescritos (inclui state.ini).
//! Só arquivos inventados numa pasta temporária — nada do %APPDATA% de verdade.

use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use super::{ChatSettings, Config, MAX_FILE};
use crate::memory;

const SAVED: memory::Kept = memory::Kept::Saved { rejected: false };

fn remember(path: &Path, fact: &str) -> memory::Kept {
    memory::keep(Some(path), true, &[fact.into()], 0, "22/12")
}

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("stayalone-sa048-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Conteúdos que nenhum dos três arquivos aceita.
fn unreadable() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("ansi", b"(01/09) gosta de caf\xe9 e p\xe3o\n".to_vec()),
        ("invalid-utf8", vec![b'a', b'=', 0xff, 0xfe, 0x00, 0xc3]),
        ("utf16", "\u{feff}size=large\n".encode_utf16().flat_map(u16::to_le_bytes).collect()),
        ("utf16-no-bom", "size=large\n".encode_utf16().flat_map(u16::to_le_bytes).collect()),
        ("too-big", vec![b'#'; MAX_FILE as usize + 1]),
    ]
}

fn assert_kept(path: &Path, before: &[u8]) {
    assert!(fs::read(path).unwrap() == before, "{} foi alterado", path.display());
}

/// Carrega (tem de falhar) e tenta todas as gravações: os bytes não mudam.
fn config_is_protected(path: &Path, before: &[u8]) {
    assert!(Config::load_from(path).is_err(), "{}: carregou", path.display());
    assert!(Config::parse("").save_to(path).is_err(), "{}: gravou", path.display());
    assert_kept(path, before);
}

fn chat_is_protected(path: &Path, before: &[u8]) {
    assert!(ChatSettings::load_from(path).is_err(), "{}: carregou", path.display());
    assert!(ChatSettings::provider(1).save_to(path).is_err(), "{}: gravou", path.display());
    assert_kept(path, before);
}

fn memory_is_protected(path: &Path, before: &[u8]) {
    assert!(memory::load_from(path).is_err(), "{}: carregou", path.display());
    assert!(matches!(remember(path, "gosta de chá"), memory::Kept::Unavailable(_)), "{}: gravou", path.display());
    let _ = memory::create_at(path);
    assert_kept(path, before);
}

#[test]
fn missing_files_use_defaults_and_can_be_created() {
    let t = Temp::new("missing");
    let (config, chat, mem) = (t.0.join("config.ini"), t.0.join("chat.ini"), t.0.join("memoria.txt"));
    Config::load_from(&config).unwrap().save_to(&config).unwrap();
    ChatSettings::load_from(&chat).unwrap().save_to(&chat).unwrap();
    assert_eq!(memory::load_from(&mem), Ok(Vec::new()));
    assert_eq!(remember(&mem, "gosta de chá"), SAVED);
    assert_eq!(memory::load_from(&mem), Ok(vec!["(22/12) gosta de chá".into()]));
}

#[test]
fn empty_files_count_as_defaults() {
    let t = Temp::new("empty");
    let (config, chat, mem) = (t.file("config.ini", b""), t.file("chat.ini", b""), t.file("memoria.txt", b""));
    Config::load_from(&config).unwrap().save_to(&config).unwrap();
    assert_eq!(ChatSettings::load_from(&chat), Ok(ChatSettings::provider(0)));
    assert_eq!(memory::load_from(&mem), Ok(Vec::new()));
}

#[test]
fn valid_utf8_with_and_without_bom_is_read() {
    let t = Temp::new("bom");
    for bom in ["", "\u{feff}"] {
        let config = t.file("config.ini", format!("{bom}mascot=zeze\n").as_bytes());
        assert_eq!(Config::load_from(&config).unwrap().mascot, "zeze");
        let chat = t.file("chat.ini", format!("{bom}model=ação\n").as_bytes());
        assert_eq!(ChatSettings::load_from(&chat).unwrap().model, "ação");
        let mem = t.file("memoria.txt", format!("{bom}# título\n(01/09) gosta de café\n").as_bytes());
        assert_eq!(memory::load_from(&mem), Ok(vec!["(01/09) gosta de café".into()]));
    }
}

#[test]
fn what_the_app_writes_is_always_accepted() {
    let t = Temp::new("round-trip");
    let path = t.0.join("config.ini");
    let mut config = Config::parse("");
    config.birthday = Some((25, 12));
    config.buddy = "lance".into();
    config.plugins.push(crate::plugins::Enabled {
        id: "curiosidades".into(),
        fingerprint: "a".repeat(64),
        internet: true,
        folders: vec![crate::folders::Access { path: r"C:\notas".into(), write: true }],
    });
    config.companion.reminders.push(crate::companion::Reminder {
        on: true,
        minutes: 30,
        kind: crate::companion::ReminderKind::Custom("Conferir | o e-mail".into()),
    });
    config.save_to(&path).unwrap();
    Config::load_from(&path).unwrap().save_to(&path).unwrap();
    for i in 0..super::PROVIDERS.len() {
        let chat = t.0.join(format!("chat{i}.ini"));
        ChatSettings::provider(i).save_to(&chat).unwrap();
        assert_eq!(ChatSettings::load_from(&chat), Ok(ChatSettings::provider(i)));
    }
    // O fato mais comprido possível, com a data na frente, volta inteiro.
    let mem = t.0.join("memoria.txt");
    assert_eq!(remember(&mem, &"x".repeat(140)), SAVED);
    assert_eq!(memory::load_from(&mem), Ok(vec![format!("(22/12) {}", "x".repeat(140))]));
}

#[test]
fn a_retired_setting_from_older_versions_is_still_accepted() {
    let t = Temp::new("legacy");
    assert!(Config::load_from(&t.file("config.ini", b"summary_hour=18\nmascot=lance\n")).is_ok());
}

#[test]
fn bad_encodings_and_oversize_files_are_never_overwritten() {
    for (name, bytes) in unreadable() {
        let t = Temp::new(name);
        config_is_protected(&t.file("config.ini", &bytes), &bytes);
        chat_is_protected(&t.file("chat.ini", &bytes), &bytes);
        memory_is_protected(&t.file("memoria.txt", &bytes), &bytes);
    }
}

#[test]
fn malformed_config_is_never_overwritten() {
    let lines = [
        "isto não é uma linha de configuração",
        "cor=azul",
        "size=gigante",
        "speed=rápido",
        "birthday=31/31",
        "theme=rosa",
        "reminder=on|abc|x",
        "reminder=on|30",
        "plugin=curiosidades|123",
        "plugin=conversa|internet|banana",
    ];
    for (i, line) in lines.iter().enumerate() {
        let t = Temp::new(&format!("bad-config-{i}"));
        let bytes = format!("mascot=zeze\n{line}\n").into_bytes();
        config_is_protected(&t.file("config.ini", &bytes), &bytes);
    }
}

#[test]
fn malformed_chat_is_never_overwritten() {
    for (i, line) in ["texto solto", "api_bsae=https://x", "max_tokens=muitos", "{\"model\": \"x\"}"].iter().enumerate() {
        let t = Temp::new(&format!("bad-chat-{i}"));
        let bytes = format!("model=m\n{line}\n").into_bytes();
        chat_is_protected(&t.file("chat.ini", &bytes), &bytes);
    }
}

#[test]
fn memory_that_would_be_cut_on_rewrite_is_never_overwritten() {
    let too_many: String = (0..31).map(|i| format!("fato {i}\n")).collect();
    let too_long = format!("{}\n", "y".repeat(200));
    for (name, text) in [("many", too_many), ("long", too_long)] {
        let t = Temp::new(name);
        memory_is_protected(&t.file("memoria.txt", text.as_bytes()), text.as_bytes());
    }
}

#[test]
fn a_locked_file_is_never_overwritten() {
    let t = Temp::new("locked");
    let bytes = b"mascot=zeze\n";
    let (config, chat, mem) = (t.file("config.ini", bytes), t.file("chat.ini", b"model=m\n"), t.file("memoria.txt", b"fato\n"));
    {
        // Aberto sem compartilhar: qualquer leitura falha, sem mexer em permissões.
        let hold = |p: &Path| fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
        let _locks = (hold(&config), hold(&chat), hold(&mem));
        assert!(Config::load_from(&config).is_err());
        assert!(ChatSettings::load_from(&chat).is_err());
        assert!(memory::load_from(&mem).is_err());
        assert!(matches!(remember(&mem, "novo"), memory::Kept::Unavailable(_)));
    }
    // Liberado depois: o que está na memória do app veio do padrão, então segue sem gravar.
    assert!(Config::parse("").save_to(&config).is_err());
    assert!(ChatSettings::provider(1).save_to(&chat).is_err());
    assert_kept(&config, bytes);
    assert_kept(&chat, b"model=m\n");
    assert_kept(&mem, b"fato\n");
    // A memória é relida antes de cada gravação: pode voltar sem reabrir o app.
    assert_eq!(remember(&mem, "novo"), SAVED);
}

#[test]
fn a_path_that_is_not_a_file_is_an_error() {
    let t = Temp::new("directory");
    let path = t.0.join("config.ini");
    fs::create_dir(&path).unwrap();
    assert!(Config::load_from(&path).is_err());
    assert!(ChatSettings::load_from(&path).is_err());
    assert!(memory::load_from(&path).is_err());
}

#[test]
fn a_file_broken_while_the_app_runs_is_not_overwritten() {
    let t = Temp::new("broken-later");
    let (config, chat) = (t.file("config.ini", b"mascot=zeze\n"), t.file("chat.ini", b"model=m\n"));
    let (loaded_config, loaded_chat) = (Config::load_from(&config).unwrap(), ChatSettings::load_from(&chat).unwrap());
    let ansi = b"mascot=jo\xe3o\n";
    t.file("config.ini", ansi);
    t.file("chat.ini", ansi);
    assert!(loaded_config.save_to(&config).is_err());
    assert!(loaded_chat.save_to(&chat).is_err());
    assert_kept(&config, ansi);
    assert_kept(&chat, ansi);
}

/// A tela de Configurações usa isto para não travar o OK por causa do chat.ini.
#[test]
fn a_blocked_chat_file_stays_blocked_even_after_it_is_fixed() {
    let t = Temp::new("writable");
    let path = t.0.join("chat.ini");
    assert!(ChatSettings::writable_at(&path).is_ok());
    t.file("chat.ini", b"texto solto\n");
    assert!(ChatSettings::writable_at(&path).is_err());
    t.file("chat.ini", b"model=m\n");
    assert!(ChatSettings::writable_at(&path).is_err());
}

#[test]
fn state_unreadable_bytes_are_never_overwritten() {
    for (name, bytes) in unreadable() {
        for load_first in [false, true] {
            let t = Temp::new(&format!("state-unreadable-{name}-{load_first}"));
            let path = t.file("state.ini", &bytes);
            if load_first {
                assert!(super::read_state_from(&path).is_err(), "{name}");
            }
            let error = super::write_state_to(&path, "day=20261222\nwater=0\n").expect_err(name);
            assert!(error.contains("state.ini"), "{error}");
            assert_kept(&path, &bytes);
        }
    }
}

#[test]
fn state_failed_read_remains_blocked_after_the_file_becomes_readable() {
    let t = Temp::new("state-repaired");
    let path = t.file("state.ini", b"history=caf\xe9\n");
    assert!(super::read_state_from(&path).is_err());
    let repaired = b"day=20261222\nwater=4\naffection=75.0\nhistory=20261221:3600:2:8\n";
    fs::write(&path, repaired).unwrap();
    assert_eq!(super::read_state_from(&path).unwrap().as_bytes(), repaired);
    assert!(super::write_state_to(&path, "day=20261222\nwater=0\n").is_err());
    assert_kept(&path, repaired);
    // Mover/apagar o arquivo também não torna seguros os contadores de fallback.
    fs::remove_file(&path).unwrap();
    assert!(super::write_state_to(&path, "water=0\n").is_err());
    assert!(!path.exists());
}

#[test]
fn state_missing_and_empty_files_keep_first_run_writable() {
    let t = Temp::new("state-first-run");
    for (name, empty) in [("missing", false), ("empty", true)] {
        let path = t.0.join(name).join("state.ini");
        if empty {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"").unwrap();
        }
        assert_eq!(super::read_state_from(&path).unwrap(), "");
        let original = crate::companion::Companion::new(Config::parse("").companion, 20261222);
        super::write_state_to(&path, &original.save_string()).unwrap();
        let mut loaded = crate::companion::Companion::new(Config::parse("").companion, 20261222);
        loaded.load_string(&super::read_state_from(&path).unwrap());
        assert_eq!(loaded.save_string(), original.save_string());
    }
}

#[test]
fn state_bom_crlf_history_and_affection_round_trip_without_changing_the_parser() {
    let t = Temp::new("state-compatible");
    for (name, bom) in [("plain", ""), ("bom", "\u{feff}")] {
        let text = format!("{bom}day=20261222\r\nwater=4\r\naffection=77.5\r\n# comentário\r\nhistory=20261221:1800:1:5,lixo\r\n");
        let path = t.file(&format!("{name}.ini"), text.as_bytes());
        let mut loaded = crate::companion::Companion::new(Config::parse("").companion, 20261222);
        loaded.load_string(&super::read_state_from(&path).unwrap());
        assert_eq!(loaded.stats.water, 4);
        assert_eq!(loaded.affection, 77.5);
        assert_eq!(loaded.history.len(), 1); // mantém a tolerância histórica a entradas ruins
        assert_eq!(loaded.history[0].day, 20261221);
        assert_eq!(loaded.history[0].water, 5);
        let saved = loaded.save_string();
        super::write_state_to(&path, &saved).unwrap();
        assert_eq!(super::read_state_from(&path).unwrap(), saved);
    }
}

#[test]
fn state_locked_reads_preserve_bytes_and_stay_blocked_after_unlock() {
    let t = Temp::new("state-locked");
    let before = b"day=20261222\nwater=4\naffection=77.5\n";
    for (name, load_first) in [("startup", true), ("autosave", false)] {
        let path = t.file(&format!("{name}.ini"), before);
        if !load_first {
            assert!(super::read_state_from(&path).is_ok());
        }
        {
            // Sem ACL: compartilhamento exclusivo só deste arquivo inventado.
            let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
            if load_first {
                assert!(super::read_state_from(&path).is_err());
            }
            assert!(super::write_state_to(&path, "water=0\n").is_err());
        }
        assert!(super::write_state_to(&path, "water=0\n").is_err());
        assert_kept(&path, before);
    }
}

#[test]
fn state_corrupted_after_a_successful_load_is_not_overwritten() {
    let t = Temp::new("state-late-corruption");
    let path = t.file("state.ini", b"water=4\n");
    assert!(super::read_state_from(&path).is_ok());
    let corrupted = b"history=jo\xe3o\n";
    fs::write(&path, corrupted).unwrap();
    assert!(super::write_state_to(&path, "water=5\n").is_err());
    assert_kept(&path, corrupted);
}

#[test]
fn state_directory_is_preserved_as_an_error_instead_of_a_missing_file() {
    let t = Temp::new("state-directory");
    let path = t.0.join("state.ini");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("sentinela.txt"), b"preserve").unwrap();
    assert!(super::read_state_from(&path).is_err());
    assert!(super::write_state_to(&path, "water=0\n").is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read(path.join("sentinela.txt")).unwrap(), b"preserve");
}

#[test]
fn state_write_only_failure_can_recover_without_repeating_the_warning() {
    let t = Temp::new("state-write-failure");
    let before = b"day=20261222\nwater=4\n";
    let path = t.file("state.ini", before);
    assert!(super::read_state_from(&path).is_ok());
    let mut warned = false;
    assert!(super::state_save_warning(Ok(()), &mut warned).is_none());
    assert!(!warned);
    {
        // Permite leitura; só a substituição falha. Não muda permissões do arquivo.
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        let error = super::write_state_to(&path, "water=5\n").unwrap_err();
        let warning = super::state_save_warning(Err(error.clone()), &mut warned).unwrap();
        assert!(warning.contains(&error) && warning.contains("sessão"));
        assert!(super::state_save_warning(Err(error), &mut warned).is_none());
        assert_kept(&path, before);
    }
    // Os dados foram lidos: uma falha só da gravação não impõe bloqueio permanente.
    let result = super::write_state_to(&path, "water=5\n");
    assert!(result.is_ok());
    assert!(super::state_save_warning(result, &mut warned).is_none());
    assert_eq!(fs::read(&path).unwrap(), b"water=5\n");
    assert!(super::state_save_warning(Err("outra falha".into()), &mut warned).is_none());
    // Se a leitura inicial já foi avisada pelo App, o autosave não repete o aviso.
    let mut load_warned = true;
    assert!(super::state_save_warning(Err("falha de leitura".into()), &mut load_warned).is_none());
}

#[test]
fn state_failure_during_logoff_is_persisted_for_the_next_start() {
    let t = Temp::new("state-logoff-notice");
    let before = b"day=20261222\nwater=4\n";
    let state = t.file("state.ini", before);
    assert!(super::read_state_from(&state).is_ok());
    let notice = t.0.join("avisos-saida.json");
    let mut warnings = crate::notices::Warnings::new(Some(notice.clone()));
    warnings.close(true);
    {
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(&state).unwrap();
        let mut warned = false;
        warnings.extend(super::state_save_warning(super::write_state_to(&state, "water=5\n"), &mut warned));
        warnings.persist().unwrap();
        assert_kept(&state, before);
    }
    drop(warnings);
    let mut next = crate::notices::Warnings::new(Some(notice));
    next.load().unwrap();
    let shown = next.begin_display().unwrap();
    assert!(shown.contains("state.ini") && shown.contains("último encerramento"));
    next.finish_display(true).unwrap();
    assert!(next.begin_display().is_none());
}
