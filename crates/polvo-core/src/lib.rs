//! Núcleo do Polvo Desktop.
//!
//! Todo crate do workspace depende daqui para erro, resultado e log.
//! Não depende de Wayland, EGL, D-Bus ou qualquer serviço do sistema.

use thiserror::Error;

/// Nome do ambiente.
pub const NAME: &str = "Polvo Desktop";
/// Versão do workspace (0.1.0 na Fase 1).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Erro único do workspace. Variantes novas só entram com justificativa
/// e com o local que as produz documentado.
#[derive(Debug, Error)]
pub enum Error {
    #[error("E/S: {0}")]
    Io(#[from] std::io::Error),

    #[error("TOML inválido: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("JSON inválido: {0}")]
    Json(#[from] serde_json::Error),

    #[error("configuração inválida: {0}")]
    Config(String),

    #[error("Wayland indisponível: {0}")]
    Wayland(String),

    #[error("D-Bus indisponível: {0}")]
    Dbus(String),

    #[error("áudio indisponível: {0}")]
    Audio(String),

    #[error("renderizador indisponível: {0}")]
    Renderer(String),

    #[error("IPC indisponível: {0}")]
    Ipc(String),

    /// Compositor próprio indisponível (Fase 10): sem DRM/GPU,
    /// sem seat, sem EGL — produzido por `polvo-compositor::backend`.
    #[error("compositor indisponível: {0}")]
    Compositor(String),

    /// Recurso real, mas ainda não implementado nesta fase. Nunca usar
    /// para esconder um erro de outra origem.
    #[error("não suportado aqui: {0}")]
    Unsupported(String),

    /// Funcionalidade de fase futura, chamada antes da hora.
    #[error("não implementado (fase futura): {0}")]
    NotImplemented(String),
}

/// Resultado padrão do workspace.
pub type Result<T> = std::result::Result<T, Error>;

/// Inicializa o log (env_logger). `RUST_LOG=polvo_shell=debug` etc.
/// Chamar uma vez, no início do binário. Falha silenciosa não existe:
/// se o logger já foi inicializado, retorna erro em vez de ignorar.
pub fn init_logging() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .try_init()
        .map_err(|e| Error::Config(format!("logger já inicializado: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_set() {
        // Versão semântica major.minor.patch, vinda do Cargo.toml.
        assert_eq!(VERSION.split('.').count(), 3);
        assert_eq!(NAME, "Polvo Desktop");
    }

    #[test]
    fn error_display_is_human_readable() {
        let e = Error::Unsupported("teste".to_string());
        assert!(e.to_string().contains("teste"));
        let e = Error::NotImplemented("fase 4".to_string());
        assert!(e.to_string().contains("fase 4"));
    }

    #[test]
    fn io_error_converts() {
        let io = std::io::Error::new(std::io::ErrorKind::NotFound, "ausente");
        let e = Error::from(io);
        assert!(matches!(e, Error::Io(_)));
    }
}
