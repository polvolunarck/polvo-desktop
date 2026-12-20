//! Layout flutuante estilo GNOME — geometria pura, sem Smithay.
//!
//! A janela nova abre flutuante, centralizada na área útil
//! (saída menos o painel superior), com tamanho sensato — não
//! mais tela cheia. Arrastar até a borda esquerda/direita
//! encaixa em meia tela (snap), até o topo maximiza; os
//! atalhos Super+setas fazem o mesmo pelo teclado. Maximizar,
//! snap e tela cheia guardam a geometria flutuante anterior
//! (`restore_geometry` no modelo) para o restaurar voltar
//! exatamente onde estava, como no GNOME/Mutter.
//!
//! Tudo aqui é função pura sobre retângulos `(x, y, w, h)` em
//! px lógicos — o mesmo formato de
//! `CompositorWindow::geometry` — para ser testável sem GPU,
//! sem cliente e sem servidor. Quem aplica a geometria
//! (configure xdg, posição da superfície, dano) é
//! `window_ops.rs`; o grab do ponteiro é `grab.rs`.

use crate::window::Placement;

/// Retângulo `(x, y, largura, altura)` em px lógicos.
pub type Rect = (i32, i32, i32, i32);

/// Zona de snap ao arrastar até a borda da saída.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapZone {
    /// Borda esquerda: meia tela esquerda.
    Left,
    /// Borda direita: meia tela direita.
    Right,
    /// Borda superior: maximiza.
    Top,
}

impl SnapZone {
    /// O placement correspondente à zona.
    pub fn placement(self) -> Placement {
        match self {
            SnapZone::Left => Placement::SnappedLeft,
            SnapZone::Right => Placement::SnappedRight,
            SnapZone::Top => Placement::Maximized,
        }
    }
}

/// Bordas de um redimensionamento interativo (quais lados se
/// movem com o ponteiro). Conversões dos enums do xdg-shell e
/// do X11 ficam em `grab.rs`/`x11_grab.rs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Edges {
    /// Lado superior se move.
    pub top: bool,
    /// Lado inferior se move.
    pub bottom: bool,
    /// Lado esquerdo se move.
    pub left: bool,
    /// Lado direito se move.
    pub right: bool,
}

impl Edges {
    /// Nenhuma borda (não é redimensionamento).
    pub fn is_empty(self) -> bool {
        !self.top && !self.bottom && !self.left && !self.right
    }
}

/// Tamanho mínimo padrão de uma janela flutuante ao
/// redimensionar, quando o cliente não declara mínimo
/// próprio. Só contra janela inutilizável (o cliente pode
/// declarar mínimo maior via `set_min_size` — esse vence).
pub const MIN_WINDOW_SIZE: (i32, i32) = (200, 120);

/// Distância da borda da saída (px) em que o ponteiro conta
/// como "na borda" para o snap ao soltar o arrasto. O
/// ponteiro é preso aos limites da saída, então a borda é
/// alcançável de verdade; 2 px tolera o arredondamento.
const SNAP_EDGE_PX: f64 = 2.0;

/// Área útil de uma saída: a saída inteira menos o painel
/// superior (`panel_height` da config). Maximizar e snap
/// ocupam a área útil — a janela nunca fica embaixo do
/// painel. Painel maior que a saída é preso à altura dela.
pub fn work_area(output_size: (i32, i32), panel_height: i32) -> Rect {
    let (w, h) = (output_size.0.max(0), output_size.1.max(0));
    let panel = panel_height.clamp(0, h);
    (0, panel, w, h - panel)
}

/// Geometria inicial de uma janela flutuante nova: cerca de
/// 2/3 da área útil, com teto (1200×800 — janela maior que
/// isso em monitor grande é desperdício, o GNOME também não
/// abre ocupando tudo), centralizada, com cascata de 24 px
/// por janela já aberta no workspace para a nova não nascer
/// exatamente em cima da anterior. Nunca sai da área útil.
pub fn initial_geometry(work: Rect, cascade: usize) -> Rect {
    let (wx, wy, ww, wh) = work;
    if ww <= 0 || wh <= 0 {
        return (0, 0, 0, 0);
    }
    let w = (ww * 2 / 3).clamp(320.min(ww), 1200).min(ww);
    let h = (wh * 2 / 3).clamp(240.min(wh), 800).min(wh);
    let offset = (cascade % 8) as i32 * 24;
    let x = (wx + (ww - w) / 2 + offset).min(wx + ww - w).max(wx);
    let y = (wy + (wh - h) / 2 + offset).min(wy + wh - h).max(wy);
    (x, y, w, h)
}

/// Geometria de um placement fixo (snap/maximizado/tela
/// cheia). `None` para flutuante: a geometria é a que a
/// janela já tem (ou a guardada para restaurar).
pub fn placement_geometry(
    placement: Placement,
    work: Rect,
    output_size: (i32, i32),
) -> Option<Rect> {
    let (wx, wy, ww, wh) = work;
    match placement {
        Placement::Floating => None,
        Placement::SnappedLeft => Some((wx, wy, ww / 2, wh)),
        // A metade direita fica com o px ímpar, se houver:
        // esquerda + direita somam a largura exata.
        Placement::SnappedRight => Some((wx + ww / 2, wy, ww - ww / 2, wh)),
        Placement::Maximized => Some(work),
        Placement::Fullscreen => Some((0, 0, output_size.0.max(0), output_size.1.max(0))),
    }
}

/// Zona de snap para a posição do ponteiro ao soltar um
/// arrasto de mover, ou `None` longe das bordas. O topo
/// vence os cantos (arrastar para o canto superior maximiza,
/// como no GNOME).
pub fn snap_zone(pointer: (f64, f64), output_size: (i32, i32)) -> Option<SnapZone> {
    let (x, y) = pointer;
    let (w, _h) = output_size;
    if y <= SNAP_EDGE_PX {
        Some(SnapZone::Top)
    } else if x <= SNAP_EDGE_PX {
        Some(SnapZone::Left)
    } else if x >= w as f64 - 1.0 - SNAP_EDGE_PX {
        Some(SnapZone::Right)
    } else {
        None
    }
}

/// Geometria ao mover: translada pelo delta do ponteiro
/// (arredondado para px inteiros).
pub fn move_geometry(start: Rect, dx: f64, dy: f64) -> Rect {
    (
        start.0 + dx.round() as i32,
        start.1 + dy.round() as i32,
        start.2,
        start.3,
    )
}

/// Geometria ao redimensionar pelas bordas dadas, respeitando
/// o tamanho mínimo e máximo do cliente (`max` com 0 num eixo
/// = sem teto nesse eixo). Quando um lado bate no limite, o
/// lado oposto fica fixo (a posição acompanha), como em
/// qualquer WM.
pub fn resize_geometry(
    start: Rect,
    edges: Edges,
    dx: f64,
    dy: f64,
    min_size: (i32, i32),
    max_size: (i32, i32),
) -> Rect {
    let dx = dx.round() as i32;
    let dy = dy.round() as i32;
    let (mut x, mut y, mut w, mut h) = start;
    if edges.left {
        x += dx;
        w -= dx;
    }
    if edges.right {
        w += dx;
    }
    if edges.top {
        y += dy;
        h -= dy;
    }
    if edges.bottom {
        h += dy;
    }
    let min_w = min_size.0.max(1);
    let min_h = min_size.1.max(1);
    if w < min_w {
        if edges.left {
            x = start.0 + start.2 - min_w;
        }
        w = min_w;
    }
    if h < min_h {
        if edges.top {
            y = start.1 + start.3 - min_h;
        }
        h = min_h;
    }
    if max_size.0 > 0 && w > max_size.0 {
        if edges.left {
            x = start.0 + start.2 - max_size.0;
        }
        w = max_size.0;
    }
    if max_size.1 > 0 && h > max_size.1 {
        if edges.top {
            y = start.1 + start.3 - max_size.1;
        }
        h = max_size.1;
    }
    (x, y, w, h)
}

/// Prende a posição de uma janela flutuante para ela nunca
/// ficar inalcançável: pelo menos 80 px de largura e a barra
/// de título (40 px do topo) dentro da área útil. O tamanho
/// não muda — janela maior que a área útil pode transbordar
/// embaixo/à direita, como no GNOME.
pub fn clamp_position(rect: Rect, work: Rect) -> Rect {
    let (x, y, w, h) = rect;
    let (wx, wy, ww, wh) = work;
    let min_x = wx - w + 80.min(w);
    let max_x = wx + ww - 80.min(w);
    let x = x.clamp(min_x.min(max_x), max_x);
    let y = y.clamp(wy, (wy + wh - 40).max(wy));
    (x, y, w, h)
}

/// Geometria ao começar a arrastar uma janela maximizada/
/// encaixada pelo título (o GNOME restaura o tamanho
/// flutuante debaixo do cursor): o tamanho é o guardado para
/// restaurar e a posição mantém a proporção horizontal do
/// ponto agarrado, com o topo logo acima do ponteiro.
pub fn unmaximize_under_pointer(
    current: Rect,
    restore_size: (i32, i32),
    pointer: (f64, f64),
    work: Rect,
) -> Rect {
    let (w, h) = (restore_size.0.max(1), restore_size.1.max(1));
    let ratio = if current.2 > 0 {
        ((pointer.0 - current.0 as f64) / current.2 as f64).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let x = (pointer.0 - ratio * w as f64).round() as i32;
    let y = (pointer.1 as i32 - 12).max(work.1);
    clamp_position((x, y, w, h), work)
}

/// Posição de uma layer surface pela âncora (bits do
/// `zwlr_layer_surface_v1::anchor`: Top=1, Bottom=2, Left=4,
/// Right=8) no tamanho da saída e no tamanho da superfície.
/// Ancorada nos dois lados, gruda na borda; num só, gruda
/// nele; em nenhum, centraliza. (Movida do `server.rs` sem
/// mudar o comportamento.)
pub fn layer_position(
    anchor: u32,
    output_size: (u32, u32),
    surface_size: (u32, u32),
) -> (i32, i32) {
    const TOP: u32 = 1;
    const BOTTOM: u32 = 2;
    const LEFT: u32 = 4;
    const RIGHT: u32 = 8;
    let (ow, oh) = (output_size.0 as i32, output_size.1 as i32);
    let (w, h) = (surface_size.0 as i32, surface_size.1 as i32);
    let x = if anchor & LEFT != 0 {
        0
    } else if anchor & RIGHT != 0 {
        ow - w
    } else {
        (ow - w) / 2
    };
    let y = if anchor & TOP != 0 {
        0
    } else if anchor & BOTTOM != 0 {
        oh - h
    } else {
        (oh - h) / 2
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Saída 1920×1080 com painel de 32: área útil 1920×1048.
    fn work() -> Rect {
        work_area((1920, 1080), 32)
    }

    #[test]
    fn work_area_excludes_top_panel() {
        assert_eq!(work(), (0, 32, 1920, 1048));
        assert_eq!(work_area((800, 600), 0), (0, 0, 800, 600));
        // Painel absurdo não gera área negativa.
        assert_eq!(work_area((800, 600), 9999), (0, 600, 800, 0));
    }

    #[test]
    fn initial_window_is_floating_centered_and_cascades() {
        let first = initial_geometry(work(), 0);
        // 2/3 da área útil com teto 1200×800, centralizada.
        assert_eq!(first, (360, 207, 1200, 698));
        let second = initial_geometry(work(), 1);
        assert_eq!(second, (384, 231, 1200, 698));
        // Cascata nunca sai da área útil.
        let eighth = initial_geometry(work(), 7);
        assert!(eighth.0 + eighth.2 <= 1920 && eighth.1 + eighth.3 <= 1080);
        // Saída pequena: a janela cabe nela.
        let small = initial_geometry(work_area((800, 600), 32), 0);
        assert!(small.2 <= 800 && small.3 <= 568);
        assert!(small.0 >= 0 && small.1 >= 32);
    }

    #[test]
    fn placement_geometries_split_and_fill_work_area() {
        assert_eq!(
            placement_geometry(Placement::SnappedLeft, work(), (1920, 1080)),
            Some((0, 32, 960, 1048))
        );
        assert_eq!(
            placement_geometry(Placement::SnappedRight, work(), (1920, 1080)),
            Some((960, 32, 960, 1048))
        );
        // Largura ímpar: as metades somam a largura exata.
        let odd = work_area((1365, 768), 32);
        let left = placement_geometry(Placement::SnappedLeft, odd, (1365, 768)).unwrap();
        let right = placement_geometry(Placement::SnappedRight, odd, (1365, 768)).unwrap();
        assert_eq!(left.2 + right.2, 1365);
        assert_eq!(right.0, left.2);
        assert_eq!(
            placement_geometry(Placement::Maximized, work(), (1920, 1080)),
            Some((0, 32, 1920, 1048))
        );
        // Tela cheia ignora o painel.
        assert_eq!(
            placement_geometry(Placement::Fullscreen, work(), (1920, 1080)),
            Some((0, 0, 1920, 1080))
        );
        assert_eq!(
            placement_geometry(Placement::Floating, work(), (1920, 1080)),
            None
        );
    }

    #[test]
    fn snap_zone_only_at_edges_top_wins_corners() {
        assert_eq!(snap_zone((0.0, 500.0), (1920, 1080)), Some(SnapZone::Left));
        assert_eq!(
            snap_zone((1919.0, 500.0), (1920, 1080)),
            Some(SnapZone::Right)
        );
        assert_eq!(snap_zone((960.0, 0.0), (1920, 1080)), Some(SnapZone::Top));
        assert_eq!(snap_zone((0.0, 0.0), (1920, 1080)), Some(SnapZone::Top));
        assert_eq!(snap_zone((960.0, 540.0), (1920, 1080)), None);
        assert_eq!(snap_zone((100.0, 500.0), (1920, 1080)), None);
    }

    #[test]
    fn resize_respects_client_min_and_max() {
        let start = (100, 100, 800, 600);
        let right = Edges {
            right: true,
            ..Default::default()
        };
        assert_eq!(
            resize_geometry(start, right, 50.0, 0.0, MIN_WINDOW_SIZE, (0, 0)),
            (100, 100, 850, 600)
        );
        // Mínimo do cliente maior que o padrão vence; o lado
        // oposto (esquerdo) fica fixo ao puxar a esquerda.
        let left = Edges {
            left: true,
            ..Default::default()
        };
        assert_eq!(
            resize_geometry(start, left, 700.0, 0.0, (300, 200), (0, 0)),
            (600, 100, 300, 600)
        );
        // Máximo do cliente: 0 = sem teto.
        assert_eq!(
            resize_geometry(start, right, 500.0, 0.0, MIN_WINDOW_SIZE, (1000, 0)),
            (100, 100, 1000, 600)
        );
        let bottom_left = Edges {
            bottom: true,
            left: true,
            ..Default::default()
        };
        assert_eq!(
            resize_geometry(start, bottom_left, -40.0, 30.0, MIN_WINDOW_SIZE, (0, 0)),
            (60, 100, 840, 630)
        );
    }

    #[test]
    fn clamp_position_keeps_titlebar_reachable() {
        // Arrastada para fora à esquerda: sobram 80 px.
        assert_eq!(
            clamp_position((-5000, 100, 800, 600), work()),
            (-720, 100, 800, 600)
        );
        // Para cima: o topo nunca entra no painel.
        assert_eq!(clamp_position((100, -500, 800, 600), work()).1, 32);
        // Para baixo: a barra de título continua visível.
        assert_eq!(clamp_position((100, 5000, 800, 600), work()).1, 1040);
    }

    #[test]
    fn unmaximize_under_pointer_restores_size_at_cursor() {
        // Maximizada 1920 de largura, agarrada a 3/4 da
        // largura: a restaurada (800) nasce com o cursor a
        // 3/4 dela.
        let rect =
            unmaximize_under_pointer((0, 32, 1920, 1048), (800, 600), (1440.0, 48.0), work());
        assert_eq!(rect, (840, 36, 800, 600));
    }

    #[test]
    fn layer_position_anchors() {
        // Painel no topo (Top|Left|Right = 1|4|8).
        assert_eq!(layer_position(13, (1920, 1080), (1920, 32)), (0, 0));
        // Dock embaixo centralizado (Bottom = 2).
        assert_eq!(layer_position(2, (1920, 1080), (400, 64)), (760, 1016));
        // Sem âncora: centraliza.
        assert_eq!(layer_position(0, (1920, 1080), (200, 100)), (860, 490));
    }
}
