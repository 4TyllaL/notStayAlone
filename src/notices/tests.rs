//! Só arquivos e avisos inventados; nunca resolve o APPDATA real.
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};

use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir();
        assert!(root.is_absolute());
        loop {
            let path = root.join(format!("stayalone-notices-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("pasta temporária: {e}"),
            }
        }
    }
    fn path(&self) -> PathBuf { self.0.join("avisos-saida.json") }
    fn queue(&self) -> Warnings { Warnings::new(Some(self.path())) }
}

impl Drop for Temp {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn a_shutdown_warning_survives_restart_until_display_is_confirmed() {
    let t = Temp::new();
    let mut exiting = t.queue();
    exiting.push("falha inventada ao salvar state.ini".into());
    exiting.close(false);
    exiting.persist().unwrap();
    drop(exiting);
    let mut next = t.queue();
    next.load().unwrap();
    assert!(next.begin_display().is_some(), "o aviso foi perdido ao encerrar");
    // Sem confirmação, nem uma nova inicialização pode esquecer o aviso.
    drop(next);
    let mut again = t.queue();
    again.load().unwrap();
    assert!(again.begin_display().is_some());
    again.finish_display(true).unwrap();
    let mut last = t.queue();
    last.load().unwrap();
    assert!(last.begin_display().is_none());
}

#[test]
fn logoff_persists_an_inflight_dialog_and_the_remaining_queue_without_new_modals() {
    let t = Temp::new();
    let mut q = t.queue();
    q.push("primeiro".into());
    q.push("segundo".into());
    assert_eq!(q.begin_display().as_deref(), Some("primeiro"));
    assert!(q.begin_display().is_none(), "flush reentrante não abre outro diálogo");
    q.close(true);
    q.persist().unwrap();
    assert!(q.begin_display().is_none());
    let mut next = t.queue();
    next.load().unwrap();
    assert!(next.begin_display().is_some(), "o diálogo em andamento não foi persistido");
    next.finish_display(true).unwrap();
    assert!(next.begin_display().is_some(), "o resto da fila foi perdido");
}

#[test]
fn failed_display_is_deferred_without_reopening_a_dialog_in_the_same_process() {
    let t = Temp::new();
    let mut q = t.queue();
    q.push("diálogo indisponível".into());
    assert!(q.begin_display().is_some());
    q.finish_display(false).unwrap();
    assert!(q.begin_display().is_none());
    let mut next = t.queue();
    next.load().unwrap();
    assert!(next.begin_display().is_some());
}

#[test]
fn repeated_end_session_and_destroy_merge_without_duplicates_or_clearing_older_notices() {
    let t = Temp::new();
    let mut old = t.queue();
    old.push("anterior".into());
    old.persist().unwrap();
    let mut q = t.queue();
    q.push("novo".into());
    q.push("novo".into());
    q.close(true);
    q.persist().unwrap();
    let once = fs::read(t.path()).unwrap();
    q.close(false);
    q.persist().unwrap();
    assert_eq!(fs::read(t.path()).unwrap(), once);
    assert_eq!(read(&t.path()).unwrap(), ["anterior", "novo"]);
    t.queue().persist().unwrap(); // Fila vazia não apaga o que ainda não foi visto.
    assert_eq!(fs::read(t.path()).unwrap(), once);
}

#[test]
fn acknowledgement_keeps_notices_added_after_the_initial_load() {
    let t = Temp::new();
    let mut q = t.queue();
    q.push("primeiro".into());
    q.persist().unwrap();
    let mut viewer = t.queue();
    viewer.load().unwrap();
    assert!(viewer.begin_display().is_some());
    let mut late = t.queue();
    late.push("outro aviso ainda não exibido".into());
    late.persist().unwrap();
    viewer.finish_display(true).unwrap();
    assert_eq!(read(&t.path()).unwrap(), ["outro aviso ainda não exibido"]);
}

#[test]
fn failed_acknowledgement_preserves_the_record_for_replay() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Temp::new();
    let mut q = t.queue();
    q.push("exibido mas não confirmado".into());
    q.persist().unwrap();
    let before = fs::read(t.path()).unwrap();
    let mut viewer = t.queue();
    viewer.load().unwrap();
    viewer.begin_display().unwrap();
    {
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(t.path()).unwrap();
        assert!(viewer.finish_display(true).is_err());
        assert_eq!(fs::read(t.path()).unwrap(), before);
    }
    let mut next = t.queue();
    next.load().unwrap();
    assert!(next.begin_display().is_some());
}

#[test]
fn failed_persistence_retains_memory_and_the_file_without_timer_retries() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = Temp::new();
    let mut old = t.queue();
    old.push("anterior".into());
    old.persist().unwrap();
    let before = fs::read(t.path()).unwrap();
    let mut q = t.queue();
    q.push("não perca este aviso".into());
    q.close(false);
    {
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(t.path()).unwrap();
        assert!(q.persist().is_err());
        assert!(q.exit_problem().unwrap().contains("não perca este aviso"));
        assert_eq!(fs::read(t.path()).unwrap(), before);
    }
    // Mesmo já desbloqueado, um flush de timer não tenta gravar de novo.
    assert!(q.persist().is_err());
    assert_eq!(fs::read(t.path()).unwrap(), before);
    q.close(true); // Uma nova etapa de encerramento pode tentar outra vez.
    assert!(q.exit_problem().is_none(), "logoff não deve abrir fallback modal");
    q.persist().unwrap();
    assert_eq!(read(&t.path()).unwrap(), ["anterior", "não perca este aviso"]);
}

#[test]
fn invalid_or_unreadable_records_are_never_reset_or_partially_overwritten() {
    for bytes in [
        b"".to_vec(), b"{".to_vec(), b"[]".to_vec(),
        br#"{"version":2,"warnings":[]}"#.to_vec(),
        br#"{"version":1,"warnings":["bom",false]}"#.to_vec(),
        br#"{"version":1,"warnings":[""]}"#.to_vec(),
        br#"{"version":1,"warnings":["\u0000"]}"#.to_vec(),
        br#"{"version":1,"warnings":[],"extra":true}"#.to_vec(),
        vec![0xff, 0xfe], vec![b'x'; config::MAX_FILE as usize + 1],
    ] {
        let t = Temp::new();
        fs::write(t.path(), &bytes).unwrap();
        let mut q = t.queue();
        assert!(q.load().is_err());
        q.push("novo aviso".into());
        assert!(q.persist().is_err());
        assert_eq!(fs::read(t.path()).unwrap(), bytes);
    }
}

#[test]
fn limits_refuse_partial_persistence_and_paths_must_be_available() {
    let t = Temp::new();
    let mut old = t.queue();
    old.push("preserve".into());
    old.persist().unwrap();
    let before = fs::read(t.path()).unwrap();
    let mut big = t.queue();
    big.push("x".repeat(config::MAX_FILE as usize + 1));
    assert!(big.persist().is_err());
    assert_eq!(fs::read(t.path()).unwrap(), before);
    let mut many = t.queue();
    many.extend((0..MAX_NOTICES).map(|n| format!("aviso {n}")));
    assert!(many.persist().is_err());
    assert_eq!(fs::read(t.path()).unwrap(), before);
    let mut missing = Warnings::new(None);
    missing.push("sem pasta".into());
    assert!(missing.persist().is_err());
    assert!(missing.exit_problem().is_some());
}

#[test]
fn unicode_newlines_and_json_characters_round_trip_without_touching_neighbors() {
    let t = Temp::new();
    let neighbor = t.0.join("state.ini");
    fs::write(&neighbor, b"water=4\n").unwrap();
    let text = "João: C:\\teste\\arquivo\n\"aspas\"\r\ntab\tfim";
    let mut q = t.queue();
    q.push(text.into());
    q.persist().unwrap();
    assert_eq!(read(&t.path()).unwrap(), [text]);
    assert_eq!(fs::read(neighbor).unwrap(), b"water=4\n");
}

#[test]
fn a_late_warning_after_closing_is_persisted_without_opening_a_dialog() {
    let t = Temp::new();
    let mut q = t.queue();
    q.close(false);
    q.persist().unwrap();
    assert!(!t.path().exists());
    q.push("worker terminou durante o encerramento".into());
    assert!(q.begin_display().is_none());
    q.persist().unwrap();
    assert_eq!(read(&t.path()).unwrap(), ["worker terminou durante o encerramento"]);
}
