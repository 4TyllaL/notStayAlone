//! SA-033, passo 6: pastas, perfis e permissões **de verdade**.
//! Só rodam dentro do Windows Sandbox (`tools/sandbox/validate.ps1`); em qualquer
//! outra conta recusam antes de tocar em algo.
//! `OBSERVADO:` é o que o Windows fez num risco ainda não verificado; não é falha.

use std::{fs, path::Path, path::PathBuf, process::Command, time::Duration};

use super::*;
use crate::{child, child::Program, sandbox, sandbox::Exposure};

fn guard() {
    // USERNAME não comprova isolamento: confira o token real, o SID do host no
    // manifesto somente leitura e o serviço do container, antes de tocar em algo.
    let mut windows = [0u16; 32768];
    let len = unsafe { windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW(windows.as_mut_ptr(), windows.len() as u32) } as usize;
    assert!(len > 0 && len < windows.len(), "pasta do Windows indisponível");
    let shell = PathBuf::from(String::from_utf16(&windows[..len]).expect("pasta do Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let status = Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-File", r"C:\in\run.ps1", "-CheckIsolationOnly"])
        .status()
        .expect("verificação do Windows Sandbox");
    assert!(status.success(), "recusado: este teste só roda pelo runner dentro do Windows Sandbox");
}

/// Pasta nova com um arquivo, a anotação fora dela e o perfil do plugin.
struct Case {
    id: String,
    root: PathBuf,
    folder: PathBuf,
}

impl Case {
    fn new(name: &str) -> Case {
        guard();
        let root = std::env::temp_dir().join(format!("sa033-{name}"));
        let _ = fs::remove_dir_all(&root);
        let folder = root.join("pasta");
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(root.join("plugin")).unwrap();
        fs::write(folder.join("segredo.txt"), "segredo").unwrap();
        Case { id: format!("sa033-{name}"), root, folder }
    }

    fn path(&self) -> String {
        self.folder.to_string_lossy().into_owned()
    }

    fn journal(&self) -> PathBuf {
        self.root.join("permissoes.ini")
    }

    fn approved(&self, write: bool) -> [(String, Access); 1] {
        [(self.id.clone(), Access { path: self.path(), write })]
    }

    fn grant(&self, write: bool) -> Vec<String> {
        let pairs = self.approved(write);
        settle(&Windows, &self.journal(), &[], &pairs, &pairs, false)
    }

    fn revoke(&self) -> Vec<String> {
        settle(&Windows, &self.journal(), &[(self.id.clone(), self.path())], &[], &[], false)
    }

    fn program(&self, script: &str) -> Program {
        let root = std::env::var("SystemRoot").unwrap();
        let args = ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command", script];
        Program::Sandboxed(sandbox::Spec {
            id: self.id.clone(),
            program: format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe").into(),
            args: args.iter().map(Into::into).collect(),
            folder: self.root.join("plugin"),
            internet: false,
        })
    }

    /// Roda dentro do AppContainer do plugin.
    fn plugin(&self, script: &str) -> String {
        child::run(self.program(script), "", 16 * 1024).unwrap_or_else(|e| format!("ERRO {e}"))
    }

    fn reads(&self, file: &Path) -> bool {
        let script = format!("try {{ [IO.File]::ReadAllText('{}') | Out-Null; 'leu' }} catch {{ 'negado' }}", file.display());
        answer(&self.plugin(&script), "leu")
    }

    fn writes(&self, file: &Path) -> bool {
        let script = format!("try {{ [IO.File]::WriteAllText('{}', 'x'); 'gravou' }} catch {{ 'negado' }}", file.display());
        answer(&self.plugin(&script), "gravou")
    }
}

/// Um plugin que nem rodou não pode contar como "negado".
fn answer(reply: &str, yes: &str) -> bool {
    assert!(reply == yes || reply == "negado", "o plugin não rodou como esperado: {reply}");
    reply == yes
}

fn shell(command: &str) {
    let status = Command::new("cmd").args(["/c", command]).status().unwrap();
    assert!(status.success(), "{command}");
}

#[test]
#[ignore]
fn grant_and_revoke_are_real() {
    let case = Case::new("revoga");
    let secret = case.folder.join("segredo.txt");
    assert!(!case.reads(&secret), "lia antes de liberar");
    assert_eq!(case.grant(true), Vec::<String>::new());
    assert!(case.reads(&secret) && case.writes(&case.folder.join("novo.txt")));
    assert_eq!(case.revoke(), Vec::<String>::new());
    assert!(!case.reads(&secret), "ainda lê depois de retirar");
}

#[test]
#[ignore]
fn downgrade_really_stops_writing() {
    let case = Case::new("rebaixa");
    assert!(case.grant(true).is_empty());
    assert!(case.writes(&case.folder.join("a.txt")));
    let pairs = case.approved(false);
    assert_eq!(settle(&Windows, &case.journal(), &[], &pairs, &pairs, false), Vec::<String>::new());
    assert!(case.reads(&case.folder.join("segredo.txt")));
    assert!(!case.writes(&case.folder.join("b.txt")), "ainda grava");
}

/// R2: subpasta que parou de herdar fica com uma cópia da permissão.
#[test]
#[ignore]
fn a_protected_subfolder() {
    let case = Case::new("protegida");
    let sub = case.folder.join("sub");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("s.txt"), "s").unwrap();
    assert!(case.grant(false).is_empty());
    shell(&format!("icacls \"{}\" /inheritance:d >nul", sub.display()));
    let messages = case.revoke();
    println!("OBSERVADO R2: lê a subpasta protegida depois de retirar = {}; avisos = {messages:?}", case.reads(&sub.join("s.txt")));
}

/// R1: o próprio plugin cria um arquivo com permissão só dele.
#[test]
#[ignore]
fn a_file_the_plugin_protects_for_itself() {
    let case = Case::new("proprio");
    assert!(case.grant(true).is_empty());
    let file = case.folder.join("meu.txt");
    let script = format!(
        "$sid = (Get-Acl '{dir}').Access | ForEach-Object {{ $_.IdentityReference.Value }} | Where-Object {{ $_ -like 'S-1-15-2-*-*' }} | Select-Object -First 1
try {{
  $s = New-Object Security.AccessControl.FileSecurity
  $s.SetAccessRuleProtection($true, $false)
  foreach ($who in @((New-Object Security.Principal.SecurityIdentifier $sid), [Security.Principal.WindowsIdentity]::GetCurrent().User)) {{
    $s.AddAccessRule((New-Object Security.AccessControl.FileSystemAccessRule($who, 'FullControl', 'Allow'))) }}
  [IO.File]::Create('{file}', 4096, 'None', $s).Close(); 'criou'
}} catch {{ \"negado $_\" }}",
        dir = case.path(),
        file = file.display()
    );
    let created = case.plugin(&script);
    let messages = case.revoke();
    println!("OBSERVADO R1: criação = {created}; lê depois de retirar = {}; avisos = {messages:?}", case.reads(&file));
}

/// Arquivo aberto: o processo tem de ter saído quando a retirada termina.
#[test]
#[ignore]
fn a_running_plugin_cannot_keep_writing() {
    let case = Case::new("aberto");
    assert!(case.grant(true).is_empty());
    let log = case.folder.join("log.txt");
    let script = format!(
        "$f = [IO.StreamWriter]::new('{}'); $f.AutoFlush = $true; while ($true) {{ $f.WriteLine('x'); Start-Sleep -Milliseconds 100 }}",
        log.display()
    );
    let program = case.program(&script);
    let id = case.id.clone();
    let run = std::thread::spawn(move || child::run_for(&id, &|| true, program, "", 1024));
    let started = || fs::metadata(&log).is_ok_and(|m| m.len() > 0);
    for _ in 0..300 {
        if started() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(started(), "o plugin não começou a gravar");
    assert_eq!(case.revoke(), Vec::<String>::new());
    let size = fs::metadata(&log).unwrap().len();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(fs::metadata(&log).unwrap().len(), size, "continuou gravando");
    assert!(run.join().unwrap().is_err());
}

#[test]
#[ignore]
fn a_folder_open_to_all_apps_is_reported() {
    let case = Case::new("todos");
    shell(&format!("icacls \"{}\" /grant *S-1-15-2-1:(OI)(CI)R >nul", case.path()));
    assert_eq!(sandbox::exposure(&case.folder), Ok(Some(Exposure::AllApps)));
    assert!(case.grant(false).is_empty());
    let messages = case.revoke();
    assert_eq!(messages.len(), 1, "{messages:?}");
    println!("OBSERVADO C7: lê depois de retirar = {}", case.reads(&case.folder.join("segredo.txt")));
}

#[test]
#[ignore]
fn a_folder_without_permissions_is_left_alone() {
    let case = Case::new("sem-lista");
    let script = format!("$a = Get-Acl '{0}'; $a.SetSecurityDescriptorSddlForm('D:NO_ACCESS_CONTROL'); Set-Acl '{0}' $a", case.path());
    let status = Command::new("powershell").args(["-NoProfile", "-Command", &script]).status().unwrap();
    assert!(status.success());
    assert_eq!(sandbox::exposure(&case.folder), Ok(Some(Exposure::NoPermissions)));
    assert!(!case.grant(false).is_empty(), "liberar deveria ser recusado");
    case.revoke();
    assert_eq!(fs::read_to_string(case.folder.join("segredo.txt")).unwrap(), "segredo", "você ficou de fora");
}

/// R5: a pasta aprovada é trocada por um atalho para outra.
#[test]
#[ignore]
fn a_folder_swapped_for_a_junction() {
    let case = Case::new("juncao");
    assert!(case.grant(false).is_empty());
    let moved = case.root.join("movida");
    let other = case.root.join("outra");
    fs::rename(&case.folder, &moved).unwrap();
    fs::create_dir(&other).unwrap();
    shell(&format!("mklink /J \"{}\" \"{}\" >nul", case.path(), other.display()));
    let messages = case.revoke();
    println!("OBSERVADO R5: lê a pasta movida depois de retirar = {}; avisos = {messages:?}", case.reads(&moved.join("segredo.txt")));
}
