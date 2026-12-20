//! Superfícies Wayland do compositor próprio — tipos e estado.
//!
//! Fase 10 (ADR 0018): xdg-shell e layer-shell existem aqui como
//! **tipos/estado**, não como globais anunciados — não há display
//! Wayland servidor rodando nesta fase, então nenhum cliente pode
//! criar uma superfície de verdade. O registro é o que o loop de
//! eventos (fase futura) vai alimentar quando os protocolos
//! existirem do lado servidor.

/// Papel de uma superfície.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SurfaceRole {
    /// Toplevel xdg-shell (janela de app).
    Toplevel,
    /// Superfície layer-shell (painel, dock, overlay, papel de parede).
    LayerShell {
        /// Camada (ver `Layer`).
        layer: Layer,
        /// Âncora (bits do `zwlr_layer_surface_v1::anchor`).
        anchor: u32,
    },
    /// Popup (menu, tooltip) — sempre filho de outra superfície.
    Popup {
        /// Id da superfície pai.
        parent: u64,
    },
    /// Subsuperfície (parte de outra superfície).
    Subsurface {
        /// Id da superfície pai.
        parent: u64,
    },
}

/// Camada do layer-shell (ordem de empilhamento).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Layer {
    /// Papel de parede.
    Background,
    /// Abaixo das janelas (dock, painel inferior).
    Bottom,
    /// Acima das janelas (painel superior, overlays).
    Top,
    /// Acima de tudo (tela de bloqueio, notificações urgentes).
    Overlay,
}

/// Estado de uma superfície.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceState {
    /// Id único.
    pub id: u64,
    /// Papel.
    pub role: SurfaceRole,
    /// Application ID, se definido.
    pub app_id: Option<String>,
    /// Título, se definido.
    pub title: Option<String>,
    /// Mapeada (visível)?
    pub mapped: bool,
    /// Já apresentou um quadro alguma vez (um buffer foi
    /// anexado no `commit`)? Fase 18 (Ciclos 5/5c): o reparo
    /// de foco do `refresh_keyboard_focus` só pode disparar
    /// para uma janela X11 que JÁ apresentou um quadro e o
    /// perdeu (morte silenciosa, Ciclo 4) — nunca para uma
    /// janela cuja superfície ainda nem chegou ou nunca
    /// apresentou (o Firefox do Ciclo 5 levou ~17 s entre a
    /// criação da janela X11 e o primeiro buffer, e o reparo
    /// roubou o foco dela antes do primeiro quadro). Só o
    /// `mark_presented` (chamado no `commit` com buffer
    /// novo) marca isto — NUNCA o `map()`: o mapa com a
    /// geometria X11 (popup) ou o primeiro quadro transitório
    /// do Firefox não é apresentação. `mapped` volta a
    /// `false` no desmapa; este campo nunca volta.
    pub ever_presented: bool,
    /// Quando o último buffer foi anexado (o relógio da
    /// tolerância do reparo de foco). Ciclo 5c: o Firefox
    /// apresentou um quadro transitório às 05:52:05 e só
    /// voltou a apresentar às 05:54:14 (129 s de intervalo
    /// sob TCG) — sem tolerância, o reparo disparou aos 14 s
    /// (05:52:19) e roubou o foco antes do primeiro quadro
    /// estável. `None` até a primeira apresentação.
    pub last_presented_at: Option<std::time::Instant>,
    /// Largura em px físicos.
    pub width: u32,
    /// Altura em px físicos.
    pub height: u32,
    /// Posição (x, y) em px lógicos, na saída onde está mapeada.
    /// Fase 12: toplevels usam a geometria da janela do modelo,
    /// layer surfaces usam a âncora, popups usam a posição do
    /// positioner relativa ao pai — é o que o hit-test do
    /// ponteiro e o plano de renderização leem.
    pub x: i32,
    /// Posição Y (ver `x`).
    pub y: i32,
    /// Escala em 1/120 (120 = 1.0x).
    pub scale_120: u32,
    /// Saída onde está, se mapeada numa saída.
    pub output: Option<String>,
    /// Namespace layer-shell, só para superfícies layer-shell
    /// (ex.: "panel", "dock"). Fase 11.
    pub namespace: Option<String>,
}

/// Registro de superfícies do compositor.
#[derive(Debug, Default)]
pub struct SurfaceRegistry {
    surfaces: std::collections::BTreeMap<u64, SurfaceState>,
    next_id: u64,
}

impl SurfaceRegistry {
    /// Registro vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cria uma superfície e devolve o id. Começa desmapeada.
    pub fn create(&mut self, role: SurfaceRole, app_id: Option<String>) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.surfaces.insert(
            id,
            SurfaceState {
                id,
                role,
                app_id,
                title: None,
                mapped: false,
                ever_presented: false,
                last_presented_at: None,
                width: 0,
                height: 0,
                x: 0,
                y: 0,
                scale_120: 120,
                output: None,
                namespace: None,
            },
        );
        id
    }

    /// Define o namespace layer-shell de uma superfície. `false`
    /// se não existe. Fase 11: o servidor registra o namespace
    /// que o cliente passou no `get_layer_surface`.
    pub fn set_namespace(&mut self, id: u64, namespace: String) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.namespace = Some(namespace);
                true
            }
            None => false,
        }
    }

    /// Atualiza os bits de âncora de uma superfície layer-shell
    /// (o cliente define a âncora depois de criar a superfície,
    /// e ela chega no `commit`). `false` se não existe ou não é
    /// layer-shell. Fase 11.
    pub fn set_layer_anchor(&mut self, id: u64, anchor: u32) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => match &mut surface.role {
                SurfaceRole::LayerShell { anchor: a, .. } => {
                    *a = anchor;
                    true
                }
                _ => false,
            },
            None => false,
        }
    }

    /// Mapeia uma superfície numa saída com tamanho. `false` se não existe.
    /// NÃO marca apresentação: o mapa pode vir da geometria
    /// X11 sem buffer (popup) — só o `mark_presented`, no
    /// `commit` com buffer novo, marca a apresentação.
    pub fn map(&mut self, id: u64, width: u32, height: u32, output: &str) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.mapped = true;
                surface.width = width;
                surface.height = height;
                surface.output = Some(output.to_string());
                true
            }
            None => false,
        }
    }

    /// Marca que a superfície apresentou um quadro agora (um
    /// buffer foi anexado no `commit`): `ever_presented`
    /// fica verdadeiro para sempre e `last_presented_at`
    /// avança para agora. O `unmap` (buffer removido) NÃO
    /// limpa nenhum dos dois — é o histórico que o reparo
    /// de foco lê. `false` se não existe.
    pub fn mark_presented(&mut self, id: u64) -> bool {
        self.mark_presented_at(id, std::time::Instant::now())
    }

    /// Como o `mark_presented`, mas com o instante dado —
    /// os testes usam-no para simular uma apresentação
    /// antiga (a tolerância do reparo é medida em segundos).
    pub fn mark_presented_at(&mut self, id: u64, at: std::time::Instant) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.ever_presented = true;
                surface.last_presented_at = Some(at);
                true
            }
            None => false,
        }
    }

    /// Define a posição (x, y) de uma superfície, em px lógicos
    /// na saída onde está mapeada. `false` se não existe.
    /// Fase 12: o servidor a chama no `commit` (toplevels pela
    /// geometria da janela, layer pela âncora, popups pelo
    /// positioner relativo ao pai).
    pub fn set_position(&mut self, id: u64, x: i32, y: i32) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.x = x;
                surface.y = y;
                true
            }
            None => false,
        }
    }

    /// Desmapeia uma superfície (some da tela, mas continua existindo).
    /// `false` se não existe.
    pub fn unmap(&mut self, id: u64) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.mapped = false;
                surface.output = None;
                true
            }
            None => false,
        }
    }

    /// Define o título. `false` se não existe.
    pub fn set_title(&mut self, id: u64, title: String) -> bool {
        match self.surfaces.get_mut(&id) {
            Some(surface) => {
                surface.title = Some(title);
                true
            }
            None => false,
        }
    }

    /// Destrói uma superfície. `false` se não existia.
    pub fn destroy(&mut self, id: u64) -> bool {
        self.surfaces.remove(&id).is_some()
    }

    /// Superfície por id.
    pub fn get(&self, id: u64) -> Option<&SurfaceState> {
        self.surfaces.get(&id)
    }

    /// Todas as superfícies mapeadas, por id.
    pub fn mapped(&self) -> Vec<&SurfaceState> {
        self.surfaces.values().filter(|s| s.mapped).collect()
    }

    /// Superfícies layer-shell de uma camada, mapeadas, por id.
    pub fn layer_surfaces(&self, layer: Layer) -> Vec<&SurfaceState> {
        self.surfaces
            .values()
            .filter(|s| {
                s.mapped
                    && matches!(&s.role, SurfaceRole::LayerShell { layer: l, .. } if *l == layer)
            })
            .collect()
    }

    /// Quantas superfícies.
    pub fn len(&self) -> usize {
        self.surfaces.len()
    }

    /// Sem superfícies?
    pub fn is_empty(&self) -> bool {
        self.surfaces.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_map_unmap_destroy() {
        let mut registry = SurfaceRegistry::new();
        let panel = registry.create(
            SurfaceRole::LayerShell {
                layer: Layer::Top,
                anchor: 0b1011,
            },
            Some("polvo-shell".to_string()),
        );
        let win = registry.create(SurfaceRole::Toplevel, Some("foot".to_string()));
        assert!(registry.map(panel, 1920, 32, "HDMI-A-1"));
        assert!(registry.map(win, 800, 600, "HDMI-A-1"));
        assert_eq!(registry.mapped().len(), 2);
        assert_eq!(registry.layer_surfaces(Layer::Top).len(), 1);
        assert_eq!(registry.layer_surfaces(Layer::Bottom).len(), 0);
        assert!(registry.set_title(win, "Terminal".to_string()));
        assert_eq!(
            registry.get(win).unwrap().title.as_deref(),
            Some("Terminal")
        );
        assert!(registry.set_position(win, 10, 20));
        assert_eq!(
            (registry.get(win).unwrap().x, registry.get(win).unwrap().y),
            (10, 20)
        );
        assert!(!registry.set_position(999, 0, 0));
        assert!(registry.unmap(win));
        assert_eq!(registry.mapped().len(), 1);
        assert!(registry.destroy(panel));
        assert!(!registry.destroy(panel));
        assert!(!registry.map(999, 1, 1, "HDMI-A-1"));
    }

    #[test]
    fn layers_order_background_first() {
        assert!(Layer::Background < Layer::Bottom);
        assert!(Layer::Bottom < Layer::Top);
        assert!(Layer::Top < Layer::Overlay);
    }
}
