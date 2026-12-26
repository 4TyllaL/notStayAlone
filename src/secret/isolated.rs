//! Cofre de mentira para testes e debug: só memória, morre com o processo. Não
//! toca no Windows nem em variável de ambiente — ver `secret`.

use std::{
    collections::BTreeMap,
    sync::{Mutex, MutexGuard},
};

use super::KeySource;
use crate::lang::tr;
use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;

static STORE: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn store_lock() -> MutexGuard<'static, BTreeMap<String, String>> {
    STORE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn find(name: &str) -> Option<KeySource> {
    store_lock().contains_key(name).then_some(KeySource::Vault)
}

pub fn lookup(name: &str) -> Option<String> {
    store_lock().get(name).cloned()
}

/// O processo `--ia` nasce com o cofre vazio: nada com chave chega a ser enviado.
pub fn missing() -> String {
    tr("modo de teste: as chaves reais estão desativadas.").into()
}

pub fn store(name: &str, key: &[u8]) -> bool {
    let Ok(value) = std::str::from_utf8(key) else { return false };
    store_lock().insert(name.to_string(), value.to_string());
    true
}

pub fn delete(name: &str) -> Result<(), u32> {
    store_lock().remove(name).map(|_| ()).ok_or(ERROR_NOT_FOUND)
}
