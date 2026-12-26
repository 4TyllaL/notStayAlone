//! `--uninstall`: retira o que o app registrou no Windows (início automático,
//! acesso dos plugins a pastas). Nunca apaga dados seus.

use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
    System::Threading::CreateMutexW,
    UI::{
        Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW},
        WindowsAndMessaging::*,
    },
};

use crate::{
    config::{self, ChatSettings, Config, PROVIDERS},
    lang::{fill, tr},
    memory, pack, permissions, sandbox,
    secret::{self, KeySource},
    win::w,
};

/// (plugin, pasta).
type Grant = (String, String);

/// O que mexe no Windows (nos testes, um de mentira).
pub trait System {
    fn autostart(&self) -> bool;
    fn remove_autostart(&self) -> Result<(), String>;
    /// Acessos anotados ou aprovados, e o motivo se não deu para saber todos.
    fn grants(&self) -> (Vec<Grant>, Option<String>);
    /// Retira e devolve o que não deu para garantir.
    fn revoke(&self, grants: &[Grant]) -> Vec<String>;
}

pub struct Plan {
    pub autostart: bool,
    pub grants: Vec<Grant>,
    pub unknown: Option<String>,
}

pub fn plan(sys: &dyn System) -> Plan {
    let (grants, unknown) = sys.grants();
    Plan { autostart: sys.autostart(), grants, unknown }
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        !self.autostart && self.grants.is_empty() && self.unknown.is_none()
    }

    /// A lista do que vai ser retirado, para a confirmação.
    pub fn describe(&self) -> String {
        let mut lines = Vec::new();
        if self.autostart {
            lines.push(tr("• o início junto com o Windows").to_string());
        }
        for (id, folder) in &self.grants {
            lines.push(fill(tr("• o acesso do plugin {} à pasta {}"), &[id, folder]));
        }
        if let Some(why) = &self.unknown {
            lines.push(fill(tr("⚠ Não sei se sobrou acesso a pastas: {}"), &[why]));
        }
        lines.join("\n")
    }
}

/// Executa e devolve o que ficou sem retirar (vazio = tudo saiu).
pub fn run(sys: &dyn System, plan: &Plan) -> Vec<String> {
    let mut left = Vec::new();
    if plan.autostart {
        left.extend(sys.remove_autostart().err());
    }
    if !plan.grants.is_empty() {
        left.extend(sys.revoke(&plan.grants));
    }
    if let Some(why) = &plan.unknown {
        left.push(fill(tr("⚠ Não sei se sobrou acesso a pastas: {}"), &[why]));
    }
    left
}

/// Um dado seu que pode ser apagado, se você escolher.
#[derive(Clone, PartialEq, Debug)]
pub struct Personal {
    pub what: String,
    /// Onde está e quanto ocupa (ou o nome da chave).
    pub detail: String,
}

/// Apaga só o que `chosen` aceitar, um por um; devolve o que não saiu.
pub fn remove_chosen(
    items: &[Personal],
    mut chosen: impl FnMut(&Personal) -> bool,
    mut remove: impl FnMut(&Personal) -> Result<(), String>,
) -> Vec<String> {
    let mut left = Vec::new();
    for item in items {
        if chosen(item) {
            left.extend(remove(item).err().map(|e| format!("{}: {e}", item.what)));
        }
    }
    left
}

/// O que há de seu neste PC, e como apagar cada coisa.
enum Target {
    Key(String),
    /// Vai para a Lixeira.
    Path(PathBuf),
    /// Perfil de sandbox de um plugin: os arquivos vão para a Lixeira antes.
    Profile(String, PathBuf),
}

const PROFILE_PREFIX: &str = "stayalone.plugin.";

fn size(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        // Não segue atalhos de pasta: o que está do outro lado não é nosso.
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {
            fs::read_dir(path).map_or(0, |d| d.flatten().map(|e| size(&e.path())).sum())
        }
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn found(what: String, path: PathBuf, target: Target) -> (Personal, Target) {
    let kb = size(&path).div_ceil(1024);
    (Personal { what, detail: format!("{} ({kb} KB)", path.display()) }, target)
}

fn personal_data() -> Vec<(Personal, Target)> {
    let mut all = Vec::new();
    let mut names: Vec<String> = PROVIDERS.iter().map(|p| p.3.to_string()).chain(ChatSettings::try_load().ok().map(|c| c.key_env)).collect();
    names.sort();
    names.dedup();
    for name in names {
        // Só a chave salva no Windows; variável de ambiente é sua e fica.
        if matches!(secret::find(&name), Some(KeySource::Vault)) {
            let item = Personal { what: fill(tr("a chave de API {}"), &[&name]), detail: tr("Gerenciador de Credenciais; não vai para a Lixeira").into() };
            all.push((item, Target::Key(name)));
        }
    }
    if let Some(path) = memory::path().filter(|p| p.exists()) {
        all.push(found(tr("a memória do mascote").into(), path.clone(), Target::Path(path)));
    }
    if let Some(path) = pack::user_dir().filter(|p| p.exists()) {
        all.push(found(tr("os mascotes criados ou baixados").into(), path.clone(), Target::Path(path)));
    }
    let packages = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Packages"));
    for entry in packages.and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if let Some(id) = name.strip_prefix(PROFILE_PREFIX) {
            all.push(found(fill(tr("os arquivos do plugin {}"), &[&id]), entry.path(), Target::Profile(id.to_string(), entry.path())));
        }
    }
    all
}

unsafe fn recycle(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err(tr("caminho inválido").into());
    }
    // A lista de caminhos termina com dois zeros.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_mut_ptr();
    // Sem Lixeira possível (grande demais, rede), o Windows pergunta antes de apagar.
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16;
    let status = SHFileOperationW(&mut op);
    if status != 0 || op.fAnyOperationsAborted != 0 || path.exists() {
        return Err(fill(tr("não consegui mandar para a Lixeira (erro {})"), &[&status]));
    }
    Ok(())
}

fn erase(target: &Target) -> Result<(), String> {
    match target {
        Target::Key(name) => secret::remove(name),
        Target::Path(path) => unsafe { recycle(path) },
        Target::Profile(id, folder) => {
            let data = folder.join("AC");
            if data.exists() {
                unsafe { recycle(&data)? };
            }
            sandbox::delete_profile(id)
        }
    }
}

/// Pergunta item por item (padrão "Não") e devolve o que não saiu.
unsafe fn offer_personal_data() -> Vec<String> {
    let all = personal_data();
    let items: Vec<Personal> = all.iter().map(|(p, _)| p.clone()).collect();
    remove_chosen(
        &items,
        |item| {
            let question = format!("{}\n\n{}", fill(tr("Apagar também {}?"), &[&item.what]), item.detail);
            unsafe { show(&question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES }
        },
        |item| all.iter().find(|(p, _)| p == item).map_or(Ok(()), |(_, target)| erase(target)),
    )
}

struct Windows;

impl System for Windows {
    fn autostart(&self) -> bool {
        config::autostart_enabled()
    }
    fn remove_autostart(&self) -> Result<(), String> {
        config::set_autostart(false)
    }
    fn grants(&self) -> (Vec<Grant>, Option<String>) {
        permissions::everything_granted(&Config::try_load().map(|c| c.plugins))
    }
    fn revoke(&self, grants: &[Grant]) -> Vec<String> {
        permissions::revoke_all(grants)
    }
}

unsafe fn show(text: &str, style: u32) -> i32 {
    MessageBoxW(null_mut(), w(text).as_ptr(), w("!StayAlone").as_ptr(), style)
}

/// O comando `--uninstall`. `instance` = o mutex do app (só um por vez).
pub fn command(instance: &str) -> i32 {
    unsafe {
        // Build de teste não mexe no registro nem em pastas de verdade.
        if secret::ISOLATED {
            show(tr("Esta é uma versão de teste: ela não desinstala nada."), MB_ICONINFORMATION);
            return 1;
        }
        let _instance = CreateMutexW(null(), 0, w(instance).as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            show(tr("Feche o !StayAlone (ícone na bandeja → Sair) e tente de novo."), MB_ICONINFORMATION);
            return 1;
        }
        let plan = plan(&Windows);
        let kept = tr("Seus dados não são apagados sem você escolher: depois eu pergunto um por um. As configurações ficam.");
        let mut left = Vec::new();
        if plan.is_empty() {
            show(tr("Não há nada para retirar do Windows."), MB_ICONINFORMATION);
        } else {
            let question = format!("{}\n\n{}\n\n{kept}", tr("Retirar do Windows o que o !StayAlone registrou?"), plan.describe());
            if show(&question, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) != IDYES {
                return 1;
            }
            left = run(&Windows, &plan);
        }
        left.extend(offer_personal_data());
        if left.is_empty() {
            show(tr("Pronto. Agora você pode apagar o programa; se abrir de novo, ele volta a registrar o que precisar."), MB_ICONINFORMATION);
            0
        } else {
            show(&format!("{}\n\n{}", tr("Não consegui retirar tudo:"), left.join("\n")), MB_ICONWARNING);
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        autostart: Cell<bool>,
        grants: RefCell<Vec<Grant>>,
        refuse: bool,
        unknown: bool,
    }

    impl System for Fake {
        fn autostart(&self) -> bool {
            self.autostart.get()
        }
        fn remove_autostart(&self) -> Result<(), String> {
            if self.refuse {
                return Err("erro 5".into());
            }
            self.autostart.set(false);
            Ok(())
        }
        fn grants(&self) -> (Vec<Grant>, Option<String>) {
            (self.grants.borrow().clone(), self.unknown.then(|| "ilegível".into()))
        }
        fn revoke(&self, grants: &[Grant]) -> Vec<String> {
            if self.refuse {
                return vec![format!("ficou {}", grants[0].1)];
            }
            self.grants.borrow_mut().retain(|g| !grants.contains(g));
            Vec::new()
        }
    }

    fn installed(refuse: bool) -> Fake {
        let fake = Fake { refuse, ..Default::default() };
        fake.autostart.set(true);
        fake.grants.borrow_mut().push(("clima".into(), r"C:\falsa".into()));
        fake
    }

    #[test]
    fn lists_then_removes_everything_and_a_second_run_finds_nothing() {
        let sys = installed(false);
        let first = plan(&sys);
        assert!(!first.is_empty());
        let text = first.describe();
        assert!(text.contains(r"C:\falsa") && text.contains("clima"), "{text}");
        assert_eq!(run(&sys, &first), Vec::<String>::new());
        assert!(plan(&sys).is_empty());
    }

    #[test]
    fn every_failure_is_reported() {
        let sys = installed(true);
        let left = run(&sys, &plan(&sys));
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left.iter().any(|l| l.contains(r"C:\falsa")));
    }

    fn personal() -> Vec<Personal> {
        ["chave", "memória", "mascotes"].map(|what| Personal { what: what.into(), detail: "falso".into() }).to_vec()
    }

    #[test]
    fn saying_no_removes_nothing() {
        let mut removed = Vec::new();
        let left = remove_chosen(&personal(), |_| false, |p| {
            removed.push(p.clone());
            Ok(())
        });
        assert!(removed.is_empty() && left.is_empty());
    }

    #[test]
    fn only_what_was_chosen_is_removed_and_failures_are_named() {
        let mut removed = Vec::new();
        let left = remove_chosen(&personal(), |p| p.what != "memória", |p| {
            removed.push(p.what.clone());
            if p.what == "mascotes" {
                Err("em uso".into())
            } else {
                Ok(())
            }
        });
        assert_eq!(removed, ["chave", "mascotes"]);
        assert_eq!(left.len(), 1);
        assert!(left[0].contains("mascotes") && left[0].contains("em uso"), "{left:?}");
    }

    #[test]
    fn not_knowing_is_never_reported_as_clean() {
        let sys = Fake { unknown: true, ..Default::default() };
        let plan = plan(&sys);
        assert!(!plan.is_empty());
        assert!(run(&sys, &plan).iter().any(|l| l.contains("ilegível")));
    }
}
