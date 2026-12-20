//! `linux-dmabuf` (zwp_linux_dmabuf_v1) — ADR 0052.
//!
//! O Smithay 0.7.0 suporta o protocolo inteiro (feedback v4
//! incluso); o que faltava era ligar: o global só é criado
//! quando o backend gráfico sobe (`init_graphics_inner`),
//! com os formatos que o `GlesRenderer` anuncia
//! (`dmabuf_formats`) e o device do nó DRM aberto. Sem GPU,
//! o global não existe e os clientes usam `wl_shm`, como
//! antes — nada de anunciar suporte que não há.
//!
//! Cada dmabuf que um cliente cria é importado de verdade
//! no renderer aqui (`dmabuf_imported`): se a importação
//! falha, o cliente recebe o erro do protocolo e cai para
//! shm, em vez de mapear uma janela preta. Depois disso, o
//! caminho é o que já existia: o hook pós-commit
//! (`on_commit_buffer_handler`) importa o buffer da
//! superfície e o `attached_buffer_size` já lia o tamanho
//! dmabuf do `RendererSurfaceState`.
//!
//! Limite honesto: o feedback é o padrão (tranche de render
//! no device principal); tranche de scanout por saída
//! (formatos dos planos DRM) fica para quando houver prova
//! em hardware — sem ela, cliente dmabuf compõe via GLES,
//! sem direct scanout garantido.

use smithay::backend::renderer::ImportDma;
use smithay::wayland::dmabuf::{
    DmabufFeedbackBuilder, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier,
};

use crate::server::ServerState;

/// Estado do protocolo dmabuf (um campo no `ServerState`).
pub struct DmabufProtocolState {
    state: DmabufState,
    /// Global criado quando a GPU sobe (`None` sem GPU).
    global: Option<DmabufGlobal>,
}

impl DmabufProtocolState {
    pub fn new() -> Self {
        Self {
            state: DmabufState::new(),
            global: None,
        }
    }

    /// O global já foi anunciado aos clientes?
    pub fn announced(&self) -> bool {
        self.global.is_some()
    }
}

impl Default for DmabufProtocolState {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerState {
    /// Cria o global `zwp_linux_dmabuf_v1` com os formatos do
    /// renderer e o device do nó DRM (`main_device` = dev_t
    /// do nó). Chamado uma vez, quando o backend gráfico
    /// sobe; sem formatos, não anuncia nada.
    pub(crate) fn announce_dmabuf(&mut self, main_device: u64) {
        if self.dmabuf.announced() {
            return;
        }
        let Some(graphics) = self.graphics.as_mut() else {
            return;
        };
        let formats: Vec<_> = graphics.renderer.dmabuf_formats().into_iter().collect();
        if formats.is_empty() {
            log::warn!("dmabuf: renderer sem formatos; global não anunciado");
            return;
        }
        let feedback = match DmabufFeedbackBuilder::new(main_device, formats.clone()).build() {
            Ok(feedback) => feedback,
            Err(e) => {
                log::warn!("dmabuf: feedback inválido ({e}); global não anunciado");
                return;
            }
        };
        let global = self
            .dmabuf
            .state
            .create_global_with_default_feedback::<Self>(&self.display_handle, &feedback);
        self.dmabuf.global = Some(global);
        log::info!(
            "dmabuf: zwp_linux_dmabuf_v1 anunciado ({} formatos)",
            formats.len()
        );
    }

    /// O global dmabuf está anunciado? (teste/log)
    pub fn dmabuf_announced(&self) -> bool {
        self.dmabuf.announced()
    }
}

impl DmabufHandler for ServerState {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf.state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: smithay::backend::allocator::dmabuf::Dmabuf,
        notifier: ImportNotifier,
    ) {
        // Importa de verdade: formato/modificador que o GLES
        // não aceita vira erro do protocolo para o cliente
        // (ele cai para shm), nunca janela preta silenciosa.
        let imported = self
            .graphics
            .as_mut()
            .is_some_and(|graphics| graphics.renderer.import_dmabuf(&dmabuf, None).is_ok());
        if imported {
            if let Err(e) = notifier.successful::<Self>() {
                log::warn!("dmabuf: buffer não criado para o cliente ({e:?})");
            }
        } else {
            log::warn!("dmabuf: importação recusada pelo renderer");
            notifier.failed();
        }
    }
}
