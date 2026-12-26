//! O Gerenciador de Credenciais de verdade (e as variáveis de ambiente que
//! servem de chave). Só é compilado em release — ver `secret`.

use std::{mem::zeroed, ptr::null_mut};

use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_SUCCESS},
    Security::Credentials::*,
    System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ},
};

use super::{blob_slice, decode_blob, zeroize_str, zeroize_u16, KeySource};
use crate::{lang::tr, win::w};

/// Nome da credencial: "StayAlone:<nome>".
fn target(name: &str) -> Vec<u16> {
    w(&format!("StayAlone:{name}"))
}

/// Onde a chave está (sem ler o valor).
pub fn find(name: &str) -> Option<KeySource> {
    unsafe {
        let mut cred: *mut CREDENTIALW = null_mut();
        if CredReadW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) != 0 {
            CredFree(cred.cast());
            return Some(KeySource::Vault);
        }
    }
    let in_process = std::env::var(name).is_ok_and(|v| !v.trim().is_empty());
    (in_process || user_env(name).is_some()).then_some(KeySource::Environment)
}

/// O valor, nesta ordem: Gerenciador de Credenciais, variável de ambiente deste
/// processo, variável do usuário criada depois (ex.: `setx`).
pub fn lookup(name: &str) -> Option<String> {
    vault(name).or_else(|| std::env::var(name).ok()).or_else(|| user_env(name))
}

pub fn missing() -> String {
    tr("falta a chave da API: cole em Configurações → Conversa.").into()
}

pub fn store(name: &str, key: &[u8]) -> bool {
    let mut target = target(name);
    let mut user = w("StayAlone");
    let mut blob = key.to_vec();
    let ok = unsafe {
        let mut cred: CREDENTIALW = zeroed();
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = target.as_mut_ptr();
        cred.UserName = user.as_mut_ptr();
        cred.CredentialBlobSize = blob.len() as u32;
        cred.CredentialBlob = blob.as_mut_ptr();
        cred.Persist = CRED_PERSIST_LOCAL_MACHINE; // só neste PC, não viaja com o perfil
        CredWriteW(&cred, 0) != 0
    };
    super::zeroize_bytes(&mut blob);
    ok
}

pub fn delete(name: &str) -> Result<(), u32> {
    let target = target(name);
    unsafe {
        if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) != 0 {
            Ok(())
        } else {
            // Capture antes de qualquer outra chamada ao Windows; não lê a chave.
            Err(GetLastError())
        }
    }
}

fn vault(name: &str) -> Option<String> {
    unsafe {
        let mut cred: *mut CREDENTIALW = null_mut();
        if CredReadW(target(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() {
            return None;
        }
        let c = &*cred;
        // SAFETY: `cred` permanece válido até `CredFree` abaixo; `blob_slice` garante ponteiro
        // não nulo e tamanho em `1..=MAX_BLOB`.
        let key = blob_slice(c.CredentialBlob, c.CredentialBlobSize).and_then(decode_blob);
        CredFree(cred.cast());
        key
    }
}

/// Variável do usuário (HKCU\Environment), inclusive as criadas depois que o app abriu.
fn user_env(name: &str) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w("Environment").as_ptr(),
            w(name).as_ptr(),
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    let mut value = (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buf[..len]));
    zeroize_u16(&mut buf);
    if value.as_ref().is_some_and(|v| v.trim().is_empty()) {
        if let Some(v) = value.as_mut() {
            zeroize_str(v);
        }
        return None;
    }
    value
}
