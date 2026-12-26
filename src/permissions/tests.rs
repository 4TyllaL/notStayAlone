//! SA-033: permissões de mentira e diários em pastas temporárias exclusivas.
//! Nenhuma ACL real, perfil ou registro é alterado.

use std::{cell::RefCell, collections::{HashMap, HashSet}, fs, path::PathBuf};

use super::*;
use crate::sandbox::Exposure;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self::new_in(&std::env::temp_dir(), name, &NEXT)
    }
    fn new_in(root: &std::path::Path, name: &str, next: &AtomicU64) -> Temp {
        assert!(root.is_absolute());
        assert!(!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')));
        loop {
            let seq = next.fetch_add(1, Ordering::Relaxed);
            let dir = root.join(format!("stayalone-sa033-{}-{seq}-{name}", std::process::id()));
            // Criação exclusiva: nunca apague/reutilize uma pasta de outra fixture
            // ou de uma execução anterior que tenha usado o mesmo PID.
            match fs::create_dir(&dir) {
                Ok(()) => return Temp(dir),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("não consegui criar a pasta de teste {}: {e}", dir.display()),
            }
        }
    }
    fn journal(&self) -> PathBuf {
        self.0.join("permissoes.ini")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn temp_fixtures_leave_preexisting_candidates_untouched() {
    let root = Temp::new("fixture-occupied-root");
    let candidate = |seq| root.0.join(format!("stayalone-sa033-{}-{seq}-occupied", std::process::id()));
    let occupied_dir = candidate(0);
    fs::create_dir(&occupied_dir).unwrap();
    fs::write(occupied_dir.join("sentinela.txt"), b"preserve a pasta").unwrap();
    let occupied_file = candidate(1);
    fs::write(&occupied_file, b"preserve o arquivo").unwrap();
    let fixture = Temp::new_in(&root.0, "occupied", &AtomicU64::new(0));
    assert_eq!(fixture.0, candidate(2));
    let owned = fixture.0.clone();
    drop(fixture);
    assert!(!owned.exists());
    assert_eq!(fs::read(occupied_dir.join("sentinela.txt")).unwrap(), b"preserve a pasta");
    assert_eq!(fs::read(occupied_file).unwrap(), b"preserve o arquivo");
}

#[test]
fn temp_fixtures_with_the_same_label_do_not_delete_each_others_files() {
    let first = Temp::new("fixture-same-label");
    fs::write(first.journal(), b"primeiro").unwrap();
    let second = Temp::new("fixture-same-label");
    assert_ne!(first.0, second.0);
    assert_eq!(fs::read(first.journal()).unwrap(), b"primeiro");
    fs::write(second.journal(), b"segundo").unwrap();
    let first_path = first.0.clone();
    drop(first);
    assert!(!first_path.exists());
    assert_eq!(fs::read(second.journal()).unwrap(), b"segundo");
    let second_path = second.0.clone();
    drop(second);
    assert!(!second_path.exists());
}

#[test]
fn temp_fixtures_with_the_same_label_are_isolated_across_threads() {
    const WORKERS: usize = 8;
    let start = std::sync::Arc::new(std::sync::Barrier::new(WORKERS));
    let workers: Vec<_> = (0..WORKERS)
        .map(|i| {
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                let fixture = Temp::new("fixture-parallel");
                let text = format!("diário do worker {i}");
                fs::write(fixture.journal(), text.as_bytes()).unwrap();
                (fixture, text)
            })
        })
        .collect();
    // Junte todas as threads antes de propagar uma falha; nenhuma fica mexendo
    // nas pastas depois que o teste já terminou.
    let results: Vec<_> = workers.into_iter().map(|worker| worker.join()).collect();
    let mut fixtures: Vec<_> = results.into_iter().map(Result::unwrap).collect();
    let paths: HashSet<_> = fixtures.iter().map(|(fixture, _)| fixture.0.clone()).collect();
    assert_eq!(paths.len(), WORKERS);
    let (removed, _) = fixtures.pop().unwrap();
    drop(removed);
    for (fixture, text) in &fixtures {
        assert_eq!(fs::read(fixture.journal()).unwrap(), text.as_bytes());
    }
    drop(fixtures);
    assert!(paths.iter().all(|path| !path.exists()));
}

#[derive(Default)]
struct Fake {
    access: RefCell<HashMap<Key, Presence>>,
    refuse: bool,
    silently_ignore: bool,
    blind: bool,
    missing: bool,
    stuck: bool,
    exposed: Option<Result<Exposure, ()>>,
    writable: RefCell<HashSet<Key>>,
    journal_seen: RefCell<Option<Vec<Key>>>,
    journal: Option<PathBuf>,
    calls: RefCell<Vec<&'static str>>,
}

impl Acl for Fake {
    fn revoke(&self, id: &str, folder: &str) -> Result<(), String> {
        self.calls.borrow_mut().push("revoke");
        if let Some(j) = &self.journal {
            *self.journal_seen.borrow_mut() = Some(pending(j));
        }
        if self.refuse {
            return Err("acesso negado".into());
        }
        if !self.silently_ignore {
            self.access.borrow_mut().remove(&key(id, folder));
        }
        Ok(())
    }
    fn grant(&self, id: &str, folder: &str, write: bool) -> Result<(), String> {
        self.calls.borrow_mut().push("grant");
        if self.refuse {
            return Err("acesso negado".into());
        }
        self.access.borrow_mut().insert(key(id, folder), Presence::Explicit);
        if write {
            self.writable.borrow_mut().insert(key(id, folder));
        } else if !self.silently_ignore {
            self.writable.borrow_mut().remove(&key(id, folder));
        }
        Ok(())
    }
    fn presence(&self, id: &str, folder: &str) -> Result<Presence, String> {
        if self.blind {
            return Err("não deu para ler".into());
        }
        Ok(*self.access.borrow().get(&key(id, folder)).unwrap_or(&Presence::None))
    }
    fn ensure(&self, id: &str, folder: &str, write: bool) -> Result<(), String> {
        self.grant(id, folder, write)
    }
    fn writes(&self, id: &str, folder: &str) -> Result<bool, String> {
        if self.blind {
            return Err("não deu para ler".into());
        }
        Ok(self.writable.borrow().contains(&key(id, folder)))
    }
    fn stop(&self, _: &str) -> Result<(), String> {
        self.calls.borrow_mut().push("stop");
        match self.stuck {
            true => Err("continua rodando".into()),
            false => Ok(()),
        }
    }
    fn exposure(&self, _: &str) -> Result<Option<Exposure>, String> {
        match self.exposed {
            Some(Err(())) => Err("não deu para ler".into()),
            other => Ok(other.and_then(Result::ok)),
        }
    }
    fn exists(&self, _: &str) -> bool {
        !self.missing
    }
}

fn key(id: &str, folder: &str) -> Key {
    (id.into(), folder.into())
}

fn granted(fake: &Fake) {
    fake.access.borrow_mut().insert(key("p", r"C:\notas"), Presence::Explicit);
}

fn revoke(fake: &Fake, t: &Temp) -> Vec<String> {
    apply(fake, &t.journal(), &[key("p", r"C:\notas")], &[], &[], false)
}

#[test]
fn a_verified_removal_is_silent_and_forgotten() {
    let t = Temp::new("ok");
    let fake = Fake { journal: Some(t.journal()), ..Default::default() };
    granted(&fake);
    assert_eq!(revoke(&fake, &t), Vec::<String>::new());
    // O pedido estava anotado antes de mexer na permissão.
    assert_eq!(*fake.journal_seen.borrow(), Some(vec![key("p", r"C:\notas")]));
    assert!(pending(&t.journal()).is_empty());
}

#[test]
fn anything_not_verified_stays_recorded_and_is_reported() {
    for (name, fake) in [
        ("refused", Fake { refuse: true, ..Default::default() }),
        ("ignored", Fake { silently_ignore: true, ..Default::default() }),
        ("blind", Fake { blind: true, ..Default::default() }),
        ("missing", Fake { missing: true, ..Default::default() }),
    ] {
        let t = Temp::new(name);
        granted(&fake);
        let problems = revoke(&fake, &t);
        assert_eq!(problems.len(), 1, "{name}: {problems:?}");
        assert!(problems[0].contains(r"C:\notas"), "{name}: {problems:?}");
        assert_eq!(pending(&t.journal()), vec![key("p", r"C:\notas")], "{name}");
    }
}

#[test]
fn a_missing_folder_is_not_repeated_at_every_start() {
    let t = Temp::new("quiet");
    let fake = Fake { missing: true, ..Default::default() };
    assert!(apply(&fake, &t.journal(), &[key("p", r"C:\notas")], &[], &[], true).is_empty());
    assert_eq!(pending(&t.journal()).len(), 1);
}

#[test]
fn a_pending_removal_succeeds_on_a_later_try() {
    let t = Temp::new("retry");
    let mut fake = Fake { refuse: true, ..Default::default() };
    granted(&fake);
    revoke(&fake, &t);
    fake.refuse = false;
    // Como no início do app: o diário sobreviveu.
    let left = pending(&t.journal());
    assert!(apply(&fake, &t.journal(), &left, &[], &[], true).is_empty());
    assert!(pending(&t.journal()).is_empty());
    assert!(fake.access.borrow().is_empty());
}

#[test]
fn approving_again_cancels_the_pending_removal() {
    let t = Temp::new("again");
    let mut fake = Fake { refuse: true, ..Default::default() };
    granted(&fake);
    revoke(&fake, &t);
    fake.refuse = false;
    let access = Access { path: r"C:\notas".into(), write: false };
    assert!(apply(&fake, &t.journal(), &[], &[("p".into(), access)], &[key("p", r"C:\notas")], false).is_empty());
    assert!(unapproved(&t.journal(), &[key("p", r"C:\notas")]).is_empty());
    // Retomada com a pasta aprovada: não tira o que você voltou a liberar.
    fake.calls.borrow_mut().clear();
    apply(&fake, &t.journal(), &[key("p", r"C:\notas")], &[], &[key("p", r"c:\NOTAS")], true);
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn inherited_access_from_an_approved_parent_is_forgotten_but_told() {
    let t = Temp::new("inherited");
    let fake = Fake { silently_ignore: true, ..Default::default() };
    fake.access.borrow_mut().insert(key("p", r"C:\notas\2026"), Presence::Inherited);
    let ask = [key("p", r"C:\notas\2026")];
    assert_eq!(apply(&fake, &t.journal(), &ask, &[], &[], false).len(), 1);
    let told = apply(&fake, &t.journal(), &ask, &[], &[key("p", r"C:\notas")], false);
    assert!(told.len() == 1 && told[0].contains("pasta acima"), "{told:?}");
    assert!(unapproved(&t.journal(), &[key("p", r"C:\notas")]).is_empty());
}

#[test]
fn a_failed_grant_is_reported() {
    let t = Temp::new("grant");
    let fake = Fake { refuse: true, ..Default::default() };
    let access = Access { path: r"C:\notas".into(), write: true };
    assert_eq!(apply(&fake, &t.journal(), &[], &[("p".into(), access)], &[], false).len(), 1);
}

#[test]
fn an_unreadable_journal_is_left_alone_and_the_removal_still_runs() {
    let t = Temp::new("journal");
    let bytes = b"p|C:\\jo\xe3o\n";
    fs::write(t.journal(), bytes).unwrap();
    let fake = Fake::default();
    granted(&fake);
    assert_eq!(revoke(&fake, &t).len(), 1);
    assert_eq!(fs::read(t.journal()).unwrap(), bytes);
    assert!(fake.access.borrow().is_empty());
}

/// Só leitura: pasta temporária nova e SID calculado, sem criar perfil nem mudar nada.
#[test]
fn a_fresh_folder_has_no_access_for_a_plugin() {
    let t = Temp::new("presence");
    assert_eq!(crate::sandbox::presence("sa033-inexistente", &t.0), Ok(Presence::None));
}

fn approval(write: bool) -> Vec<Enabled> {
    vec![Enabled { id: "p".into(), folders: vec![Access { path: r"C:\notas".into(), write }], ..Default::default() }]
}

fn run(fake: &Fake, gate: &Gate, t: &Temp, write: bool, since: u64) -> Result<(), String> {
    ensure_with(fake, gate, &t.journal(), "p", r"C:\notas", write, since)
}

fn close(fake: &Fake, t: &Temp, approved: &[Key]) -> Vec<String> {
    apply(fake, &t.journal(), &[], &[], approved, false)
}

/// "Testar", desmarcar e Salvar ou Cancelar: nenhuma das duas listas tem o plugin.
#[test]
fn access_given_to_test_an_unsaved_plugin_is_removed_on_close() {
    let t = Temp::new("testar");
    let (fake, gate) = (Fake::default(), Gate::default());
    run(&fake, &gate, &t, true, gate.seq()).unwrap();
    assert_eq!(pending(&t.journal()), vec![key("p", r"C:\notas")], "anotado antes de usar");
    assert!(close(&fake, &t, &[]).is_empty());
    assert!(fake.access.borrow().is_empty());
    assert!(pending(&t.journal()).is_empty());
}

/// O config foi salvo sem o plugin e o app morreu antes de retirar.
#[test]
fn a_removal_lost_in_a_crash_is_found_at_the_next_start() {
    let t = Temp::new("crash");
    let fake = Fake::default();
    let grant = ("p".to_string(), approval(true)[0].folders[0].clone());
    apply(&fake, &t.journal(), &[], &[grant], &[key("p", r"C:\notas")], false);
    assert!(apply(&fake, &t.journal(), &[], &[], &[], true).is_empty());
    assert!(fake.access.borrow().is_empty());
}

#[test]
fn approvals_from_before_the_record_existed_are_recorded() {
    let t = Temp::new("seed");
    let fake = Fake::default();
    assert!(close(&fake, &t, &[key("p", r"C:\notas")]).is_empty());
    assert_eq!(pending(&t.journal()), vec![key("p", r"C:\notas")]);
    assert!(fake.calls.borrow().is_empty(), "o que está aprovado não se toca");
    assert!(unapproved(&t.journal(), &[key("p", r"c:\NOTAS")]).is_empty());
    assert_eq!(unapproved(&t.journal(), &[]), vec![key("p", r"C:\notas")]);
}

#[test]
fn nothing_is_granted_that_cannot_be_recorded() {
    let t = Temp::new("norecord");
    fs::write(t.journal(), b"p|C:\\jo\xe3o\n").unwrap();
    let (fake, gate) = (Fake::default(), Gate::default());
    assert!(run(&fake, &gate, &t, false, gate.seq()).is_err());
    let grant = ("p".to_string(), approval(false)[0].folders[0].clone());
    assert!(!apply(&fake, &t.journal(), &[], &[grant], &[key("p", r"C:\notas")], false).is_empty());
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn a_run_asked_before_the_window_closed_only_gets_what_was_saved() {
    let t = Temp::new("late");
    let (fake, gate) = (Fake::default(), Gate::default());
    let before = gate.seq();
    gate.approve(&[]);
    assert!(run(&fake, &gate, &t, false, before).is_err(), "desmarcado");
    gate.approve(&approval(false));
    assert!(run(&fake, &gate, &t, true, before).is_err(), "rebaixado para leitura");
    run(&fake, &gate, &t, false, before).unwrap();
    // Pedida depois (um novo Testar): pode.
    run(&fake, &gate, &t, true, gate.seq()).unwrap();
}

#[test]
fn saving_always_reconciles_even_without_plugin_changes() {
    let main = fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/main.rs")).unwrap();
    let apply = &main[main.find("unsafe fn apply_settings").unwrap()..];
    assert!(apply.find("permissions::sync(").unwrap() < apply.find("if new.plugins != old.plugins").unwrap());
}

fn pair(folder: &str, write: bool) -> (String, Access) {
    ("p".into(), Access { path: folder.into(), write })
}

fn writing(folder: &str) -> Fake {
    let fake = Fake::default();
    fake.grant("p", folder, true).unwrap();
    fake.calls.borrow_mut().clear();
    fake
}

fn settle_read(fake: &Fake, t: &Temp, grant: bool, quiet: bool) -> Vec<String> {
    let read = [pair(r"C:\notas", false)];
    settle(fake, &t.journal(), &[], if grant { &read[..] } else { &[] }, &read, quiet)
}

#[test]
fn a_downgrade_that_takes_effect_is_silent() {
    let t = Temp::new("down");
    let fake = writing(r"C:\notas");
    assert!(settle_read(&fake, &t, true, false).is_empty());
    assert!(fake.writable.borrow().is_empty());
}

#[test]
fn a_downgrade_that_does_not_take_effect_says_write_access_remains() {
    for (name, change) in [("ignored", 0), ("refused", 1), ("blind", 2)] {
        let t = Temp::new(&format!("down-{name}"));
        let mut fake = writing(r"C:\notas");
        fake.silently_ignore = change == 0;
        fake.refuse = change == 1;
        fake.blind = change == 2;
        let problems = settle_read(&fake, &t, true, false);
        assert!(problems.iter().any(|p| p.contains("gravar") && p.contains(r"C:\notas")), "{name}: {problems:?}");
    }
}

/// "Testar" com gravação e voltar para leitura sem salvar, ou o app fechar no meio:
/// a aprovação não mudou, mas a pasta está com mais do que ela diz.
#[test]
fn write_access_left_on_a_read_only_approval_is_taken_back() {
    let t = Temp::new("leftover");
    let fake = writing(r"C:\notas");
    assert!(settle_read(&fake, &t, false, true).is_empty());
    assert!(fake.writable.borrow().is_empty());
}

#[test]
fn a_folder_already_read_only_is_not_rewritten() {
    let t = Temp::new("already");
    let fake = Fake::default();
    assert!(settle_read(&fake, &t, false, true).is_empty());
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn write_from_an_approved_parent_folder_is_expected() {
    let t = Temp::new("parent");
    let fake = writing(r"C:\notas\2026");
    let approved = [pair(r"C:\notas", true), pair(r"C:\notas\2026", false)];
    assert!(settle(&fake, &t.journal(), &[], &[], &approved, true).is_empty());
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn a_missing_read_only_folder_is_quiet_at_startup() {
    let t = Temp::new("down-missing");
    let mut fake = writing(r"C:\notas");
    fake.missing = true;
    assert!(settle_read(&fake, &t, false, true).is_empty());
    assert_eq!(settle_read(&fake, &t, false, false).len(), 1);
}

/// Só leitura, como o teste de presença: nada é criado nem mudado.
#[test]
fn a_fresh_folder_is_not_writable_by_a_plugin() {
    let t = Temp::new("writes");
    assert_eq!(crate::sandbox::can_write("sa033-inexistente", &t.0), Ok(false));
}

fn enabled(id: &str) -> Enabled {
    Enabled { id: id.into(), folders: vec![Access { path: r"C:\notas".into(), write: false }], ..Default::default() }
}

fn record(t: &Temp, keys: &[Key]) {
    write_journal(&t.journal(), keys).unwrap();
}

/// Apagou a pasta do plugin: ele some da lista e o acesso não pode ficar.
#[test]
fn a_removed_plugin_loses_its_folder_access() {
    let t = Temp::new("gone");
    let fake = Fake::default();
    fake.grant("p", r"C:\notas", false).unwrap();
    record(&t, &[key("p", r"C:\notas")]);
    let approved = installed_only(pairs(&[enabled("p")]), &["outro".into()]);
    assert!(settle(&fake, &t.journal(), &[], &[], &approved, true).is_empty());
    assert!(fake.access.borrow().is_empty());
    assert_eq!(installed_only(pairs(&[enabled("p")]), &["p".into()]).len(), 1);
}

#[test]
fn leftovers_are_what_is_recorded_without_a_valid_approval() {
    let t = Temp::new("left");
    record(&t, &[key("p", r"C:\notas"), key("sumido", r"C:\x"), key("novo", r"C:\y")]);
    let left = leftovers(&t.journal(), &[enabled("p"), enabled("sumido")], &["p".into(), "novo".into()]);
    assert_eq!(left, Ok(vec![key("sumido", r"C:\x"), key("novo", r"C:\y")]));
}

#[test]
fn an_unreadable_record_is_unknown_not_clean() {
    let t = Temp::new("unknown");
    fs::write(t.journal(), b"p|C:\\jo\xe3o\n").unwrap();
    let left = leftovers(&t.journal(), &[], &[]);
    assert!(left.is_err());
    assert!(notice(&left, &[]).unwrap().contains("Não sei"));
}

#[test]
fn the_notice_names_plugin_and_folder_and_says_when_it_was_removed() {
    assert_eq!(notice(&Ok(Vec::new()), &[]), None);
    let left = Ok(vec![key("sumido", r"C:\x"), key("p", r"C:\y")]);
    let text = notice(&left, &["p".into()]).unwrap();
    for part in ["sumido", r"C:\x", "plugin removido", r"C:\y"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!(text.matches("plugin removido").count(), 1);
}

#[test]
fn the_plugin_is_stopped_before_its_access_is_removed() {
    let t = Temp::new("stop");
    let fake = Fake::default();
    granted(&fake);
    assert!(revoke(&fake, &t).is_empty());
    assert_eq!(*fake.calls.borrow(), ["stop", "revoke"]);
}

#[test]
fn a_plugin_that_cannot_be_stopped_is_reported_and_stays_recorded() {
    let t = Temp::new("stuck");
    let fake = Fake { stuck: true, ..Default::default() };
    granted(&fake);
    let problems = revoke(&fake, &t);
    assert!(problems.iter().any(|p| p.contains("continua rodando")), "{problems:?}");
    assert_eq!(pending(&t.journal()), vec![key("p", r"C:\notas")]);
    assert!(fake.access.borrow().is_empty(), "a permissão é retirada mesmo assim");
}

#[test]
fn a_downgrade_stops_the_plugin_first() {
    for grant in [true, false] {
        let t = Temp::new(if grant { "stop-down" } else { "stop-left" });
        let fake = writing(r"C:\notas");
        assert!(settle_read(&fake, &t, grant, false).is_empty());
        assert_eq!(*fake.calls.borrow(), ["stop", "grant"], "grant={grant}");
        let mut stuck = writing(r"C:\notas");
        stuck.stuck = true;
        assert!(!settle_read(&stuck, &t, grant, false).is_empty(), "grant={grant}");
    }
}

#[test]
fn a_new_read_approval_stops_nothing() {
    let t = Temp::new("stop-new");
    let fake = Fake::default();
    assert!(settle_read(&fake, &t, true, false).is_empty());
    assert_eq!(*fake.calls.borrow(), ["grant"]);
}

#[test]
fn a_run_may_start_only_with_what_was_saved_since_it_was_asked() {
    let gate = Gate::default();
    let folders = [Access { path: r"C:\notas".into(), write: true }];
    let before = gate.seq();
    assert!(gate.allows_run("p", &folders, before), "nada fechou desde o pedido");
    gate.approve(&approval(false));
    assert!(!gate.allows_run("p", &folders, before));
    assert!(gate.allows_run("p", &[], before));
}

#[test]
fn a_removal_says_when_something_else_still_opens_the_folder() {
    for (name, exposed, word) in [
        ("all-apps", Ok(Exposure::AllApps), "todos os apps"),
        ("no-acl", Ok(Exposure::NoPermissions), "não tem permissões"),
        ("unknown", Err(()), "não consegui conferir"),
    ] {
        let t = Temp::new(name);
        let fake = Fake { exposed: Some(exposed), ..Default::default() };
        granted(&fake);
        let told = revoke(&fake, &t);
        assert!(told.len() == 1 && told[0].contains(word) && told[0].contains(r"C:\notas"), "{name}: {told:?}");
        // A permissão do plugin não existe mais (ou não há o que retirar): não repete para sempre.
        assert!(pending(&t.journal()).is_empty(), "{name}");
    }
}

/// Sem lista de permissões, reescrever deixaria você de fora.
#[test]
fn a_folder_without_permissions_is_not_rewritten() {
    let t = Temp::new("no-rewrite");
    let fake = Fake { exposed: Some(Ok(Exposure::NoPermissions)), ..Default::default() };
    revoke(&fake, &t);
    assert_eq!(*fake.calls.borrow(), ["stop"]);
}

#[test]
fn a_fresh_folder_is_not_exposed() {
    let t = Temp::new("exposure");
    assert_eq!(crate::sandbox::exposure(&t.0), Ok(None));
}

#[test]
fn malformed_ledgers_are_unknown_and_never_partially_rewritten() {
    for (case, bad) in [
        ("separator", "pasta sem separador"),
        ("empty-id", r"|C:\notas"),
        ("invalid-id", r"../p|C:\notas"),
        ("uppercase-id", r"P|C:\notas"),
        ("empty-folder", "p|"),
        ("relative", r"p|notas\pasta"),
        ("drive-relative", r"p|C:notas"),
        ("root-relative", r"p|\notas"),
        ("extra-field", r"p|C:\notas|extra"),
        ("control", "p|C:\\notas\t"),
    ] {
        let t = Temp::new(&format!("malformed-{case}"));
        let before = format!("p|C:\\antes\n{bad}\np|D:\\depois\n");
        fs::write(t.journal(), &before).unwrap();
        let error = read_journal(&t.journal()).expect_err(case);
        assert!(error.contains("permissoes.ini") && error.contains('2'), "{case}: {error}");
        assert!(error.contains("Não o apague") && error.contains("bloqueadas"), "{case}: {error}");
        let left = leftovers(&t.journal(), &[], &[]);
        assert!(left.is_err(), "{case}");
        assert!(notice(&left, &[]).unwrap().contains("Não sei"), "{case}");
        let fake = Fake::default();
        assert!(!settle(&fake, &t.journal(), &[], &[], &[], true).is_empty(), "{case}");
        assert!(fake.calls.borrow().is_empty(), "{case}: não retire só a parte legível");
        assert_eq!(fs::read(t.journal()).unwrap(), before.as_bytes(), "{case}");
    }
}

#[test]
fn malformed_ledgers_block_test_run_grants_without_overwriting_the_record() {
    let t = Temp::new("malformed-ensure");
    let before = b"p|C:\\notas\nlinha quebrada\n";
    fs::write(t.journal(), before).unwrap();
    let fake = Fake::default();
    assert!(run(&fake, &Gate::new(), &t, true, 0).is_err());
    assert!(fake.calls.borrow().is_empty());
    assert_eq!(fs::read(t.journal()).unwrap(), before);
}

#[test]
fn malformed_ledgers_block_sync_grants_and_downgrade_regrants() {
    let t = Temp::new("malformed-sync");
    let before = b"p|C:\\notas\nlinha quebrada\n";
    fs::write(t.journal(), before).unwrap();
    let fake = writing(r"C:\notas");
    let grant = [pair(r"D:\nova", true)];
    let approved = [pair(r"C:\notas", false), pair(r"D:\nova", true)];
    assert!(!settle(&fake, &t.journal(), &[], &grant, &approved, false).is_empty());
    assert!(!fake.calls.borrow().contains(&"grant"), "não libere nem reaplique sem registro válido");
    assert!(fake.writable.borrow().contains(&key("p", r"C:\notas")));
    assert_eq!(fs::read(t.journal()).unwrap(), before);
}

#[test]
fn a_read_only_repair_requires_its_own_recorded_grant() {
    let approved = [pair(r"C:\notas", false)];
    for recorded in [vec![], vec![key("outro", r"C:\notas")], vec![key("p", r"D:\outra")]] {
        let fake = writing(r"C:\notas");
        assert!(read_only(&fake, "p", r"C:\notas", &approved, &recorded).is_err());
        assert!(fake.calls.borrow().is_empty());
    }
    let fake = writing(r"C:\notas");
    assert!(read_only(&fake, "p", r"C:\notas", &approved, &[key("p", r"c:\NOTAS")]).is_ok());
    assert_eq!(*fake.calls.borrow(), ["stop", "grant"]);
}

#[test]
fn malformed_ledgers_still_allow_an_explicitly_requested_removal() {
    let t = Temp::new("malformed-revoke");
    let before = b"p|C:\\notas\nlinha quebrada\n";
    fs::write(t.journal(), before).unwrap();
    let fake = Fake::default();
    granted(&fake);
    assert!(!revoke(&fake, &t).is_empty());
    assert!(fake.access.borrow().is_empty());
    assert_eq!(*fake.calls.borrow(), ["stop", "revoke"]);
    assert_eq!(fs::read(t.journal()).unwrap(), before);
}

#[test]
fn a_corrected_ledger_can_be_retried_without_forgetting_recorded_access() {
    let t = Temp::new("malformed-repaired");
    let before = b"p|C:\\notas\nlinha quebrada\n";
    fs::write(t.journal(), before).unwrap();
    let fake = Fake::default();
    granted(&fake);
    assert!(!settle(&fake, &t.journal(), &[], &[], &[], true).is_empty());
    assert_eq!(fs::read(t.journal()).unwrap(), before);
    assert_eq!(fake.access.borrow().get(&key("p", r"C:\notas")), Some(&Presence::Explicit));
    // Reparo explícito do arquivo sintético, preservando a concessão conhecida.
    fs::write(t.journal(), b"p|C:\\notas\n").unwrap();
    assert!(settle(&fake, &t.journal(), &[], &[], &[], false).is_empty());
    assert!(fake.access.borrow().is_empty());
    assert!(read_journal(&t.journal()).unwrap().is_empty());
}

#[test]
fn ledger_format_keeps_missing_empty_bom_crlf_and_offline_paths_compatible() {
    let t = Temp::new("ledger-compatible");
    assert!(read_journal(&t.journal()).unwrap().is_empty());
    fs::write(t.journal(), b"").unwrap();
    assert!(read_journal(&t.journal()).unwrap().is_empty());
    let text = "\u{feff}plugin_2-x|Z:\\Pasta offline\\João e Ana\r\n\r\np|C:\\notas";
    fs::write(t.journal(), text).unwrap();
    assert_eq!(read_journal(&t.journal()).unwrap(), [key("plugin_2-x", r"Z:\Pasta offline\João e Ana"), key("p", r"C:\notas")]);
    assert_eq!(fs::read_to_string(t.journal()).unwrap(), text);
}
