//! Acesso dos plugins às pastas. Todo acesso é anotado em `permissoes.ini`
//! **antes** de ser dado; o que está anotado e não tem aprovação salva é retirado,
//! em ordem, e só sai da anotação depois de conferido.
//!
//! "Retirado" quer dizer: a permissão deste plugin nesta pasta saiu (conferido
//! relendo a pasta). Não alcança permissões próprias de subpastas, arquivos que
//! um programa já deixou abertos nem o que o Windows libera para todos.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, MutexGuard,
    },
    thread::JoinHandle,
};

use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::WM_APP};

use crate::{
    config::{self, read_user_text, write_atomic},
    folders::Access,
    lang::{fill, tr},
    mailbox,
    plugins::Enabled,
    sandbox::{self, Exposure, Presence},
};

/// Chega à janela principal com o que não deu para garantir (`Vec<String>`, pelo `mailbox`).
pub const WM_PERMISSIONS: u32 = WM_APP + 26;

/// O que mexe nas permissões (nos testes, um de mentira: nenhuma pasta real).
pub trait Acl {
    fn revoke(&self, id: &str, folder: &str) -> Result<(), String>;
    fn grant(&self, id: &str, folder: &str, write: bool) -> Result<(), String>;
    fn presence(&self, id: &str, folder: &str) -> Result<Presence, String>;
    fn exists(&self, folder: &str) -> bool;
    /// Algo além da permissão do plugin abre esta pasta?
    fn exposure(&self, folder: &str) -> Result<Option<Exposure>, String>;
    /// Encerra o que o plugin tiver rodando: arquivo aberto não perde o acesso.
    fn stop(&self, id: &str) -> Result<(), String>;
    /// O plugin consegue gravar ou apagar ali?
    fn writes(&self, id: &str, folder: &str) -> Result<bool, String>;
    /// Antes de cada execução: aplica só se faltar.
    fn ensure(&self, id: &str, folder: &str, write: bool) -> Result<(), String>;
}

pub struct Windows;

impl Acl for Windows {
    fn revoke(&self, id: &str, folder: &str) -> Result<(), String> {
        sandbox::revoke_folder(id, Path::new(folder))
    }
    fn grant(&self, id: &str, folder: &str, write: bool) -> Result<(), String> {
        sandbox::allow_folder(id, Path::new(folder), write)
    }
    fn presence(&self, id: &str, folder: &str) -> Result<Presence, String> {
        sandbox::presence(id, Path::new(folder))
    }
    fn writes(&self, id: &str, folder: &str) -> Result<bool, String> {
        sandbox::can_write(id, Path::new(folder))
    }
    fn stop(&self, id: &str) -> Result<(), String> {
        crate::child::stop(id)
    }
    fn exposure(&self, folder: &str) -> Result<Option<Exposure>, String> {
        sandbox::exposure(Path::new(folder))
    }
    fn exists(&self, folder: &str) -> bool {
        matches!(Path::new(folder).try_exists(), Ok(true))
    }
    fn ensure(&self, id: &str, folder: &str, write: bool) -> Result<(), String> {
        sandbox::ensure_folder(id, Path::new(folder), write)
    }
}

/// (plugin, pasta)
pub type Key = (String, String);

fn same(a: &Key, b: &Key) -> bool {
    a.0 == b.0 && a.1.eq_ignore_ascii_case(&b.1)
}

fn pairs(list: &[Enabled]) -> Vec<(String, Access)> {
    list.iter().flat_map(|e| e.folders.iter().map(|a| (e.id.clone(), a.clone()))).collect()
}

fn keys(list: &[(String, Access)]) -> Vec<Key> {
    list.iter().map(|(id, a)| (id.clone(), a.path.clone())).collect()
}

// --- anotação do que pode estar liberado ----------------------------------------

fn journal_path() -> PathBuf {
    config::data_dir().map(|d| d.join("permissoes.ini")).unwrap_or_default()
}

fn read_journal(path: &Path) -> Result<Vec<Key>, String> {
    let text = read_user_text(path)?.unwrap_or_default();
    let mut entries = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        // Não aceite só a parte legível: regravá-la esqueceria acessos existentes.
        // Confere o formato, sem abrir a pasta (ela pode estar fora do ar).
        let entry = line.split_once('|').filter(|(id, folder)| {
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
                && Path::new(folder).is_absolute()
                && !folder.contains('|')
                && !folder.chars().any(char::is_control)
        });
        let Some((id, folder)) = entry else {
            return Err(fill(
                tr("Não entendi a linha {} de permissoes.ini. O arquivo foi preservado e novas liberações estão bloqueadas. Não o apague: ele registra acessos que ainda podem existir. Corrija a linha e tente de novo."),
                &[&(i + 1)],
            ));
        };
        entries.push((id.to_string(), folder.to_string()));
    }
    Ok(entries)
}

fn write_journal(path: &Path, entries: &[Key]) -> Result<(), String> {
    if entries.is_empty() && matches!(path.try_exists(), Ok(false)) {
        return Ok(());
    }
    let text: String = entries.iter().map(|(id, folder)| format!("{id}|{folder}\n")).collect();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| crate::lang::fill(crate::lang::tr("não consegui criar pasta de dados ({})"), &[&e]))?;
    }
    write_atomic(path, text.as_bytes())
}

/// Para desinstalar: o anotado mais o aprovado, e o motivo se algo não pôde ser lido.
pub fn everything_granted(saved: &Result<Vec<Enabled>, String>) -> (Vec<Key>, Option<String>) {
    let mut all = Vec::new();
    let mut unknown = Vec::new();
    match read_journal(&journal_path()) {
        Ok(entries) => entries.iter().for_each(|k| add(&mut all, k)),
        Err(e) => unknown.push(e),
    }
    match saved {
        Ok(list) => keys(&pairs(list)).iter().for_each(|k| add(&mut all, k)),
        Err(e) => unknown.push(e.clone()),
    }
    (all, (!unknown.is_empty()).then(|| unknown.join(" ")))
}

/// Retira todos, sem aprovar nada de volta.
pub fn revoke_all(grants: &[Key]) -> Vec<String> {
    apply(&Windows, &journal_path(), grants, &[], &[], false)
}

/// Tudo o que pode estar liberado (`plugin|pasta`).
pub fn pending(journal: &Path) -> Vec<Key> {
    read_journal(journal).unwrap_or_default()
}

/// Anotados sem aprovação salva: o acesso pode estar lá.
pub fn unapproved(journal: &Path, approved: &[Key]) -> Vec<Key> {
    pending(journal).into_iter().filter(|k| !approved.iter().any(|a| same(a, k))).collect()
}

/// Para a tela de Plugins: pastas em que o plugin `id` talvez ainda tenha acesso.
pub fn pending_for(id: &str, approved: &[Enabled]) -> Vec<String> {
    unapproved(&journal_path(), &keys(&pairs(approved))).into_iter().filter(|k| k.0 == id).map(|k| k.1).collect()
}

/// Aprovação de um plugin que não está mais instalado não vale. Se ele voltar,
/// o acesso é dado de novo antes de rodar.
pub fn installed_only(approved: Vec<(String, Access)>, installed: &[String]) -> Vec<(String, Access)> {
    approved.into_iter().filter(|(id, _)| installed.contains(id)).collect()
}

/// O que está anotado sem aprovação que valha, ou o erro se não dá para saber.
pub fn leftovers(journal: &Path, saved: &[Enabled], installed: &[String]) -> Result<Vec<Key>, String> {
    let approved = keys(&installed_only(pairs(saved), installed));
    Ok(read_journal(journal)?.into_iter().filter(|k| !approved.iter().any(|a| same(a, k))).collect())
}

/// O aviso da página de Plugins, se houver o que dizer.
pub fn notice(leftovers: &Result<Vec<Key>, String>, installed: &[String]) -> Option<String> {
    match leftovers {
        Err(e) => Some(fill(tr("⚠ Não sei se sobrou acesso a pastas: {}"), &[e])),
        Ok(left) if left.is_empty() => None,
        Ok(left) => {
            let lines: Vec<String> = left
                .iter()
                .map(|(id, folder)| {
                    let gone = if installed.contains(id) { "" } else { tr(" (plugin removido)") };
                    format!("{id}{gone}: {folder}")
                })
                .collect();
            Some(format!("{}\r\n{}", tr("⚠ Pode ter sobrado acesso a pastas:"), lines.join("\r\n")))
        }
    }
}

fn installed_ids() -> Vec<String> {
    crate::plugins::list().into_iter().map(|p| p.id).collect()
}

/// Para a página de Plugins.
pub fn page_notice(saved: &[Enabled]) -> Option<String> {
    let installed = installed_ids();
    notice(&leftovers(&journal_path(), saved, &installed), &installed)
}

/// "Retirar sobras": tenta agora, e avisa o que continuar.
pub fn retry_now(owner: HWND, saved: &[Enabled]) {
    enqueue(owner, Vec::new(), Vec::new(), pairs(saved), false);
}

fn add(entries: &mut Vec<Key>, key: &Key) {
    if !entries.iter().any(|k| same(k, key)) {
        entries.push(key.clone());
    }
}

// --- aplicar e conferir ---------------------------------------------------------

/// Tira um acesso e confere. `Err` = (motivo, a pasta não foi achada).
/// `Ok(Some(..))`: a permissão do plugin saiu, mas outra coisa ainda abre a pasta.
fn remove_one(acl: &dyn Acl, key: &Key, approved: &[Key]) -> Result<Option<String>, (String, bool)> {
    let (id, folder) = key;
    // Pode ser um disco fora do ar: a permissão continuaria nele.
    if !acl.exists(folder) {
        return Err((tr("não achei a pasta").into(), true));
    }
    // Parar antes: um arquivo já aberto não perde o acesso. Se não parar, retira mesmo assim.
    let stopped = acl.stop(id);
    let exposure = acl.exposure(folder);
    // Sem permissões não há o que retirar, e reescrever deixaria você de fora.
    if exposure == Ok(Some(Exposure::NoPermissions)) {
        stopped.map_err(|e| (e, false))?;
        return Ok(Some(exposure_text(Exposure::NoPermissions).into()));
    }
    acl.revoke(id, folder).map_err(|e| (fill(tr("o Windows recusou: {}"), &[&e]), false))?;
    stopped.map_err(|e| (e, false))?;
    let lower = |s: &str| PathBuf::from(s.to_lowercase());
    let note = match acl.presence(id, folder) {
        Err(e) => return Err((fill(tr("não consegui conferir: {}"), &[&e]), false)),
        Ok(Presence::None) => None,
        // Vem de uma pasta acima que você liberou para o mesmo plugin: é o esperado.
        Ok(Presence::Inherited) if approved.iter().any(|a| a.0 == *id && !same(a, key) && lower(folder).starts_with(lower(&a.1))) => {
            Some(tr("uma pasta acima que você liberou continua dando acesso").to_string())
        }
        Ok(Presence::Inherited) => return Err((tr("ainda herda de uma pasta acima").into(), false)),
        Ok(Presence::Explicit) => return Err((tr("a permissão continua lá").into(), false)),
    };
    Ok(note.or_else(|| match exposure {
        Ok(found) => found.map(|e| exposure_text(e).to_string()),
        Err(e) => Some(fill(tr("não consegui conferir se outra permissão abre a pasta: {}"), &[&e])),
    }))
}

/// Em uma frase, para os avisos e para a pergunta de aprovação.
pub fn exposure_text(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::NoPermissions => tr("a pasta ou o disco não tem permissões"),
        Exposure::AllApps => tr("o Windows a libera para todos os apps isolados"),
    }
}

/// Faz as mudanças pedidas, retira o que sobrou sem aprovação e devolve o que
/// não deu para garantir. `approved` = o que continua liberado.
pub fn apply(acl: &dyn Acl, journal: &Path, revoke: &[Key], grant: &[(String, Access)], approved: &[Key], quiet_missing: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let granted = keys(grant);
    let mut revoke: Vec<Key> = revoke.to_vec();
    // Ilegível não é regravada; as retiradas pedidas são tentadas mesmo assim.
    let mut entries = read_journal(journal).map_err(|e| problems.push(e)).ok();
    let mut recorded = false;
    if let Some(list) = entries.as_mut() {
        list.iter().for_each(|key| add(&mut revoke, key));
        approved.iter().chain(&granted).chain(&revoke).for_each(|key| add(list, key));
        // Anota antes de mexer: se o app fechar no meio, resolve depois.
        match write_journal(journal, list) {
            Ok(()) => recorded = true,
            Err(e) => problems.push(e),
        }
    }
    revoke.retain(|k| !approved.iter().chain(&granted).any(|a| same(a, k)));
    for key in &revoke {
        match remove_one(acl, key, approved) {
            Ok(note) => {
                entries.iter_mut().for_each(|list| list.retain(|k| !same(k, key)));
                if let Some(why) = note {
                    problems.push(fill(tr("{}: {} pode continuar acessível a ele ({})."), &[&key.0, &key.1, &why]));
                }
            }
            Err((_, true)) if quiet_missing => {}
            Err((why, _)) => problems.push(fill(
                tr("{}: o acesso a {} pode continuar ({}). Vou tentar de novo na próxima vez que o app abrir."),
                &[&key.0, &key.1, &why],
            )),
        }
    }
    for (id, a) in grant {
        // Sem anotação, não libera.
        // Rebaixando: o que está rodando para antes.
        let stopped = match recorded && !a.write && !matches!(acl.writes(id, &a.path), Ok(false)) {
            true => acl.stop(id),
            false => Ok(()),
        };
        if let Err(e) = stopped {
            problems.push(fill(tr("{}: o acesso a {} pode continuar ({}). Vou tentar de novo na próxima vez que o app abrir."), &[&id, &a.path, &e]));
        }
        let result = if recorded { acl.grant(id, &a.path, a.write) } else { Err(tr("não consegui anotar o acesso").into()) };
        if let Err(e) = result {
            problems.push(fill(tr("{}: não consegui liberar a pasta {}: {}"), &[&id, &a.path, &e]));
        }
    }
    if let Some(list) = entries {
        if let Err(e) = write_journal(journal, &list) {
            problems.push(e);
        }
    }
    problems
}

/// `apply` mais a conferência do que é só leitura: quem aprovou "só ler" não pode
/// ter ficado gravando (rebaixamento que falhou, ou "Testar" que não foi salvo).
pub fn settle(acl: &dyn Acl, journal: &Path, revoke: &[Key], grant: &[(String, Access)], approved: &[(String, Access)], quiet_missing: bool) -> Vec<String> {
    let mut problems = apply(acl, journal, revoke, grant, &keys(approved), quiet_missing);
    // Reaplicar uma aprovação só de leitura também chama grant: precisa de um
    // registro válido e que contenha a pasta, inclusive se a gravação falhou.
    let recorded = match read_journal(journal) {
        Ok(entries) => entries,
        Err(e) => {
            if !problems.contains(&e) {
                problems.push(e);
            }
            return problems;
        }
    };
    for (id, a) in approved.iter().filter(|(_, a)| !a.write) {
        if let Err((why, missing)) = read_only(acl, id, &a.path, approved, &recorded) {
            if !(missing && quiet_missing) {
                problems.push(fill(
                    tr("{}: era para só ler {}, mas pode continuar podendo gravar ({}). Vou tentar de novo na próxima vez que o app abrir."),
                    &[&id, &a.path, &why],
                ));
            }
        }
    }
    problems
}

fn read_only(acl: &dyn Acl, id: &str, folder: &str, approved: &[(String, Access)], recorded: &[Key]) -> Result<(), (String, bool)> {
    // Gravação que vem de uma pasta acima, aprovada para gravar, é o esperado.
    let lower = |s: &str| PathBuf::from(s.to_lowercase());
    if approved.iter().any(|(other, a)| other == id && a.write && lower(folder).starts_with(lower(&a.path))) {
        return Ok(());
    }
    if !acl.exists(folder) {
        return Err((tr("não achei a pasta").into(), true));
    }
    let check = || acl.writes(id, folder).map_err(|e| (fill(tr("não consegui conferir: {}"), &[&e]), false));
    if !check()? {
        return Ok(());
    }
    if !recorded.iter().any(|k| k.0 == id && k.1.eq_ignore_ascii_case(folder)) {
        return Err((tr("não consegui anotar o acesso").into(), false));
    }
    let stopped = acl.stop(id);
    acl.grant(id, folder, false).map_err(|e| (fill(tr("o Windows recusou: {}"), &[&e]), false))?;
    stopped.map_err(|e| (e, false))?;
    if check()? {
        return Err((tr("a permissão continua lá").into(), false));
    }
    Ok(())
}

// --- ordem e corrida com execuções em andamento ----------------------------------

/// O que valia na última vez que as configurações fecharam: um pedido feito antes
/// disso não libera o que ficou de fora.
#[derive(Default)]
pub struct Gate {
    seq: AtomicU64,
    approved: Mutex<Vec<(String, Access)>>,
}

impl Gate {
    pub const fn new() -> Gate {
        Gate { seq: AtomicU64::new(0), approved: Mutex::new(Vec::new()) }
    }

    pub fn seq(&self) -> u64 {
        self.seq.load(Ordering::SeqCst)
    }

    pub fn approve(&self, approved: &[Enabled]) {
        let mut list = lock(&self.approved);
        *list = pairs(approved);
        self.seq.fetch_add(1, Ordering::SeqCst);
    }

    /// O processo pode começar com estas pastas? (algo pode ter fechado desde o pedido)
    pub fn allows_run(&self, id: &str, folders: &[Access], since: u64) -> bool {
        folders.iter().all(|a| self.allows(&(id.to_string(), a.path.clone()), a.write, since))
    }

    fn allows(&self, key: &Key, write: bool, since: u64) -> bool {
        let list = lock(&self.approved);
        self.seq() <= since || list.iter().any(|(id, a)| same(&(id.clone(), a.path.clone()), key) && (a.write || !write))
    }
}

static GATE: Gate = Gate::new();
/// Uma mudança de permissão por vez, inclusive as de antes de cada execução.
static ACL_LOCK: Mutex<()> = Mutex::new(());
static WORKER: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Marca o momento em que uma execução de plugin foi pedida.
pub fn seq() -> u64 {
    GATE.seq()
}

pub fn may_run(id: &str, folders: &[Access], since: u64) -> bool {
    GATE.allows_run(id, folders, since)
}

pub fn ensure_with(acl: &dyn Acl, gate: &Gate, journal: &Path, id: &str, folder: &str, write: bool, since: u64) -> Result<(), String> {
    let _acl = lock(&ACL_LOCK);
    let key = (id.to_string(), folder.to_string());
    if !gate.allows(&key, write, since) {
        return Err(tr("o acesso a esta pasta foi retirado").into());
    }
    let mut entries = read_journal(journal)?;
    add(&mut entries, &key);
    write_journal(journal, &entries)?;
    acl.ensure(id, folder, write)
}

/// Antes de rodar um plugin (inclusive no "Testar"): anota e libera a pasta.
pub fn ensure(id: &str, folder: &str, write: bool, since: u64) -> Result<(), String> {
    ensure_with(&Windows, &GATE, &journal_path(), id, folder, write, since)
}

/// Numa thread (pasta grande demora), uma depois da outra, na ordem dos pedidos.
fn enqueue(owner: HWND, revoke: Vec<Key>, grant: Vec<(String, Access)>, approved: Vec<(String, Access)>, quiet_missing: bool) {
    let owner = owner as isize;
    let mut last = lock(&WORKER);
    let previous = last.take();
    *last = Some(std::thread::spawn(move || {
        if let Some(previous) = previous {
            let _ = previous.join();
        }
        let installed = installed_ids();
        let grant = installed_only(grant, &installed);
        let approved = installed_only(approved, &installed);
        let problems = {
            let _acl = lock(&ACL_LOCK);
            settle(&Windows, &journal_path(), &revoke, &grant, &approved, quiet_missing)
        };
        if !problems.is_empty() {
            mailbox::post(owner as HWND, WM_PERMISSIONS, problems);
        }
    }));
}

/// Dá o acesso que mudou e retira o que não está nos plugins ligados. Chamado
/// sempre que as configurações fecham, mesmo sem mudança (o "Testar" dá acesso).
pub fn sync(owner: HWND, old: &[Enabled], new: &[Enabled]) {
    GATE.approve(new);
    let (old, new) = (pairs(old), pairs(new));
    let (old_keys, new_keys) = (keys(&old), keys(&new));
    let revoke: Vec<Key> = old_keys.iter().filter(|o| !new_keys.iter().any(|n| same(o, n))).cloned().collect();
    let grant: Vec<_> = new.iter().filter(|n| !old.contains(n)).cloned().collect();
    enqueue(owner, revoke, grant, new, false);
}

/// No início: anota o que está aprovado e retira o que sobrou sem aprovação.
pub fn retry(owner: HWND, approved: &[Enabled]) {
    enqueue(owner, Vec::new(), Vec::new(), pairs(approved), true);
}

/// Ao sair: espera as mudanças em andamento (o que falhar fica no diário).
pub fn wait() {
    if let Some(handle) = lock(&WORKER).take() {
        let _ = handle.join();
    }
}

#[cfg(test)]
mod in_sandbox;

#[cfg(test)]
mod tests;
