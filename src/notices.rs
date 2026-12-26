//! Avisos ainda não confirmados. Novos avisos só são gravados no encerramento
//! (ou falha de exibição); a fila fica intacta enquanto um diálogo bombeia mensagens.

use std::{fs, path::{Path, PathBuf}};

use crate::{ai::json::{self, Json}, config, lang::{fill, tr}};

const MAX_NOTICES: usize = 128;

fn invalid(path: &Path) -> String {
    fill(tr("Não consegui ler os avisos em {}. O arquivo foi preservado."), &[&path.display()])
}

fn read(path: &Path) -> Result<Vec<String>, String> {
    let Some(text) = config::read_user_text(path)? else { return Ok(Vec::new()) };
    let value = json::parse(&text).map_err(|_| invalid(path))?;
    let Json::Obj(fields) = &value else { return Err(invalid(path)) };
    if fields.len() != 2 || value.get("version") != Some(&Json::Num(1.0)) {
        return Err(invalid(path));
    }
    let Some(Json::Arr(items)) = value.get("warnings") else { return Err(invalid(path)) };
    if items.len() > MAX_NOTICES { return Err(invalid(path)); }
    items.iter().map(|item| match item {
        Json::Str(s) if !s.is_empty() && !s.contains('\0') => Ok(s.clone()),
        _ => Err(invalid(path)),
    }).collect()
}

fn write(path: &Path, warnings: &[String]) -> Result<(), String> {
    if warnings.len() > MAX_NOTICES {
        return Err(tr("os avisos passam do limite de 128 mensagens ou 256 KB").into());
    }
    let mut text = String::from("{\"version\":1,\"warnings\":[");
    for (i, warning) in warnings.iter().enumerate() {
        if warning.is_empty() || warning.contains('\0') {
            return Err(tr("há um aviso vazio ou com caractere inválido").into());
        }
        if warning.len() > config::MAX_FILE as usize {
            return Err(tr("os avisos passam do limite de 128 mensagens ou 256 KB").into());
        }
        if i > 0 { text.push(','); }
        text.push_str(&json::quote(warning));
        if text.len() + 3 > config::MAX_FILE as usize {
            return Err(tr("os avisos passam do limite de 128 mensagens ou 256 KB").into());
        }
    }
    text.push_str("]}\n");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    config::write_atomic(path, text.as_bytes())
}

struct Entry {
    text: String,
    previous: bool,
    persisted: bool,
}

pub struct Warnings {
    path: Option<PathBuf>,
    pending: Vec<Entry>,
    closing: bool,
    session_ending: bool,
    showing: bool,
    display_failed: bool,
    dirty: bool,
    problem: Option<String>,
}

impl Warnings {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self { path, pending: Vec::new(), closing: false, session_ending: false, showing: false, display_failed: false, dirty: false, problem: None }
    }

    pub fn push(&mut self, text: String) {
        if !text.is_empty() && !self.pending.iter().any(|e| e.text == text) {
            self.pending.push(Entry { text, previous: false, persisted: false });
            self.dirty = true;
        }
    }

    pub fn close(&mut self, session_ending: bool) {
        self.closing = true;
        self.session_ending |= session_ending;
        self.dirty |= !self.pending.is_empty();
    }

    pub fn is_closing(&self) -> bool {
        self.closing
    }

    pub fn begin_display(&mut self) -> Option<String> {
        if self.closing || self.showing || self.display_failed {
            return None;
        }
        let entry = self.pending.first()?;
        self.showing = true;
        Some(if entry.previous { fill(tr("No último encerramento:\n\n{}"), &[&entry.text]) } else { entry.text.clone() })
    }

    pub fn finish_display(&mut self, displayed: bool) -> Result<(), String> {
        if !self.showing {
            return Ok(());
        }
        self.showing = false;
        if !displayed {
            self.display_failed = true;
            return self.persist();
        }
        let entry = self.pending.remove(0);
        if self.pending.is_empty() {
            self.problem = None;
            self.dirty = false;
        }
        if entry.persisted {
            let result = (|| {
                let path = self.path()?;
                let mut saved = read(path)?;
                let before = saved.len();
                saved.retain(|text| *text != entry.text);
                if saved.len() != before { write(path, &saved)?; }
                Ok::<(), String>(())
            })();
            result.map_err(|e| fill(tr("Não consegui confirmar a exibição dos avisos. Eles podem reaparecer na próxima abertura.\n\n{}"), &[&e]))?;
        }
        Ok(())
    }

    pub fn load(&mut self) -> Result<(), String> {
        for text in read(self.path()?)? {
            if !self.pending.iter().any(|e| e.text == text) {
                self.pending.push(Entry { text, previous: true, persisted: true });
            }
        }
        Ok(())
    }

    pub fn persist(&mut self) -> Result<(), String> {
        if self.pending.is_empty() {
            self.problem = None;
            self.dirty = false;
            return Ok(());
        }
        if !self.dirty { return self.problem.clone().map_or(Ok(()), Err); }
        self.dirty = false; // Falha não vira polling de disco a cada timer.
        let result = (|| {
            let path = self.path()?;
            let old = read(path)?;
            let mut saved = old.clone();
            for entry in &self.pending {
                if !saved.contains(&entry.text) {
                    if saved.len() == MAX_NOTICES {
                        return Err(tr("os avisos passam do limite de 128 mensagens ou 256 KB").into());
                    }
                    saved.push(entry.text.clone());
                }
            }
            if saved != old { write(path, &saved)?; }
            Ok::<(), String>(())
        })();
        match result {
            Ok(()) => {
                for entry in &mut self.pending { entry.persisted = true; }
                self.problem = None;
                Ok(())
            }
            Err(error) => {
                let text = fill(tr("Não consegui guardar os avisos para a próxima abertura.\n\n{}"), &[&error]);
                self.problem = Some(text.clone());
                Err(text)
            }
        }
    }

    fn path(&self) -> Result<&Path, String> {
        self.path.as_deref().filter(|p| p.is_absolute()).ok_or_else(|| tr("pasta de dados indisponível (%APPDATA%)").to_string())
    }

    pub fn exit_problem(&self) -> Option<String> {
        if self.session_ending {
            return None;
        }
        self.problem.as_ref().map(|problem| format!("{problem}\n\n{}", self.pending.iter().map(|e| e.text.as_str()).collect::<Vec<_>>().join("\n\n")))
    }
}

impl Extend<String> for Warnings {
    fn extend<T: IntoIterator<Item = String>>(&mut self, iter: T) {
        for text in iter {
            self.push(text);
        }
    }
}

#[cfg(test)]
mod tests;
