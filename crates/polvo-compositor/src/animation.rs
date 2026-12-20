//! Animações simples e baratas do compositor (ADR 0051).
//!
//! Abrir/fechar janela, minimizar/restaurar,
//! maximizar/restaurar/snap e troca de workspace com
//! deslize horizontal — tudo interpolado no plano de
//! render, sem tocar no modelo: a geometria, o foco e o
//! workspace do modelo mudam de imediato (a entrada nunca
//! espera a animação); só o desenho interpola entre o
//! quadro visual anterior e o final durante ~150–220 ms.
//!
//! Como desenha: o plano de render (`server::render_plan`)
//! calcula, por superfície, a posição visual, o alfa e a
//! escala do elemento (`WaylandSurfaceRenderElement` com
//! alfa + `RescaleRenderElement` do Smithay). O tracker de
//! dano interno do `DrmCompositor` já danifica elemento que
//! se move ou muda de alfa (geometria antiga e nova), então
//! o dano real continua sendo só a região afetada; o nosso
//! dano acumulado só decide SE há quadro — o tick marca a
//! região animada enquanto houver animação ativa. Sem
//! animação ativa, nenhum quadro é pedido por causa daqui
//! (o timer de 16 ms já existia para o shell/foco; ele não
//! apresenta nada sem dano).
//!
//! Custo (Ironlake, GLES 2.0): nenhum FBO/textura nova,
//! nenhum trabalho de CPU por pixel. Abrir/minimizar
//! desenha a janela com alfa < 1 por ~180 ms (sem o corte
//! de regiões opacas nessa área); a troca de workspace
//! desenha dois workspaces por ~220 ms (até ~2× os
//! fragmentos da saída, com alfa 1 e regiões opacas
//! ajudando). Desligado na config (`animations = false`):
//! nenhuma animação é criada e o plano é o de antes, sem
//! transform — comportamento imediato, custo zero.
//!
//! Fechar é o caso especial: quando o cliente destrói a
//! superfície, os estados dela são limpos pelo Smithay —
//! segurar a `wl_surface` morta para desenhar o conteúdo
//! não é seguro e não existe snapshot pronto neste
//! compositor. A versão segura é um "fantasma": a silhueta
//! do quadro (corpo na cor do tema + retângulos da barra
//! SSD capturados) encolhe e some em ~160 ms. O conteúdo
//! da janela não é preservado — limite honesto da ADR 0051.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::Kind;
use smithay::utils::Point;

use crate::decoration::titlebar_rects;
use crate::layout::Rect;
use crate::server::{PolvoRenderElement, RenderPlan, ServerState};
use crate::surface::{SurfaceRole, SurfaceState as ModelSurface};
use crate::window::Placement;

/// Duração da abertura (escala + alfa).
pub const OPEN_DURATION: Duration = Duration::from_millis(180);
/// Duração do fantasma de fecho.
pub const CLOSE_DURATION: Duration = Duration::from_millis(160);
/// Duração de maximizar/restaurar/snap (geometria).
pub const GEOMETRY_DURATION: Duration = Duration::from_millis(180);
/// Duração de minimizar/restaurar.
pub const MINIMIZE_DURATION: Duration = Duration::from_millis(180);
/// Duração do deslize de workspace.
pub const WORKSPACE_DURATION: Duration = Duration::from_millis(220);

/// Escala inicial da abertura (sobre o centro do quadro).
const OPEN_FROM_SCALE: f32 = 0.92;
/// Escala final do minimizar / inicial do restaurar.
const MINIMIZED_SCALE: f32 = 0.85;
/// Deslocamento para baixo ao minimizar, em px lógicos.
const MINIMIZE_DY: f32 = 32.0;
/// Escala final do fantasma de fecho.
const CLOSE_TO_SCALE: f32 = 0.94;
/// Cor do corpo do fantasma (fundo da barra focada do
/// tema — a silhueta lê como "a janela que estava aqui").
const GHOST_BODY_COLOR: [f32; 4] = [0.10, 0.14, 0.20, 1.0];

/// Retângulo em px lógicos com fração (o quadro visual
/// interpolado): `(x, y, largura, altura)`.
pub type RectF = (f32, f32, f32, f32);

/// O quadro visual de uma janela num instante: onde o
/// quadro externo é desenhado e com que alfa. O modelo
/// continua com a geometria final; isto é só desenho.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameVisual {
    /// Quadro externo visual, em px lógicos.
    pub rect: RectF,
    /// Alfa do conteúdo e da decoração (0–1).
    pub alpha: f32,
}

impl FrameVisual {
    /// Visual identidade de um quadro do modelo.
    pub fn of_frame(frame: Rect) -> Self {
        Self {
            rect: rect_f(frame),
            alpha: 1.0,
        }
    }

    /// É o desenho sem animação (quadro do modelo, alfa 1)?
    pub fn is_identity(&self, frame: Rect) -> bool {
        self.alpha == 1.0 && self.rect == rect_f(frame)
    }
}

/// Retângulo do modelo em fração.
pub fn rect_f(rect: Rect) -> RectF {
    (rect.0 as f32, rect.1 as f32, rect.2 as f32, rect.3 as f32)
}

/// Mapeia um retângulo do espaço do quadro do modelo para
/// o espaço do quadro visual (proporcional): é assim que
/// conteúdo, subsuperfícies, popups e a barra SSD seguem
/// a animação da janela dona.
pub fn map_rect(frame: Rect, visual: RectF, rect: RectF) -> RectF {
    let (fx, fy, fw, fh) = rect_f(frame);
    let sx = if fw > 0.0 { visual.2 / fw } else { 1.0 };
    let sy = if fh > 0.0 { visual.3 / fh } else { 1.0 };
    (
        visual.0 + (rect.0 - fx) * sx,
        visual.1 + (rect.1 - fy) * sy,
        rect.2 * sx,
        rect.3 * sy,
    )
}

/// Suavização das animações: rápido no início, pouso
/// macio (o `ease-out` do GNOME/Mutter em espírito).
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn progress(started: Instant, duration: Duration, now: Instant) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    (now.duration_since(started).as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_rect(a: RectF, b: RectF, t: f32) -> RectF {
    (
        lerp(a.0, b.0, t),
        lerp(a.1, b.1, t),
        lerp(a.2, b.2, t),
        lerp(a.3, b.3, t),
    )
}

/// Quadro encolhido em torno do centro por `scale`.
fn scaled_about_center(frame: Rect, scale: f32, dy: f32) -> RectF {
    let (x, y, w, h) = rect_f(frame);
    let (vw, vh) = (w * scale, h * scale);
    (x + (w - vw) / 2.0, y + (h - vh) / 2.0 + dy, vw, vh)
}

/// Para onde uma animação de janela vai. O alvo é calculado
/// do quadro do modelo a cada avaliação — se a geometria
/// mudar no meio (buffer novo, outro placement), a
/// animação pousa no quadro certo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowAnimTarget {
    /// O quadro do modelo, alfa 1 (abrir, restaurar,
    /// geometria de placement).
    Frame,
    /// Encolhido e transparente (minimizar).
    Minimized,
}

/// Animação de uma janela: interpola o quadro visual e o
/// alfa de um ponto de partida fotografado até o alvo.
/// Nova ação na mesma janela substitui a animação com
/// partida no visual corrente — sem salto.
#[derive(Debug, Clone, Copy)]
struct WindowAnim {
    from_rect: RectF,
    from_alpha: f32,
    target: WindowAnimTarget,
    started: Instant,
    duration: Duration,
}

impl WindowAnim {
    /// Visual no instante, ou `None` se já terminou.
    fn visual(&self, frame: Rect, now: Instant) -> Option<FrameVisual> {
        let p = progress(self.started, self.duration, now);
        if p >= 1.0 {
            return None;
        }
        let e = ease_out_cubic(p);
        let (to_rect, to_alpha) = match self.target {
            WindowAnimTarget::Frame => (rect_f(frame), 1.0),
            WindowAnimTarget::Minimized => (
                scaled_about_center(frame, MINIMIZED_SCALE, MINIMIZE_DY),
                0.0,
            ),
        };
        Some(FrameVisual {
            rect: lerp_rect(self.from_rect, to_rect, e),
            alpha: lerp(self.from_alpha, to_alpha, e),
        })
    }

    fn finished(&self, now: Instant) -> bool {
        progress(self.started, self.duration, now) >= 1.0
    }
}

/// Uma camada do deslize de workspace: o workspace e o
/// deslocamento horizontal (px lógicos) de onde para onde.
/// Trocar de novo no meio do deslize fotografa os
/// deslocamentos correntes como partida e recalcula os
/// destinos — voltar atrás continua de onde estava, ir
/// para um terceiro workspace desliza os três sem salto e
/// sem travar a entrada.
#[derive(Debug, Clone, Copy)]
struct WorkspaceLayer {
    workspace_id: u64,
    from_offset: f32,
    to_offset: f32,
}

/// Deslize de workspace em curso.
#[derive(Debug, Clone)]
struct WorkspaceAnim {
    layers: Vec<WorkspaceLayer>,
    started: Instant,
    duration: Duration,
}

impl WorkspaceAnim {
    fn offset_of(&self, workspace_id: u64, now: Instant) -> Option<f32> {
        let p = progress(self.started, self.duration, now);
        if p >= 1.0 {
            return None;
        }
        let e = ease_out_cubic(p);
        self.layers
            .iter()
            .find(|layer| layer.workspace_id == workspace_id)
            .map(|layer| lerp(layer.from_offset, layer.to_offset, e))
    }

    fn finished(&self, now: Instant) -> bool {
        progress(self.started, self.duration, now) >= 1.0
    }
}

/// Fantasma de uma janela fechada: silhueta do quadro
/// (corpo + barra SSD capturada) que encolhe e some. Os
/// buffers sólidos são criados uma vez, na captura, e
/// reusados a cada quadro — sem alocação por quadro.
pub struct Ghost {
    /// Janela que fechou (dedupe: `destroyed` e
    /// `toplevel_destroyed` podem chegar os dois).
    window_id: u64,
    /// Quadro externo no fecho (já com o visual corrente).
    frame: Rect,
    /// Alfa no fecho (fechar no meio da abertura parte do
    /// alfa corrente).
    from_alpha: f32,
    /// Retângulos capturados: buffer reusado, retângulo no
    /// espaço do quadro e cor.
    rects: Vec<(SolidColorBuffer, Rect, [f32; 4])>,
    started: Instant,
    duration: Duration,
}

impl Ghost {
    /// Visual do fantasma no instante, ou `None` se acabou.
    pub fn visual(&self, now: Instant) -> Option<FrameVisual> {
        let p = progress(self.started, self.duration, now);
        if p >= 1.0 {
            return None;
        }
        let e = ease_out_cubic(p);
        Some(FrameVisual {
            rect: lerp_rect(
                rect_f(self.frame),
                scaled_about_center(self.frame, CLOSE_TO_SCALE, 0.0),
                e,
            ),
            alpha: lerp(self.from_alpha, 0.0, e),
        })
    }

    fn finished(&self, now: Instant) -> bool {
        progress(self.started, self.duration, now) >= 1.0
    }
}

/// Um fantasma no plano de render: índice em
/// `Animations::ghosts` (para os buffers) + visual.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GhostItem {
    /// Índice do fantasma no estado de animações.
    pub index: usize,
    /// Quadro do modelo capturado no fecho.
    pub frame: Rect,
    /// Quadro visual interpolado.
    pub visual: FrameVisual,
}

/// Estado das animações do compositor. Desligado, nenhum
/// `start_*` cria nada e o plano de render nem consulta
/// transform — o comportamento é o imediato de antes.
/// O padrão é ligado, como o `animations = true` da
/// config; `set_config` é a fonte da verdade na sessão.
pub struct Animations {
    enabled: bool,
    windows: HashMap<u64, WindowAnim>,
    workspace: Option<WorkspaceAnim>,
    ghosts: Vec<Ghost>,
}

impl Default for Animations {
    fn default() -> Self {
        Self {
            enabled: true,
            windows: HashMap::new(),
            workspace: None,
            ghosts: Vec::new(),
        }
    }
}

impl Animations {
    /// Animações ligadas? (config `animations`).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Liga/desliga. Desligar cancela tudo na hora: o
    /// próximo quadro já é o estado final, sem resíduo.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.windows.clear();
            self.workspace = None;
            self.ghosts.clear();
        }
    }

    /// Há alguma animação ativa no instante?
    pub fn is_active(&self, now: Instant) -> bool {
        self.enabled
            && (self.windows.values().any(|a| !a.finished(now))
                || self.workspace.as_ref().is_some_and(|a| !a.finished(now))
                || self.ghosts.iter().any(|g| !g.finished(now)))
    }

    /// Remove as animações terminadas. Devolve `true` se
    /// ainda há alguma ativa (o chamador marca o dano da
    /// região animada só nesse caso).
    pub fn prune(&mut self, now: Instant) -> bool {
        self.windows.retain(|_, a| !a.finished(now));
        if self.workspace.as_ref().is_some_and(|a| a.finished(now)) {
            self.workspace = None;
        }
        self.ghosts.retain(|g| !g.finished(now));
        self.is_active(now)
    }

    /// Visual corrente da janela, se ela está animando.
    pub fn window_visual(&self, window_id: u64, frame: Rect, now: Instant) -> Option<FrameVisual> {
        if !self.enabled {
            return None;
        }
        self.windows.get(&window_id)?.visual(frame, now)
    }

    /// A janela está animando (qualquer tipo)?
    pub fn window_animating(&self, window_id: u64, now: Instant) -> bool {
        self.enabled
            && self
                .windows
                .get(&window_id)
                .is_some_and(|a| !a.finished(now))
    }

    /// Deslocamento do deslize para um workspace, se ele
    /// participa do deslize em curso.
    pub fn workspace_offset(&self, workspace_id: u64, now: Instant) -> Option<f32> {
        if !self.enabled {
            return None;
        }
        self.workspace.as_ref()?.offset_of(workspace_id, now)
    }

    /// Fantasmas vivos no instante, para o plano de render.
    pub fn ghost_items(&self, now: Instant) -> Vec<GhostItem> {
        if !self.enabled {
            return Vec::new();
        }
        self.ghosts
            .iter()
            .enumerate()
            .filter_map(|(index, ghost)| {
                ghost.visual(now).map(|visual| GhostItem {
                    index,
                    frame: ghost.frame,
                    visual,
                })
            })
            .collect()
    }

    /// Buffers de um fantasma (o `present_frames` desenha).
    pub fn ghost_rects_mut(
        &mut self,
        index: usize,
    ) -> Option<&mut [(SolidColorBuffer, Rect, [f32; 4])]> {
        self.ghosts.get_mut(index).map(|g| g.rects.as_mut_slice())
    }

    /// Cancela a animação de uma janela (grab de mover/
    /// redimensionar, fecho, tela cheia): o desenho volta
    /// ao quadro do modelo no próximo quadro.
    pub fn cancel_window(&mut self, window_id: u64) {
        self.windows.remove(&window_id);
    }

    /// Abertura: nasce encolhida e transparente, pousa no
    /// quadro. Só no primeiro buffer da janela (quem chama
    /// decide — remapa não reanima).
    pub fn start_open(&mut self, window_id: u64, frame: Rect, now: Instant) {
        if !self.enabled || frame.2 <= 0 || frame.3 <= 0 {
            return;
        }
        self.windows.insert(
            window_id,
            WindowAnim {
                from_rect: scaled_about_center(frame, OPEN_FROM_SCALE, 0.0),
                from_alpha: 0.0,
                target: WindowAnimTarget::Frame,
                started: now,
                duration: OPEN_DURATION,
            },
        );
    }

    /// Minimizar: do visual corrente para encolhido e
    /// transparente. O modelo já está minimizado; o plano
    /// mantém a janela desenhável enquanto anima.
    pub fn start_minimize(&mut self, window_id: u64, frame: Rect, now: Instant) {
        if !self.enabled || frame.2 <= 0 || frame.3 <= 0 {
            return;
        }
        let from = self
            .window_visual(window_id, frame, now)
            .unwrap_or_else(|| FrameVisual::of_frame(frame));
        self.windows.insert(
            window_id,
            WindowAnim {
                from_rect: from.rect,
                from_alpha: from.alpha,
                target: WindowAnimTarget::Minimized,
                started: now,
                duration: MINIMIZE_DURATION,
            },
        );
    }

    /// Restaurar: do visual corrente (ou do estado
    /// minimizado, se não havia animação) para o quadro.
    /// Se já está restaurando, mantém a animação em curso
    /// (o tick e o caminho explícito podem pedir os dois).
    pub fn start_restore(&mut self, window_id: u64, frame: Rect, now: Instant) {
        if !self.enabled || frame.2 <= 0 || frame.3 <= 0 {
            return;
        }
        if self
            .windows
            .get(&window_id)
            .is_some_and(|a| a.target == WindowAnimTarget::Frame && !a.finished(now))
        {
            return;
        }
        let from = self
            .window_visual(window_id, frame, now)
            .unwrap_or(FrameVisual {
                rect: scaled_about_center(frame, MINIMIZED_SCALE, MINIMIZE_DY),
                alpha: 0.0,
            });
        self.windows.insert(
            window_id,
            WindowAnim {
                from_rect: from.rect,
                from_alpha: from.alpha,
                target: WindowAnimTarget::Frame,
                started: now,
                duration: MINIMIZE_DURATION,
            },
        );
    }

    /// Geometria de placement (maximizar/restaurar/snap):
    /// do quadro visual corrente para o quadro final do
    /// modelo. O cliente já recebeu o `configure` do
    /// tamanho final; o conteúdo é escalado no desenho até
    /// pousar (o buffer novo chega durante a animação).
    pub fn start_geometry(&mut self, window_id: u64, from: FrameVisual, now: Instant) {
        if !self.enabled {
            return;
        }
        self.windows.insert(
            window_id,
            WindowAnim {
                from_rect: from.rect,
                from_alpha: from.alpha,
                target: WindowAnimTarget::Frame,
                started: now,
                duration: GEOMETRY_DURATION,
            },
        );
    }

    /// Deslize de workspace: `from` sai para o lado oposto
    /// à direção, `to` entra do lado da direção. No meio
    /// de um deslize, as camadas correntes são fotografadas
    /// e redirecionadas (ver `WorkspaceLayer`).
    /// `indices` é o índice 1-based de cada workspace da
    /// saída (para decidir o lado de cada camada).
    pub fn start_workspace(
        &mut self,
        from: u64,
        to: u64,
        direction: i32,
        width: i32,
        indices: &[(u64, i32)],
        now: Instant,
    ) {
        if !self.enabled || from == to || width <= 0 || direction == 0 {
            return;
        }
        let width = width as f32;
        let direction = direction.signum() as f32;
        let index_of = |id: u64| indices.iter().find(|(ws, _)| *ws == id).map(|(_, i)| *i);
        let to_index = index_of(to);
        // Destino de uma camada: 0 no workspace alvo,
        // fora da tela no lado do índice dela.
        let end_offset = |id: u64| -> f32 {
            match (index_of(id), to_index) {
                (Some(i), Some(t)) if i != t => (i - t).signum() as f32 * width,
                _ => 0.0,
            }
        };
        let mut layers: Vec<WorkspaceLayer> = Vec::new();
        if let Some(current) = &self.workspace {
            if !current.finished(now) {
                for layer in &current.layers {
                    if let Some(offset) = current.offset_of(layer.workspace_id, now) {
                        layers.push(WorkspaceLayer {
                            workspace_id: layer.workspace_id,
                            from_offset: offset,
                            to_offset: end_offset(layer.workspace_id),
                        });
                    }
                }
            }
        }
        if layers.is_empty() {
            layers.push(WorkspaceLayer {
                workspace_id: from,
                from_offset: 0.0,
                to_offset: -direction * width,
            });
        }
        if !layers.iter().any(|l| l.workspace_id == to) {
            layers.push(WorkspaceLayer {
                workspace_id: to,
                from_offset: direction * width,
                to_offset: 0.0,
            });
        }
        // Camadas já fora da tela e indo para fora não
        // desenham nada: fora da lista (o plano também
        // corta o que está totalmente fora da saída).
        layers.retain(|l| l.from_offset.abs() < width || l.to_offset.abs() < width);
        self.workspace = Some(WorkspaceAnim {
            layers,
            started: now,
            duration: WORKSPACE_DURATION,
        });
    }

    /// Registra o fantasma de uma janela que fechou.
    /// `decoration` são os retângulos da barra SSD
    /// capturados (vazio sem SSD). Um fantasma por janela.
    pub fn add_ghost(
        &mut self,
        window_id: u64,
        frame: Rect,
        from_alpha: f32,
        decoration: &[(Rect, [f32; 4])],
        now: Instant,
    ) {
        if !self.enabled || frame.2 <= 0 || frame.3 <= 0 {
            return;
        }
        if self.ghosts.iter().any(|g| g.window_id == window_id) {
            return;
        }
        let mut rects = Vec::with_capacity(decoration.len() + 1);
        rects.push((
            SolidColorBuffer::new((frame.2, frame.3), GHOST_BODY_COLOR),
            frame,
            GHOST_BODY_COLOR,
        ));
        for (rect, color) in decoration {
            rects.push((
                SolidColorBuffer::new((rect.2.max(0), rect.3.max(0)), *color),
                *rect,
                *color,
            ));
        }
        self.ghosts.push(Ghost {
            window_id,
            frame,
            from_alpha,
            rects,
            started: now,
            duration: CLOSE_DURATION,
        });
    }

    /// Retângulos de dano (px lógicos) das animações
    /// ativas, dados os quadros do modelo das janelas
    /// animando: união do visual com o quadro, por janela,
    /// mais os fantasmas. O deslize de workspace danifica
    /// a saída inteira (quem chama sabe a largura) — aqui
    /// ele só é sinalizado pelo retorno.
    pub fn damage_rects(&self, frames: &[(u64, Rect)], now: Instant) -> (Vec<Rect>, bool) {
        let mut rects = Vec::new();
        if !self.enabled {
            return (rects, false);
        }
        for (window_id, frame) in frames {
            if let Some(visual) = self.window_visual(*window_id, *frame, now) {
                rects.push(union_rect(rect_f(*frame), visual.rect));
            }
        }
        for ghost in &self.ghosts {
            if let Some(visual) = ghost.visual(now) {
                rects.push(union_rect(rect_f(ghost.frame), visual.rect));
            }
        }
        let sliding = self.workspace.as_ref().is_some_and(|a| !a.finished(now));
        (rects, sliding)
    }
}

/// União de dois retângulos em fração, arredondada para
/// fora (dano cobre os dois).
fn union_rect(a: RectF, b: RectF) -> Rect {
    let x = a.0.min(b.0).floor() as i32;
    let y = a.1.min(b.1).floor() as i32;
    let right = (a.0 + a.2).max(b.0 + b.2).ceil() as i32;
    let bottom = (a.1 + a.3).max(b.1 + b.3).ceil() as i32;
    (x, y, (right - x).max(0), (bottom - y).max(0))
}

impl ServerState {
    /// Animações ligadas? (config `animations`).
    pub fn animations_enabled(&self) -> bool {
        self.animations.enabled()
    }

    /// Liga/desliga as animações (config). Desligar cancela
    /// as em curso e danifica a saída para o próximo quadro
    /// ser já o estado final.
    pub fn set_animations_enabled(&mut self, enabled: bool) {
        let was_active = self.animations.is_active(Instant::now());
        self.animations.set_enabled(enabled);
        if was_active && !enabled {
            if let Some(output) = self.primary_output_name() {
                let size = self.output_size_for_window(0);
                self.damage_output(&output, (0, 0, size.0, size.1));
            }
        }
        log::info!(
            "animações: {}",
            if enabled { "ligadas" } else { "desligadas" }
        );
    }

    /// Tick das animações (timer de 16 ms, via
    /// `sync_focus`/`present_frames`, e logo após troca de
    /// workspace): consome os registos do modelo (troca de
    /// workspace, janela desminimizada por foco), poda as
    /// terminadas e marca o dano da região animada. Sem
    /// animação ativa, não marca dano nenhum — nenhum
    /// quadro é apresentado por causa das animações.
    pub fn tick_animations(&mut self) {
        self.tick_animations_at(Instant::now());
    }

    /// `tick_animations` com relógio injetado (testes).
    pub fn tick_animations_at(&mut self, now: Instant) {
        // Troca de workspace registada pelo modelo (atalho,
        // IPC do shell, ativação, mover seguindo — todos
        // passam por `activate_workspace`).
        let switch = self.compositor.borrow_mut().take_workspace_switch();
        if let Some(switch) = switch {
            if self.animations.enabled() {
                let (indices, width) = {
                    let borrowed = self.compositor.borrow();
                    let indices: Vec<(u64, i32)> = borrowed
                        .workspaces()
                        .on_output(&switch.output)
                        .iter()
                        .filter_map(|ws| {
                            borrowed
                                .workspaces()
                                .index_on_output(ws.id)
                                .map(|i| (ws.id, i as i32))
                        })
                        .collect();
                    let width = borrowed
                        .outputs()
                        .get(&switch.output)
                        .map(|o| o.logical_size().0 as i32)
                        .unwrap_or(0);
                    (indices, width)
                };
                let direction = (switch.to_index as i32 - switch.from_index as i32).signum();
                self.animations.start_workspace(
                    switch.from_id,
                    switch.to_id,
                    direction,
                    width,
                    &indices,
                    now,
                );
            }
        }
        // Janela desminimizada por foco (clique no overview/
        // dock via IPC, Alt+Tab): restaura animando, se o
        // caminho explícito já não começou.
        let unminimized = self.compositor.borrow_mut().take_unminimized_window();
        if let Some(window_id) = unminimized {
            if self.animations.enabled() && self.window_visible(window_id) {
                if let Some(frame) = self.window_frame(window_id) {
                    self.animations.start_restore(window_id, frame, now);
                }
            }
        }
        if !self.animations.prune(now) {
            return;
        }
        // Dano só da região animada: quadros das janelas
        // animando + fantasmas; deslize danifica a saída.
        let frames: Vec<(u64, Rect)> = self
            .compositor
            .borrow()
            .windows()
            .all()
            .iter()
            .map(|w| (w.id, w.geometry))
            .collect();
        let (rects, sliding) = self.animations.damage_rects(&frames, now);
        if let Some(output) = self.primary_output_name() {
            if sliding {
                let size = self.output_size_for_window(0);
                self.damage_output(&output, (0, 0, size.0, size.1));
            } else {
                for rect in rects {
                    self.damage_output(&output, rect);
                }
            }
        }
    }

    /// Quadro externo da janela no modelo, se existe.
    pub(crate) fn window_frame(&self, window_id: u64) -> Option<Rect> {
        self.compositor
            .borrow()
            .windows()
            .get(window_id)
            .map(|w| w.geometry)
    }

    /// Visual corrente da janela (animação de janela +
    /// deslize do workspace dela), ou o quadro do modelo
    /// com alfa 1 sem animação. É o que o plano de render
    /// aplica a conteúdo, subsuperfícies, popups e barra.
    pub(crate) fn window_visual_at(&self, window_id: u64, now: Instant) -> Option<FrameVisual> {
        let (frame, workspace_id) = {
            let borrowed = self.compositor.borrow();
            let window = borrowed.windows().get(window_id)?;
            (window.geometry, window.workspace_id)
        };
        let mut visual = self
            .animations
            .window_visual(window_id, frame, now)
            .unwrap_or_else(|| FrameVisual::of_frame(frame));
        if let Some(offset) = self.animations.workspace_offset(workspace_id, now) {
            visual.rect.0 += offset;
        }
        Some(visual)
    }

    /// Captura o fantasma de fecho de uma janela visível
    /// (antes de ela sair do modelo): silhueta do quadro
    /// visual corrente + barra SSD, se houver. Sem
    /// animação, minimizada ou fora do workspace ativo,
    /// não captura nada — fechar fora de vista não anima.
    pub(crate) fn capture_close_ghost(&mut self, window_id: u64) {
        if !self.animations.enabled() {
            return;
        }
        let now = Instant::now();
        let Some(window) = self.compositor.borrow().windows().get(window_id).cloned() else {
            return;
        };
        if window.minimized && !self.animations.window_animating(window_id, now) {
            // Minimizada e parada: nada na tela para
            // desvanecer. Fechar no meio do minimizar ainda
            // captura o fantasma do visual corrente.
            return;
        }
        // Visível de verdade ou saindo no deslize: nos dois
        // casos há algo na tela para desvanecer.
        let sliding_out = self
            .animations
            .workspace_offset(window.workspace_id, now)
            .is_some();
        if !self.window_visible(window_id) && !sliding_out {
            return;
        }
        let Some(visual) = self.window_visual_at(window_id, now) else {
            return;
        };
        let frame = (
            visual.rect.0.round() as i32,
            visual.rect.1.round() as i32,
            visual.rect.2.round() as i32,
            visual.rect.3.round() as i32,
        );
        let decoration = if self.titlebar_height(window_id) > 0 {
            titlebar_rects(
                frame,
                window.focused,
                window.placement == Placement::Maximized,
            )
            .to_vec()
        } else {
            Vec::new()
        };
        self.animations
            .add_ghost(window_id, frame, visual.alpha, &decoration, now);
        self.animations.cancel_window(window_id);
        if let Some(output) = self.primary_output_name() {
            self.damage_output(&output, frame);
        }
    }

    /// Janela dona de um registro de superfície: o toplevel
    /// no topo da cadeia de pais (popup/subsurface seguem a
    /// janela dona na animação) ou, para popup X11 sem pai
    /// no modelo, a janela X11 dele. Layer-shell: nenhuma.
    pub(crate) fn owner_window_id(&self, record: &ModelSurface) -> Option<u64> {
        self.owner_window_id_depth(record, 0)
    }

    fn owner_window_id_depth(&self, record: &ModelSurface, depth: usize) -> Option<u64> {
        if depth > 16 {
            return None;
        }
        match &record.role {
            SurfaceRole::Toplevel => {
                let surface = self.wl_surface_for(record.id)?;
                self.window_ids.get(&surface).copied()
            }
            SurfaceRole::Popup { parent } | SurfaceRole::Subsurface { parent } => {
                if *parent == 0 {
                    let surface = self.wl_surface_for(record.id)?;
                    let x11_window = self
                        .x11_popup_surfaces
                        .iter()
                        .find(|(_, s)| **s == surface)
                        .map(|(w, _)| *w)?;
                    return self.x11_windows.get(&x11_window).copied();
                }
                // Sobe um nível: o registro do pai.
                let parent_record = {
                    let borrowed = self.compositor.borrow();
                    borrowed.surfaces().get(*parent).cloned()
                }?;
                self.owner_window_id_depth(&parent_record, depth + 1)
            }
            SurfaceRole::LayerShell { .. } => None,
        }
    }

    /// A janela desenha neste instante? Visível de verdade
    /// (workspace ativo, não minimizada) ou animando
    /// (minimizar/restaurar/abrir/geometria) ou no deslize
    /// do workspace dela (saindo ou entrando).
    fn window_renderable_at(&self, window_id: u64, now: Instant) -> bool {
        if self.window_visible(window_id) {
            return true;
        }
        if !self.animations.enabled() {
            return false;
        }
        if self.animations.window_animating(window_id, now) {
            return true;
        }
        let borrowed = self.compositor.borrow();
        match borrowed.windows().get(window_id) {
            Some(window) => {
                !window.minimized
                    && self
                        .animations
                        .workspace_offset(window.workspace_id, now)
                        .is_some()
            }
            None => false,
        }
    }

    /// A superfície desenha neste instante? Layer-shell
    /// sempre; toplevel/popup/subsurface seguem a janela
    /// dona (ver `window_renderable_at`).
    pub(crate) fn surface_renderable_at(&self, surface_id: u64, now: Instant) -> bool {
        let record = self.compositor.borrow().surfaces().get(surface_id).cloned();
        match record {
            Some(record) => match self.owner_window_id(&record) {
                Some(window_id) => self.window_renderable_at(window_id, now),
                None => true,
            },
            None => true,
        }
    }

    /// Elementos dos fantasmas de fecho do plano (silhueta
    /// com a barra capturada, buffers reusados), na frente
    /// das janelas e atrás do cursor.
    pub(crate) fn push_ghost_elements(
        &mut self,
        plan: &RenderPlan,
        scale: f64,
        elements: &mut Vec<PolvoRenderElement>,
    ) {
        for ghost in &plan.ghosts {
            let Some(rects) = self.animations.ghost_rects_mut(ghost.index) else {
                continue;
            };
            // Frente→fundo dentro do fantasma: barra e
            // glifos primeiro, corpo por último.
            for (buffer, rect, color) in rects.iter_mut().rev() {
                let mapped = map_rect(
                    ghost.frame,
                    ghost.visual.rect,
                    (rect.0 as f32, rect.1 as f32, rect.2 as f32, rect.3 as f32),
                );
                buffer.update(
                    (
                        mapped.2.round().max(0.0) as i32,
                        mapped.3.round().max(0.0) as i32,
                    ),
                    *color,
                );
                let location = Point::from((
                    (mapped.0 as f64 * scale).round() as i32,
                    (mapped.1 as f64 * scale).round() as i32,
                ));
                elements.push(PolvoRenderElement::Solid(
                    SolidColorRenderElement::from_buffer(
                        buffer,
                        location,
                        scale,
                        ghost.visual.alpha,
                        Kind::Unspecified,
                    ),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Rect {
        (360, 207, 800, 600)
    }

    fn enabled() -> Animations {
        let mut animations = Animations::default();
        animations.set_enabled(true);
        animations
    }

    #[test]
    fn ease_out_cubic_endpoints_and_monotonic() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5, "ease-out adianta o meio");
        let mut last = 0.0;
        for i in 1..=10 {
            let value = ease_out_cubic(i as f32 / 10.0);
            assert!(value > last, "não monotônica em {i}");
            last = value;
        }
        // Fora do intervalo, prende nas pontas.
        assert_eq!(ease_out_cubic(-1.0), 0.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
    }

    #[test]
    fn open_interpolates_scale_and_alpha_start_middle_end() {
        let mut animations = enabled();
        let t0 = Instant::now();
        animations.start_open(1, frame(), t0);
        // Início: encolhida sobre o centro, transparente.
        let start = animations.window_visual(1, frame(), t0).unwrap();
        assert_eq!(start.alpha, 0.0);
        assert!((start.rect.2 - 800.0 * OPEN_FROM_SCALE).abs() < 0.01);
        let center = |r: RectF| (r.0 + r.2 / 2.0, r.1 + r.3 / 2.0);
        assert_eq!(center(start.rect), center(rect_f(frame())));
        // Meio: entre o início e o quadro, alfa no caminho.
        let middle = animations
            .window_visual(1, frame(), t0 + OPEN_DURATION / 2)
            .unwrap();
        assert!(middle.rect.2 > start.rect.2 && middle.rect.2 < 800.0);
        assert!(middle.alpha > 0.5 && middle.alpha < 1.0);
        // Fim: terminada, sem visual (o plano usa o modelo).
        assert!(animations
            .window_visual(1, frame(), t0 + OPEN_DURATION)
            .is_none());
        assert!(!animations.is_active(t0 + OPEN_DURATION));
        assert!(!animations.prune(t0 + OPEN_DURATION));
    }

    #[test]
    fn geometry_interpolates_and_retargets_without_jump() {
        let mut animations = enabled();
        let t0 = Instant::now();
        let maximized = (0, 32, 1920, 1048);
        // Maximizar: do quadro flutuante para o maximizado.
        animations.start_geometry(1, FrameVisual::of_frame(frame()), t0);
        let middle = animations
            .window_visual(1, maximized, t0 + GEOMETRY_DURATION / 2)
            .unwrap();
        assert!(middle.rect.2 > 800.0 && middle.rect.2 < 1920.0);
        assert_eq!(middle.alpha, 1.0);
        // Restaurar no meio: a partida é o visual corrente,
        // sem salto, e pousa no quadro flutuante.
        let t1 = t0 + GEOMETRY_DURATION / 2;
        animations.start_geometry(1, middle, t1);
        let restarted = animations.window_visual(1, frame(), t1).unwrap();
        assert_eq!(restarted.rect, middle.rect);
        assert!(animations
            .window_visual(1, frame(), t1 + GEOMETRY_DURATION)
            .is_none());
    }

    #[test]
    fn minimize_and_restore_reverse_from_current_visual() {
        let mut animations = enabled();
        let t0 = Instant::now();
        animations.start_minimize(1, frame(), t0);
        let middle = animations
            .window_visual(1, frame(), t0 + MINIMIZE_DURATION / 2)
            .unwrap();
        assert!(middle.alpha > 0.0 && middle.alpha < 1.0);
        assert!(middle.rect.2 < 800.0);
        // Restaurar no meio do minimizar: continua do visual
        // corrente e volta ao quadro com alfa 1.
        let t1 = t0 + MINIMIZE_DURATION / 2;
        animations.start_restore(1, frame(), t1);
        let restarted = animations.window_visual(1, frame(), t1).unwrap();
        assert_eq!(restarted, middle);
        let near_end = animations
            .window_visual(1, frame(), t1 + MINIMIZE_DURATION * 3 / 4)
            .unwrap();
        assert!(near_end.alpha > middle.alpha);
        assert!(animations
            .window_visual(1, frame(), t1 + MINIMIZE_DURATION)
            .is_none());
        // Minimizar até o fim: visual some (janela escondida).
        animations.start_minimize(1, frame(), t0);
        assert!(animations
            .window_visual(1, frame(), t0 + MINIMIZE_DURATION)
            .is_none());
    }

    #[test]
    fn workspace_slide_offsets_and_mid_switch_reversal() {
        let mut animations = enabled();
        let t0 = Instant::now();
        let indices = [(1, 1), (2, 2), (3, 3)];
        // 1 -> 2 (para a direita): 2 entra da direita.
        animations.start_workspace(1, 2, 1, 1920, &indices, t0);
        assert_eq!(animations.workspace_offset(1, t0), Some(0.0));
        assert_eq!(animations.workspace_offset(2, t0), Some(1920.0));
        let middle_at = t0 + WORKSPACE_DURATION / 2;
        let out_middle = animations.workspace_offset(1, middle_at).unwrap();
        let in_middle = animations.workspace_offset(2, middle_at).unwrap();
        assert!(out_middle < 0.0 && out_middle > -1920.0);
        assert!(in_middle > 0.0 && in_middle < 1920.0);
        // Os dois lados andam juntos: distância constante.
        assert!((in_middle - out_middle - 1920.0).abs() < 0.01);
        // Voltar no meio (2 -> 1): continua das posições
        // correntes, sem salto, e pousa no 1.
        animations.start_workspace(2, 1, -1, 1920, &indices, middle_at);
        assert_eq!(animations.workspace_offset(1, middle_at), Some(out_middle));
        assert_eq!(animations.workspace_offset(2, middle_at), Some(in_middle));
        let end = middle_at + WORKSPACE_DURATION;
        assert!(animations.workspace_offset(1, end).is_none());
        assert!(!animations.is_active(end));
    }

    #[test]
    fn workspace_slide_to_third_workspace_keeps_layers() {
        let mut animations = enabled();
        let t0 = Instant::now();
        let indices = [(1, 1), (2, 2), (3, 3)];
        animations.start_workspace(1, 2, 1, 1920, &indices, t0);
        let middle_at = t0 + WORKSPACE_DURATION / 2;
        let before_1 = animations.workspace_offset(1, middle_at).unwrap();
        let before_2 = animations.workspace_offset(2, middle_at).unwrap();
        // Seguir para o 3 no meio: 1 e 2 continuam de onde
        // estavam, 3 entra da direita.
        animations.start_workspace(2, 3, 1, 1920, &indices, middle_at);
        assert_eq!(animations.workspace_offset(1, middle_at), Some(before_1));
        assert_eq!(animations.workspace_offset(2, middle_at), Some(before_2));
        assert_eq!(animations.workspace_offset(3, middle_at), Some(1920.0));
        assert!(animations
            .workspace_offset(3, middle_at + WORKSPACE_DURATION)
            .is_none());
    }

    #[test]
    fn disabled_animations_create_nothing_and_cancel_all() {
        let t0 = Instant::now();
        // Desligado desde o início: nenhum start cria nada.
        let mut animations = Animations::default();
        animations.set_enabled(false);
        animations.start_open(1, frame(), t0);
        animations.start_minimize(1, frame(), t0);
        animations.start_workspace(1, 2, 1, 1920, &[(1, 1), (2, 2)], t0);
        animations.add_ghost(1, frame(), 1.0, &[], t0);
        assert!(!animations.is_active(t0));
        assert!(animations.window_visual(1, frame(), t0).is_none());
        assert!(animations.workspace_offset(2, t0).is_none());
        assert!(animations.ghost_items(t0).is_empty());
        // Desligar no meio cancela tudo na hora.
        let mut animations = enabled();
        animations.start_open(1, frame(), t0);
        animations.start_workspace(1, 2, 1, 1920, &[(1, 1), (2, 2)], t0);
        animations.add_ghost(2, frame(), 1.0, &[], t0);
        assert!(animations.is_active(t0));
        animations.set_enabled(false);
        assert!(!animations.is_active(t0));
        assert!(animations.window_visual(1, frame(), t0).is_none());
        assert!(animations.ghost_items(t0).is_empty());
    }

    #[test]
    fn ghost_fades_shrinks_and_prunes() {
        let mut animations = enabled();
        let t0 = Instant::now();
        animations.add_ghost(7, frame(), 1.0, &[], t0);
        // Um fantasma por janela (destroyed + toplevel).
        animations.add_ghost(7, frame(), 1.0, &[], t0);
        let items = animations.ghost_items(t0);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].visual.alpha, 1.0);
        assert_eq!(items[0].visual.rect, rect_f(frame()));
        let middle = animations.ghost_items(t0 + CLOSE_DURATION / 2);
        assert_eq!(middle.len(), 1);
        assert!(middle[0].visual.alpha > 0.0 && middle[0].visual.alpha < 1.0);
        assert!(middle[0].visual.rect.2 < 800.0);
        assert!(animations.ghost_items(t0 + CLOSE_DURATION).is_empty());
        assert!(!animations.prune(t0 + CLOSE_DURATION));
    }

    #[test]
    fn map_rect_scales_content_with_frame() {
        // Conteúdo abaixo da barra de 32 px segue o quadro.
        let visual = scaled_about_center(frame(), 0.5, 0.0);
        let content = map_rect(frame(), visual, (360.0, 239.0, 800.0, 568.0));
        assert_eq!(content.2, 400.0);
        assert_eq!(content.3, 284.0);
        assert_eq!(content.0, visual.0);
        assert_eq!(content.1, visual.1 + 16.0);
    }
}
