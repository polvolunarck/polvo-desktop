//! Autenticação PAM da tela de bloqueio (ADR 0052).
//!
//! FFI direto contra a `libpam.so.0` do sistema — nenhuma
//! crate nova: as crates de PAM do crates.io são pouco
//! mantidas e embrulhariam exatamente estas seis funções; o
//! FFI aqui é menor, auditável e não pede `libpam0g-dev` no
//! build (o `build.rs` linka pelo soname, `-l:libpam.so.0`).
//! A libpam está em todo Debian (o login depende dela).
//!
//! Regras de segurança deste módulo:
//! - a senha vive num [`SecretString`] que zera a memória ao
//!   limpar/cair; nunca é logada, nem o hash, nem o motivo da
//!   recusa (o resultado é só sucesso/falha genérico);
//! - a conversa PAM responde `PAM_PROMPT_ECHO_OFF` com a
//!   senha e `PAM_PROMPT_ECHO_ON` com o usuário; mensagens de
//!   erro/info do PAM são descartadas (não vazam para a tela
//!   nem para o log — a tela mostra só o erro genérico);
//! - serviço PAM `polvo-compositor` (arquivo em
//!   `packaging/pam.d/`, instalado em `/etc/pam.d/`); sem o
//!   arquivo, cai para o serviço `login` do sistema — nunca
//!   para o `other`, que no Debian nega tudo e trancaria o
//!   usuário fora;
//! - quem chama roda isto numa thread (o PAM pode demorar:
//!   atraso anti-força-bruta do `pam_unix`, módulos de rede)
//!   — o loop do compositor nunca espera autenticação.

use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;

/// Senha em memória com zeroização ao limpar/cair. Sem
/// `Debug`/`Display` de propósito: não dá para logar por
/// acidente.
pub struct SecretString {
    text: String,
}

impl SecretString {
    pub fn new() -> Self {
        Self {
            text: String::new(),
        }
    }

    pub fn push(&mut self, ch: char) {
        self.text.push(ch);
    }

    pub fn pop(&mut self) {
        if let Some(ch) = self.text.chars().next_back() {
            // Zera os bytes do caractere antes de truncar (o
            // buffer mantém a capacidade; sem isto a senha
            // ficaria legível na memória livre da String).
            let start = self.text.len() - ch.len_utf8();
            let bytes = unsafe { self.text.as_bytes_mut() };
            for byte in &mut bytes[start..] {
                unsafe { std::ptr::write_volatile(byte, 0) };
            }
            self.text.truncate(start);
        }
    }

    pub fn clear(&mut self) {
        let bytes = unsafe { self.text.as_bytes_mut() };
        for byte in bytes.iter_mut() {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        self.text.clear();
    }

    /// Conteúdo em texto — SÓ para o "mostrar senha" da
    /// tela de desbloquear, a pedido explícito do usuário.
    /// Nunca logar, nunca guardar cópia.
    pub(crate) fn reveal(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Quantidade de caracteres (para os pontinhos da tela —
    /// nunca o conteúdo).
    pub fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    fn as_str(&self) -> &str {
        &self.text
    }

    /// Confere sem expor o conteúdo (autenticador falso dos
    /// testes).
    #[cfg(test)]
    pub(crate) fn matches(&self, expected: &str) -> bool {
        self.text == expected
    }
}

impl Default for SecretString {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Resultado genérico da autenticação: a tela e o log só
/// sabem sucesso ou falha — nunca o motivo (senha errada,
/// conta expirada e PAM indisponível são indistinguíveis
/// para quem está na frente da tela).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthOutcome {
    Success,
    Failure,
}

/// Quem confere a senha. O compositor usa [`PamAuthenticator`];
/// os testes injetam um falso — teste nunca fala com o PAM
/// real nem usa senha real.
pub trait Authenticator: Send + Sync {
    fn authenticate(&self, user: &str, password: &SecretString) -> AuthOutcome;
}

/// Autenticador real: PAM do sistema.
pub struct PamAuthenticator;

impl Authenticator for PamAuthenticator {
    fn authenticate(&self, user: &str, password: &SecretString) -> AuthOutcome {
        check_password_pam(user, password.as_str())
    }
}

/// Usuário da sessão: o dono do processo (`getpwuid(getuid())`),
/// com `$USER` de reserva. É para ele que a tela pede a senha.
pub fn session_user() -> Option<String> {
    unsafe {
        let uid = libc::getuid();
        let entry = libc::getpwuid(uid);
        if !entry.is_null() && !(*entry).pw_name.is_null() {
            let name = std::ffi::CStr::from_ptr((*entry).pw_name)
                .to_string_lossy()
                .into_owned();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    std::env::var("USER").ok().filter(|u| !u.is_empty())
}

// --- FFI da libpam (security/pam_appl.h) ---

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_USER: c_int = 2;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type PamConvFn = unsafe extern "C" fn(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<PamConvFn>,
    appdata_ptr: *mut c_void,
}

#[repr(C)]
struct PamHandle {
    _private: [u8; 0],
}

extern "C" {
    fn pam_start(
        service: *const c_char,
        user: *const c_char,
        conv: *const PamConv,
        handle: *mut *mut PamHandle,
    ) -> c_int;
    fn pam_authenticate(handle: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_acct_mgmt(handle: *mut PamHandle, flags: c_int) -> c_int;
    fn pam_set_item(handle: *mut PamHandle, item_type: c_int, item: *const c_void) -> c_int;
    fn pam_end(handle: *mut PamHandle, status: c_int) -> c_int;
}

/// Dados da conversa: usuário + senha, só durante a chamada.
struct ConvData {
    user: CString,
    password: CString,
}

/// Conversa PAM: responde aos prompts sem mostrar nada.
/// Aloca as respostas com `calloc` (o PAM as libera com
/// `free`). Qualquer prompt inesperado vira resposta vazia —
/// nunca erro que vaze detalhe.
unsafe extern "C" fn conversation(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return 19; // PAM_CONV_ERR
    }
    let data = &*(appdata_ptr as *const ConvData);
    let responses =
        libc::calloc(num_msg as usize, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
    if responses.is_null() {
        return 19; // PAM_CONV_ERR
    }
    for i in 0..num_msg as isize {
        let message = &**msg.offset(i);
        let answer: &CString = match message.msg_style {
            PAM_PROMPT_ECHO_OFF => &data.password,
            PAM_PROMPT_ECHO_ON => &data.user,
            // PAM_ERROR_MSG / PAM_TEXT_INFO: descarta em
            // silêncio (não mostrar nem logar).
            _ => {
                (*responses.offset(i)).resp = std::ptr::null_mut();
                continue;
            }
        };
        let copy = libc::strdup(answer.as_ptr());
        if copy.is_null() {
            // Libera o que já foi alocado e falha genérico.
            for j in 0..i {
                libc::free((*responses.offset(j)).resp as *mut c_void);
            }
            libc::free(responses as *mut c_void);
            return 19; // PAM_CONV_ERR
        }
        (*responses.offset(i)).resp = copy;
    }
    *resp = responses;
    PAM_SUCCESS
}

/// Serviço PAM a usar: o nosso, se o arquivo existir no
/// sistema; senão o `login` (que existe em todo Debian e
/// inclui o `common-auth`).
fn pam_service() -> &'static str {
    if Path::new("/etc/pam.d/polvo-compositor").exists() {
        "polvo-compositor"
    } else {
        "login"
    }
}

/// Confere usuário+senha no PAM. Só sucesso/falha sai daqui.
fn check_password_pam(user: &str, password: &str) -> AuthOutcome {
    let (Ok(user_c), Ok(password_c), Ok(service_c)) = (
        CString::new(user),
        CString::new(password),
        CString::new(pam_service()),
    ) else {
        return AuthOutcome::Failure;
    };
    let data = ConvData {
        user: user_c,
        password: password_c,
    };
    let conv = PamConv {
        conv: Some(conversation),
        appdata_ptr: &data as *const ConvData as *mut c_void,
    };
    unsafe {
        let mut handle: *mut PamHandle = std::ptr::null_mut();
        let status = pam_start(service_c.as_ptr(), data.user.as_ptr(), &conv, &mut handle);
        if status != PAM_SUCCESS || handle.is_null() {
            log::warn!("tela de bloqueio: PAM não iniciou (código {status})");
            return AuthOutcome::Failure;
        }
        // O usuário já vai no pam_start; o set_item reforça
        // para módulos que leem o item PAM_USER.
        let _ = pam_set_item(handle, PAM_USER, data.user.as_ptr() as *const c_void);
        let mut status = pam_authenticate(handle, 0);
        if status == PAM_SUCCESS {
            // Conta válida (não expirada/bloqueada)? Recusa
            // genérica se não — igual a senha errada na tela.
            status = pam_acct_mgmt(handle, 0);
        }
        let outcome = if status == PAM_SUCCESS {
            AuthOutcome::Success
        } else {
            AuthOutcome::Failure
        };
        pam_end(handle, status);
        outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_counts_and_clears() {
        let mut secret = SecretString::new();
        assert!(secret.is_empty());
        secret.push('ç');
        secret.push('a');
        assert_eq!(secret.char_count(), 2);
        secret.pop();
        assert_eq!(secret.char_count(), 1);
        secret.clear();
        assert!(secret.is_empty());
        assert_eq!(secret.char_count(), 0);
    }

    #[test]
    fn session_user_resolves() {
        // Neste host há usuário; o teste só exige não-vazio
        // quando resolve (sem getpwuid nem $USER, None é
        // resposta honesta).
        if let Some(user) = session_user() {
            assert!(!user.is_empty());
        }
    }
}
