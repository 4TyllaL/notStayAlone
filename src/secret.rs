//! Chave da API no Gerenciador de Credenciais do Windows, protegida pela sua
//! conta (DPAPI). Nunca em arquivo do app nem em variável de ambiente — que todo
//! programa aberto depois herdaria. Quem lê o valor é só o processo `--ia` (`ai`).
//!
//! Onde as chaves moram é decidido **na compilação**, sem chave de liga/desliga:
//! - release: `vault` (o Gerenciador de Credenciais de verdade);
//! - `cargo test` (também com `--release`) e builds de debug: `isolated`, uma
//!   gaveta em memória. O código que fala com o Windows nem entra no executável,
//!   então não há como cair nas chaves reais por engano.

use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;

use crate::lang::{fill, tr};

#[cfg(any(test, debug_assertions))]
mod isolated;
#[cfg(any(test, debug_assertions))]
use isolated as backend;

#[cfg(not(any(test, debug_assertions)))]
mod vault;
#[cfg(not(any(test, debug_assertions)))]
use vault as backend;

/// `true` = este build não enxerga as chaves reais (testes e debug).
pub const ISOLATED: bool = cfg!(any(test, debug_assertions));

/// Limite defensivo acima do máximo da API do Windows (`CRED_MAX_CREDENTIAL_BLOB_SIZE`, 2560 bytes).
#[cfg(any(test, not(debug_assertions)))]
const MAX_BLOB: usize = 4096;

/// Onde a chave está guardada.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeySource {
    /// No Gerenciador de Credenciais (colada nas Configurações).
    Vault,
    /// Numa variável de ambiente que você mesmo criou (ex.: `setx`).
    #[cfg_attr(any(test, debug_assertions), allow(dead_code))] // o cofre de teste não olha o ambiente
    Environment,
}

/// Zera bytes de forma volátil para impedir que o otimizador (LLVM/LTO) remova a limpeza.
pub fn zeroize_bytes(bytes: &mut [u8]) {
    for b in bytes {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Zera um `String` (com conteúdo ASCII/UTF-8 válido: bytes zero continuam sendo UTF-8 válido).
pub fn zeroize_str(text: &mut String) {
    unsafe { zeroize_bytes(text.as_bytes_mut()) };
    text.clear();
}

/// Zera uma fatia `u16` (ex.: buffers UTF-16 de APIs Win32) de forma volátil.
pub fn zeroize_u16(units: &mut [u16]) {
    for u in units {
        unsafe { std::ptr::write_volatile(u, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Nome aceito para identificar a chave (ex.: GEMINI_API_KEY).
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Formato plausível de chave: sem espaços nem caracteres de controle
/// (evita, por exemplo, quebrar o cabeçalho HTTP em que ela vai).
pub fn valid_key(key: &str) -> bool {
    (8..=512).contains(&key.len()) && key.chars().all(|c| c.is_ascii_graphic())
}

/// Onde a chave está (sem ler o valor) — para a aba Conversa.
pub fn find(name: &str) -> Option<KeySource> {
    if !valid_name(name) {
        return None;
    }
    backend::find(name)
}

/// O valor da chave, nesta ordem: Gerenciador de Credenciais, variável de ambiente
/// deste processo, variável do usuário criada depois (ex.: `setx`).
/// `Ok(None)` = o serviço não usa chave (nome vazio, ex.: Ollama).
pub fn read(name: &str) -> Result<Option<String>, String> {
    if name.is_empty() {
        return Ok(None);
    }
    if !valid_name(name) {
        return Err(tr("api_key_env inválido no chat.ini (use letras, números e _).").into());
    }
    let mut raw = backend::lookup(name).ok_or_else(backend::missing)?;
    let trimmed = raw.trim();
    let mut key = if trimmed.len() == raw.len() {
        raw
    } else {
        let copy = trimmed.to_string();
        zeroize_str(&mut raw);
        copy
    };
    if key.is_empty() {
        zeroize_str(&mut key);
        return Err(tr("falta a chave da API: cole em Configurações → Conversa.").into());
    }
    // Uma chave com quebra de linha poderia injetar cabeçalhos HTTP.
    if !key.chars().all(|c| c.is_ascii_graphic()) {
        zeroize_str(&mut key);
        return Err(tr("a chave da API tem caracteres inválidos — cole de novo em Configurações → Conversa.").into());
    }
    Ok(Some(key))
}

/// Extrai a fatia de bytes de `CREDENTIALW` validando ponteiro nulo, tamanho zero e teto.
///
/// # Safety
/// Se `ptr` não for nulo e `size` estiver em `1..=MAX_BLOB`, `ptr` deve apontar para
/// `size` bytes válidos e inicializados durante a vida `'a`.
#[cfg(any(test, not(debug_assertions)))]
unsafe fn blob_slice<'a>(ptr: *const u8, size: u32) -> Option<&'a [u8]> {
    let len = usize::try_from(size).ok()?;
    if ptr.is_null() || len == 0 || len > MAX_BLOB {
        return None;
    }
    Some(std::slice::from_raw_parts(ptr, len))
}

/// O app grava em UTF-8; o `cmdkey` do Windows grava em UTF-16. Aceita os dois.
#[cfg(any(test, not(debug_assertions)))]
fn decode_blob(blob: &[u8]) -> Option<String> {
    let utf16 = blob.len().is_multiple_of(2) && !blob.is_empty() && blob.iter().skip(1).step_by(2).all(|&b| b == 0);
    if utf16 {
        let mut units: Vec<u16> = blob.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let value = String::from_utf16(&units).ok();
        zeroize_u16(&mut units);
        value
    } else {
        std::str::from_utf8(blob).ok().map(str::to_owned)
    }
}

pub fn save(name: &str, key: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err(tr("o nome da chave só pode ter letras, números e _.").into());
    }
    if !valid_key(key) {
        return Err(tr("isso não parece uma chave de API (sem espaços, de 8 a 512 caracteres).").into());
    }
    let mut blob = key.as_bytes().to_vec();
    let ok = backend::store(name, &blob);
    zeroize_bytes(&mut blob);
    if ok {
        Ok(())
    } else {
        Err(tr("o Windows não deixou guardar a chave.").into())
    }
}

/// Remove só a entrada salva pelo app; não muda variáveis de ambiente.
pub fn remove(name: &str) -> Result<(), String> {
    remove_with(name, backend::delete)
}

fn remove_with(name: &str, delete: impl FnOnce(&str) -> Result<(), u32>) -> Result<(), String> {
    if !valid_name(name) {
        return Err(tr("o nome da chave só pode ter letras, números e _.").into());
    }
    match delete(name) {
        Ok(()) | Err(ERROR_NOT_FOUND) => Ok(()),
        Err(code) => Err(fill(
            tr("Não consegui remover a chave salva {} (erro {}). Tente de novo; se continuar, confira o Gerenciador de Credenciais do Windows."),
            &[&name, &code],
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_keys_are_validated() {
        assert!(valid_name("GEMINI_API_KEY"));
        assert!(!valid_name("PATH;x") && !valid_name("") && !valid_name("A B"));
        assert!(valid_key("AIzaSyD-abc_123"));
        assert!(!valid_key("abc\r\nX-Evil: 1") && !valid_key("curta") && !valid_key("com espaço aqui"));
    }

    // --- isolamento: nenhum teste pode enxergar nem mexer nas chaves reais -----------

    #[test]
    fn test_builds_are_isolated() {
        assert!(std::hint::black_box(ISOLATED));
    }

    #[test]
    fn keys_round_trip_in_the_fake_store() {
        let name = "STAYALONE_FAKE_ROUND_TRIP";
        assert_eq!(find(name), None);
        save(name, "chave-de-teste-123").unwrap();
        assert_eq!(find(name), Some(KeySource::Vault));
        assert_eq!(read(name), Ok(Some("chave-de-teste-123".into())));
        remove(name).unwrap();
        assert_eq!(find(name), None);
        assert!(read(name).is_err());
    }

    #[test]
    fn removal_failure_reports_the_code_once_and_preserves_the_fake_key() {
        assert!(std::hint::black_box(ISOLATED));
        let name = "STAYALONE_FAKE_REMOVE_FAILURE";
        let key = "dummy-removal-key-12345";
        save(name, key).unwrap();
        let calls = std::cell::Cell::new(0);
        let error = remove_with(name, |requested| {
            assert_eq!(requested, name);
            calls.set(calls.get() + 1);
            Err(5)
        }).expect_err("a remoção falhou, mas o resultado disse sucesso");
        assert_eq!(calls.get(), 1);
        assert!(error.contains(name) && error.contains('5'), "{error}");
        assert!(!error.contains(key), "o erro não pode conter o valor da chave");
        assert_eq!(read(name), Ok(Some(key.into())));
        remove(name).unwrap();
    }

    #[test]
    fn removal_rejects_invalid_names_before_calling_the_backend() {
        for name in ["".to_string(), "A B".into(), "PATH;X".into(), "inválido".into(), "A".repeat(65)] {
            assert!(remove_with(&name, |_| panic!("não pode chamar o backend com nome inválido")).is_err(), "{name}");
        }
    }

    #[test]
    fn removal_only_treats_not_found_as_idempotent_success() {
        assert!(remove_with("STAYALONE_FAKE_REMOVE_ABSENT", |_| Err(1168)).is_ok());
        for code in [0, 5, 1312] {
            assert!(remove_with("STAYALONE_FAKE_REMOVE_ERROR", |_| Err(code)).is_err(), "código {code}");
        }
        assert!(remove_with("STAYALONE_FAKE_REMOVE_SUCCESS", |_| Ok(())).is_ok());
    }

    #[test]
    fn removal_public_fake_backend_is_scoped_and_idempotent() {
        assert!(std::hint::black_box(ISOLATED));
        let name = "STAYALONE_FAKE_REMOVE_TARGET";
        let other = "STAYALONE_FAKE_REMOVE_NEIGHBOR";
        save(name, "dummy-target-key-12345").unwrap();
        save(other, "dummy-neighbor-key-12345").unwrap();
        remove(name).unwrap();
        assert_eq!(find(name), None);
        assert_eq!(find(other), Some(KeySource::Vault));
        assert_eq!(read(other), Ok(Some("dummy-neighbor-key-12345".into())));
        remove(name).unwrap();
        assert!(remove("").is_err());
        assert_eq!(find(other), Some(KeySource::Vault));
        remove(other).unwrap();
    }

    #[test]
    fn process_environment_is_never_a_fallback() {
        let name = "STAYALONE_FAKE_ENV_ONLY";
        std::env::set_var(name, "valor-do-ambiente-123");
        assert_eq!(find(name), None);
        assert!(read(name).is_err());
        std::env::remove_var(name);
    }

    /// `TEMP` existe em HKCU\Environment (e no processo) em qualquer Windows: o
    /// código real o acharia. Só leitura, sem escrever nada no registro.
    #[test]
    fn user_environment_in_the_registry_is_never_a_fallback() {
        assert!(std::env::var_os("TEMP").is_some());
        assert_eq!(find("TEMP"), None);
        assert!(read("TEMP").is_err());
    }

    /// Nomes das funções montados em pedaços, para não entrarem neste executável.
    fn credential_apis() -> Vec<String> {
        ["Read", "Write", "Delete"].iter().map(|op| format!("{}{}{}", "Cred", std::hint::black_box(op), "W")).collect()
    }

    /// A prova no binário: este executável de teste não importa o Gerenciador de Credenciais.
    #[test]
    fn test_binary_does_not_link_the_credential_manager() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        for api in credential_apis() {
            assert!(!exe.windows(api.len()).any(|w| w == api.as_bytes()), "{api} está no executável de teste");
        }
    }

    /// Só `secret/vault.rs` pode falar com o Gerenciador de Credenciais.
    #[test]
    fn only_the_vault_module_touches_the_credential_manager() {
        fn visit(dir: &std::path::Path, banned: &[String], found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, banned, found);
                } else if !path.ends_with("secret/vault.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    if banned.iter().any(|b| text.contains(b.as_str())) {
                        found.push(path.display().to_string());
                    }
                }
            }
        }
        let mut banned = credential_apis();
        banned.push(format!("Security::{}", "Credentials"));
        let mut found = Vec::new();
        visit(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &banned, &mut found);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn keys_saved_by_the_app_or_by_cmdkey_are_read() {
        assert_eq!(decode_blob(b"abc-123").as_deref(), Some("abc-123"));
        assert_eq!(decode_blob(b"a\0b\0c\0").as_deref(), Some("abc"));
    }

    #[test]
    fn null_and_invalid_blobs_are_rejected() {
        unsafe {
            assert_eq!(blob_slice(std::ptr::null(), 0), None);
            assert_eq!(blob_slice(std::ptr::null(), 16), None);
            assert_eq!(blob_slice(b"abc-123".as_ptr(), 0), None);
            assert_eq!(blob_slice(b"abc-123".as_ptr(), (MAX_BLOB + 1) as u32), None);
            assert_eq!(blob_slice(b"abc-123".as_ptr(), 7).and_then(decode_blob).as_deref(), Some("abc-123"));
            let utf16 = [b'a', 0, b'b', 0, b'c', 0];
            assert_eq!(blob_slice(utf16.as_ptr(), utf16.len() as u32).and_then(decode_blob).as_deref(), Some("abc"));
        }
    }

    #[test]
    fn reading_checks_the_name() {
        assert!(read("PATH;X").is_err());
        assert_eq!(read(""), Ok(None));
    }

    #[test]
    fn unknown_names_are_not_found() {
        assert_eq!(find("STAYALONE_TEST_NO_SUCH_KEY_42"), None);
        assert_eq!(find("inválido!"), None);
    }

    #[test]
    fn volatile_zeroize_clears_buffers() {
        let mut bytes = vec![1u8, 2, 3, 4];
        zeroize_bytes(&mut bytes);
        assert!(bytes.iter().all(|&b| b == 0));

        let mut text = String::from("sk-secret-key-123");
        zeroize_str(&mut text);
        assert!(text.is_empty());

        let mut units = vec![b'a' as u16, b'b' as u16, 0x1234];
        zeroize_u16(&mut units);
        assert!(units.iter().all(|&u| u == 0));
    }
}
