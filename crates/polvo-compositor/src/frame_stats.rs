//! Contador de quadros do compositor próprio — Fase 14 (ADR 0025).
//!
//! Até a Fase 13, o único contador de quadros vivia na memória
//! (`OutputCompositor::frames_presented` / `frames_queued`) e os
//! `log::warn!` / `log::debug!` do servidor não iam a lugar
//! nenhum (nenhum logger inicializado no binário). Sem isso, a
//! prova do quadro no alvo dependia de olhar a tela — e o
//! screendump do QEMU congela quando o compositor assume o DRM
//! (ver ADR 0024). Este módulo resolve os dois lados:
//!
//! - `FrameStats`: contagem pura e testável sem GPU (quadros
//!   enfileirados/apresentados, vblanks, dano, quadros vazios e
//!   falhas, com os instantes do último quadro e do último
//!   vblank em ms desde o epoch).
//! - `stats_path()`: o arquivo de estado legível de fora —
//!   `$XDG_RUNTIME_DIR/polvo-compositor-frames.txt`, ou
//!   `/tmp/polvo-compositor-frames.txt` sem `XDG_RUNTIME_DIR`.
//!   O servidor o reescreve (temporário + rename, atômico) a
//!   cada quadro enfileirado e a cada vblank; o formato é
//!   `chave=valor`, uma por linha, para ler com `cat`/`grep`
//!   no guest ou no host.
//!
//! O que este contador prova (e o que não prova): `queued > 0`
//! prova que `present_frame` renderizou e enfileirou um quadro
//! com dano; `presented > 0` (via `on_vblank`, que só roda no
//! evento de page-flip do DRM) prova que o CRTC varreu o quadro
//! — isto é, o conteúdo chegou ao scanout. Não prova cor nem
//! conteúdo por pixel (isso exigiria ler o framebuffer) nem
//! desempenho (não há taxa por segundo aqui, só totais).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Nome do arquivo de estado dos quadros, dentro do
/// `$XDG_RUNTIME_DIR` (ou do `/tmp`, sem ele).
pub const STATS_FILE_NAME: &str = "polvo-compositor-frames.txt";

/// Contadores de quadros da sessão (totais desde o início).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct FrameStats {
    /// Quadros apresentados (vblank recebido após o enqueue).
    pub presented: u64,
    /// Quadros renderizados e enfileirados (`present_frame`).
    pub queued: u64,
    /// Eventos de vblank/page-flip recebidos do DRM.
    pub vblanks: u64,
    /// Retângulos de dano consumidos pelos quadros enfileirados.
    pub damage_rects: u64,
    /// Quadros com dano que o tracker considerou vazios
    /// (`render_frame` com `is_empty` — nada mudou).
    pub empty_frames: u64,
    /// Quadros que falharam (`present_frame` com erro).
    pub failed_frames: u64,
    /// Instante do último quadro apresentado (ms desde o epoch).
    pub last_present_unix_ms: u64,
    /// Instante do último vblank (ms desde o epoch).
    pub last_vblank_unix_ms: u64,
}

impl FrameStats {
    /// Um quadro foi renderizado e enfileirado, consumindo
    /// `damage_rects` retângulos de dano.
    pub fn record_queued(&mut self, damage_rects: u64) {
        self.queued += 1;
        self.damage_rects += damage_rects;
    }

    /// Um quadro enfileirado foi apresentado (vblank).
    pub fn record_presented(&mut self) {
        self.presented += 1;
        self.last_present_unix_ms = now_unix_ms();
    }

    /// Um evento de vblank/page-flip chegou do DRM.
    pub fn record_vblank(&mut self) {
        self.vblanks += 1;
        self.last_vblank_unix_ms = now_unix_ms();
    }

    /// Um quadro com dano saiu vazio do tracker.
    pub fn record_empty(&mut self) {
        self.empty_frames += 1;
    }

    /// Um quadro falhou ao apresentar.
    pub fn record_failed(&mut self) {
        self.failed_frames += 1;
    }

    /// Resumo de uma linha, para o log (`info` a cada 60
    /// quadros enfileirados) e para o fim da sessão.
    pub fn summary(&self) -> String {
        format!(
            "quadros: enfileirados={} apresentados={} vblanks={} dano_rects={} vazios={} falhas={}",
            self.queued,
            self.presented,
            self.vblanks,
            self.damage_rects,
            self.empty_frames,
            self.failed_frames,
        )
    }

    /// Formato `chave=valor`, uma por linha, para o arquivo de
    /// estado. A primeira linha é o resumo; as demais, os
    /// contadores e os instantes, para `grep` no guest/host.
    pub fn format(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.summary());
        out.push('\n');
        for (key, value) in [
            ("queued", self.queued),
            ("presented", self.presented),
            ("vblanks", self.vblanks),
            ("damage_rects", self.damage_rects),
            ("empty_frames", self.empty_frames),
            ("failed_frames", self.failed_frames),
            ("last_present_unix_ms", self.last_present_unix_ms),
            ("last_vblank_unix_ms", self.last_vblank_unix_ms),
        ] {
            out.push_str(key);
            out.push('=');
            out.push_str(&value.to_string());
            out.push('\n');
        }
        out
    }

    /// Escreve o estado no arquivo (temporário + rename, para
    /// nunca deixar um arquivo pela metade para quem lê de fora).
    pub fn write_to(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, self.format())?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

/// Ms desde o epoch Unix (0 sem relógio — nunca falha).
fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Caminho do arquivo de estado para um `XDG_RUNTIME_DIR`
/// dado (`None` = sem ele). Função pura, para testar sem
/// tocar o ambiente (os testes do workspace rodam em paralelo
/// e mexer em variável de ambiente neles é corrida).
pub fn stats_path_for(runtime_dir: Option<&str>) -> PathBuf {
    match runtime_dir {
        Some(dir) if !dir.is_empty() => Path::new(dir).join(STATS_FILE_NAME),
        _ => Path::new("/tmp").join(STATS_FILE_NAME),
    }
}

/// Caminho do arquivo de estado nesta sessão: o
/// `$XDG_RUNTIME_DIR` quando existe, senão o `/tmp`.
pub fn stats_path() -> PathBuf {
    stats_path_for(std::env::var("XDG_RUNTIME_DIR").ok().as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counting_is_exact() {
        let mut stats = FrameStats::default();
        assert_eq!(stats.queued, 0);
        assert_eq!(stats.presented, 0);
        stats.record_queued(3);
        stats.record_queued(0);
        stats.record_presented();
        stats.record_vblank();
        stats.record_vblank();
        stats.record_empty();
        stats.record_failed();
        assert_eq!(stats.queued, 2);
        assert_eq!(stats.damage_rects, 3);
        assert_eq!(stats.presented, 1);
        assert_eq!(stats.vblanks, 2);
        assert_eq!(stats.empty_frames, 1);
        assert_eq!(stats.failed_frames, 1);
        assert!(stats.last_present_unix_ms > 0);
        assert!(stats.last_vblank_unix_ms > 0);
    }

    #[test]
    fn summary_and_format_carry_the_numbers() {
        let mut stats = FrameStats::default();
        stats.record_queued(5);
        stats.record_presented();
        stats.record_vblank();
        let summary = stats.summary();
        assert!(summary.contains("enfileirados=1"));
        assert!(summary.contains("apresentados=1"));
        assert!(summary.contains("vblanks=1"));
        assert!(summary.contains("dano_rects=5"));
        let formatted = stats.format();
        assert!(formatted.starts_with(&summary));
        assert!(formatted.contains("\nqueued=1\n"));
        assert!(formatted.contains("\npresented=1\n"));
        assert!(formatted.contains("\nlast_present_unix_ms="));
    }

    #[test]
    fn write_to_roundtrips_atomically() {
        let dir = std::env::temp_dir().join("polvo-f14-frame-stats");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(STATS_FILE_NAME);
        let mut stats = FrameStats::default();
        stats.record_queued(2);
        stats.record_presented();
        stats.write_to(&path).unwrap();
        // Sem arquivo temporário sobrando.
        assert!(!path.with_extension("tmp").exists());
        let back = std::fs::read_to_string(&path).unwrap();
        assert_eq!(back, stats.format());
        assert!(back.contains("\nqueued=1\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stats_path_prefers_runtime_dir() {
        assert_eq!(
            stats_path_for(Some("/run/user/1000")),
            PathBuf::from("/run/user/1000/polvo-compositor-frames.txt")
        );
        assert_eq!(
            stats_path_for(None),
            PathBuf::from("/tmp/polvo-compositor-frames.txt")
        );
        assert_eq!(
            stats_path_for(Some("")),
            PathBuf::from("/tmp/polvo-compositor-frames.txt")
        );
    }
}
