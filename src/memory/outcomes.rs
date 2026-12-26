//! SA-032 / SA-034: resultados de gravação e exclusão, com dados inventados.
//! Só caminhos temporários explícitos; nunca chama forget_all no perfil real.

use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use super::*;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("stayalone-sa032-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
    fn memory(&self) -> PathBuf {
        self.0.join("memoria.txt")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn forget_failure_preserves_the_file_and_allows_an_explicit_retry() {
    let t = Temp::new("forget-locked");
    let path = t.memory();
    let before = b"# fatos inventados\nfato de teste\n";
    fs::write(&path, before).unwrap();
    {
        // Compartilha leitura, mas impede DeleteFile. Nenhuma ACL é alterada.
        let _held = fs::OpenOptions::new().read(true).share_mode(1).open(&path).unwrap();
        let error = forget_at(Some(&path)).expect_err("a exclusão falhou, mas o resultado disse sucesso");
        assert!(error.contains(&path.display().to_string()) && error.contains("tente de novo"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    assert_eq!(forget_at(Some(&path)), Ok(()));
    assert!(!path.exists());
}

#[test]
fn forget_without_a_data_path_is_an_error_instead_of_success() {
    let error = forget_at(None).unwrap_err();
    assert!(error.contains("%APPDATA%") && error.contains("tente de novo"), "{error}");
}

#[test]
fn forget_removes_only_the_memory_file_and_is_idempotent() {
    let t = Temp::new("forget-target");
    let path = t.memory();
    let neighbor = t.0.join("outras-anotacoes.txt");
    fs::write(&path, b"fato inventado\n").unwrap();
    fs::write(&neighbor, b"nao apagar").unwrap();
    assert_eq!(forget_at(Some(&path)), Ok(()));
    assert!(!path.exists());
    assert_eq!(forget_at(Some(&path)), Ok(()));
    assert!(t.0.is_dir());
    assert_eq!(fs::read(neighbor).unwrap(), b"nao apagar");
}

#[test]
fn forget_missing_parent_is_success_without_creating_a_directory() {
    let t = Temp::new("forget-missing-parent");
    let parent = t.0.join("ausente");
    assert_eq!(forget_at(Some(&parent.join("memoria.txt"))), Ok(()));
    assert!(!parent.exists());
}

#[test]
fn forget_can_delete_unreadable_memory_when_explicitly_requested() {
    let t = Temp::new("forget-unreadable");
    let path = t.memory();
    for bytes in [vec![0xff, 0xfe], vec![b'\0'], vec![b'x'; crate::config::MAX_FILE as usize + 1]] {
        fs::write(&path, &bytes).unwrap();
        assert!(load_from(&path).is_err());
        assert_eq!(forget_at(Some(&path)), Ok(()));
        assert!(!path.exists());
    }
}

#[test]
fn forget_directory_failure_never_recursively_removes_its_contents() {
    let t = Temp::new("forget-directory");
    let path = t.memory();
    fs::create_dir(&path).unwrap();
    let sentinel = path.join("sentinela.txt");
    fs::write(&sentinel, b"preserve").unwrap();
    let error = forget_at(Some(&path)).unwrap_err();
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(path.is_dir());
    assert_eq!(fs::read(sentinel).unwrap(), b"preserve");
}

/// O caminho inteiro de uma resposta da IA, como o app faz.
fn answer(path: &Path, enabled: bool, reply: &str) -> (Kept, String, String) {
    let (shown, facts, rejected) = split_reply(reply);
    let kept = keep(Some(path), enabled, &facts, rejected, "22/12");
    let (bubble, history) = reply_text(&shown, &kept);
    (kept, bubble, history)
}

fn claims_success(text: &str) -> bool {
    text.contains(tr("Anotado!"))
}

#[test]
fn memory_off_saves_nothing_and_says_so() {
    let t = Temp::new("off");
    let (kept, bubble, _) = answer(&t.memory(), false, "LEMBRAR: gosta de chá");
    assert_eq!(kept, Kept::Off);
    assert_eq!(bubble, tr("A memória está desligada: não guardei isso."));
    assert!(!t.memory().exists());
}

#[test]
fn a_reply_without_facts_never_claims_anything() {
    let t = Temp::new("nofacts");
    for reply in ["", "LEMBRAR:   ", "\n"] {
        let (kept, bubble, _) = answer(&t.memory(), true, reply);
        assert_eq!(kept, Kept::NoFacts);
        assert!(!claims_success(&bubble), "{bubble}");
    }
    assert_eq!(answer(&t.memory(), true, "Oi!"), (Kept::NoFacts, "Oi!".into(), "Oi!".into()));
    assert!(!t.memory().exists());
}

#[test]
fn a_saved_fact_is_the_only_way_to_say_noted() {
    let t = Temp::new("saved");
    let (kept, bubble, history) = answer(&t.memory(), true, "LEMBRAR: gosta de chá");
    assert_eq!(kept, Kept::Saved { rejected: false });
    assert_eq!((bubble.as_str(), history.as_str()), (tr("Anotado!"), tr("Anotado!")));
    assert_eq!(load_from(&t.memory()), Ok(vec!["(22/12) gosta de chá".into()]));
}

#[test]
fn only_sensitive_facts_means_nothing_was_kept() {
    let t = Temp::new("rejected");
    let (kept, bubble, _) = answer(&t.memory(), true, "LEMBRAR: a senha é abc");
    assert_eq!(kept, Kept::Rejected);
    assert!(!claims_success(&bubble), "{bubble}");
    assert!(!t.memory().exists());
}

#[test]
fn a_mix_saves_the_good_fact_and_admits_the_rest() {
    let t = Temp::new("mixed");
    let (kept, bubble, _) = answer(&t.memory(), true, "LEMBRAR: a senha é abc\nLEMBRAR: gosta de chá");
    assert_eq!(kept, Kept::Saved { rejected: true });
    assert!(claims_success(&bubble) && bubble.contains(tr("Parte não foi guardada (parece dado sensível).")), "{bubble}");
    assert_eq!(load_from(&t.memory()).unwrap(), ["(22/12) gosta de chá"]);
}

#[test]
fn a_failed_write_keeps_the_answer_and_the_old_facts() {
    let t = Temp::new("failed");
    let old = b"(01/09) gosta de gatos\n";
    fs::write(t.memory(), old).unwrap();
    {
        // Dá para ler, mas não para substituir: a gravação falha.
        let _lock = fs::OpenOptions::new().read(true).share_mode(1).open(t.memory()).unwrap();
        let (kept, bubble, history) = answer(&t.memory(), true, "Que legal!\nLEMBRAR: gosta de chá");
        assert!(matches!(kept, Kept::Failed(ref e) if !e.is_empty()), "{kept:?}");
        assert!(bubble.starts_with("Que legal!") && bubble.contains(tr("Não consegui guardar isso na memória.")), "{bubble}");
        assert_eq!(history, "Que legal!");
        let (_, bubble, _) = answer(&t.memory(), true, "LEMBRAR: gosta de chá");
        assert!(!claims_success(&bubble), "{bubble}");
    }
    assert_eq!(fs::read(t.memory()).unwrap(), old);
    assert_eq!(load_from(&t.memory()).unwrap(), ["(01/09) gosta de gatos"]);
    // Depois que o problema passa, funciona de novo, sem repetir nada.
    assert_eq!(answer(&t.memory(), true, "LEMBRAR: gosta de chá").0, Kept::Saved { rejected: false });
    assert_eq!(load_from(&t.memory()).unwrap(), ["(01/09) gosta de gatos", "(22/12) gosta de chá"]);
}

#[test]
fn an_unreadable_memory_file_stays_untouched() {
    let t = Temp::new("unreadable");
    let ansi = b"(01/09) gosta de caf\xe9\n";
    fs::write(t.memory(), ansi).unwrap();
    let (kept, bubble, _) = answer(&t.memory(), true, "LEMBRAR: gosta de chá");
    assert!(matches!(kept, Kept::Unavailable(_)), "{kept:?}");
    assert!(!claims_success(&bubble), "{bubble}");
    assert_eq!(fs::read(t.memory()).unwrap(), ansi);
}

#[test]
fn no_data_folder_is_a_failure_not_a_success() {
    let kept = keep(None, true, &["gosta de chá".into()], 0, "22/12");
    assert!(matches!(kept, Kept::Failed(_)), "{kept:?}");
    assert!(!claims_success(&reply_text("", &kept).0));
}

#[test]
fn repeating_a_fact_does_not_duplicate_it() {
    let t = Temp::new("repeat");
    for reply in ["LEMBRAR: gosta de chá", "LEMBRAR: Gosta de chá\nLEMBRAR: gosta de chá"] {
        assert_eq!(answer(&t.memory(), true, reply).0, Kept::Saved { rejected: false });
    }
    assert_eq!(load_from(&t.memory()).unwrap().len(), 1);
}

#[test]
fn no_unsaved_outcome_ever_says_noted() {
    let outcomes = [Kept::Off, Kept::NoFacts, Kept::Rejected, Kept::Failed("x".into()), Kept::Unavailable("x".into())];
    for kept in outcomes {
        for shown in ["", "Oi!"] {
            let (bubble, history) = reply_text(shown, &kept);
            assert!(!claims_success(&bubble) && !claims_success(&history), "{kept:?}: {bubble}");
        }
    }
}

#[test]
fn the_model_is_told_not_to_claim_it_saved() {
    assert!(prompt(&[], "22/12").contains("quem confirma é o app"));
}

#[test]
fn the_dialog_says_nothing_was_saved_and_why() {
    for (kept, lead) in [
        (Kept::Failed("acesso negado".into()), tr("Não consegui guardar isso na memória.")),
        (Kept::Unavailable("acesso negado".into()), tr("Não guardei: o arquivo da memória não pode ser usado.")),
    ] {
        assert_eq!(kept.warning(), Some(format!("{lead}\n\nacesso negado")));
    }
    assert_eq!(Kept::Saved { rejected: false }.warning(), None);
}
