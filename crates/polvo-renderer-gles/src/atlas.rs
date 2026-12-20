//! Empacotador de atlas de glifos (shelf packing, puro e testável).
//!
//! O atlas é uma textura quadrada (padrão 512×512) onde cada glifo
//! rasterizado ocupa um retângulo. Empacotamento por prateleiras
//! (shelves): cada linha tem a altura do glifo mais alto nela. Sem
//! rotação, com 1 px de margem entre glifos (evita sangramento na
//! amostragem). Quando não cabe mais nada, `pack` devolve `None` e o
//! chamador reseta o atlas (limpa a textura e re-empacota o quadro
//! atual) — simples e sem vazamento.

/// Empacotador de retângulos num quadrado.
#[derive(Debug)]
pub struct AtlasPacker {
    size: u32,
    shelves: Vec<Shelf>,
    used_height: u32,
}

#[derive(Debug, Clone, Copy)]
struct Shelf {
    y: u32,
    height: u32,
    x: u32,
}

/// Margem em px entre glifos no atlas.
pub const ATLAS_PADDING: u32 = 1;

impl AtlasPacker {
    pub fn new(size: u32) -> Self {
        Self {
            size,
            shelves: Vec::new(),
            used_height: 0,
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// Reserva `w × h` no atlas; devolve o canto superior esquerdo.
    /// `None` se não couber (o chamador deve resetar o atlas).
    pub fn pack(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w == 0 || h == 0 || w > self.size || h > self.size {
            return None;
        }
        let pw = w + ATLAS_PADDING;
        let ph = h + ATLAS_PADDING;
        // Tenta as prateleiras existentes (a mais baixa que caiba).
        for shelf in &mut self.shelves {
            if ph <= shelf.height && shelf.x + pw <= self.size {
                let pos = (shelf.x, shelf.y);
                shelf.x += pw;
                return Some(pos);
            }
        }
        // Nova prateleira no fundo.
        if self.used_height + ph > self.size {
            return None;
        }
        let pos = (0, self.used_height);
        self.shelves.push(Shelf {
            y: self.used_height,
            height: ph,
            x: pw,
        });
        self.used_height += ph;
        Some(pos)
    }

    /// Esvazia o atlas (a textura é limpa pelo chamador).
    pub fn reset(&mut self) {
        self.shelves.clear();
        self.used_height = 0;
    }

    /// Fração da área ocupada (0.0–1.0), para diagnóstico.
    pub fn occupancy(&self) -> f32 {
        if self.size == 0 {
            return 0.0;
        }
        let used: u32 = self.shelves.iter().map(|s| s.x * s.height).sum();
        used as f32 / (self.size * self.size) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_without_overlap() {
        let mut p = AtlasPacker::new(64);
        let mut placed: Vec<(u32, u32, u32, u32)> = Vec::new();
        for (w, h) in [(10, 10), (20, 8), (5, 20), (30, 30), (8, 8), (16, 16)] {
            let (x, y) = p.pack(w, h).expect("devia caber em 64x64");
            assert!(x + w <= 64 && y + h <= 64);
            for &(ox, oy, ow, oh) in &placed {
                let overlap = x < ox + ow && ox < x + w && y < oy + oh && oy < y + h;
                assert!(!overlap, "glifos se sobrepõem no atlas");
            }
            placed.push((x, y, w, h));
        }
        assert!(p.occupancy() > 0.0 && p.occupancy() <= 1.0);
    }

    #[test]
    fn overflow_returns_none_and_reset_repacks() {
        let mut p = AtlasPacker::new(16);
        // 15+1 de margem = 16: cabe exato. 16+1 não caberia.
        assert!(p.pack(15, 15).is_some());
        assert!(p.pack(4, 4).is_none());
        p.reset();
        assert!(p.pack(4, 4).is_some());
    }

    #[test]
    fn oversized_and_zero_are_rejected() {
        let mut p = AtlasPacker::new(32);
        assert!(p.pack(33, 4).is_none());
        assert!(p.pack(0, 4).is_none());
        assert!(p.pack(4, 0).is_none());
    }
}
