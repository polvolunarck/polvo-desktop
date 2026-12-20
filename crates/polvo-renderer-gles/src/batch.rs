//! Agrupamento de quads por modo/textura, para minimizar trocas de
//! estado e chamadas de desenho.
//!
//! A cena vira uma lista de quads; na hora de desenhar, os quads são
//! ordenados por `(modo, textura)` e enviados num único VBO, com uma
//! chamada `draw_arrays` por grupo. Sem alocação por quadro: os
//! vetores são reutilizados (`clear`, não recriados).
//!
//! Layout de cada vértice (26 floats):
//! `pos(2) uv(2) color(4) color2(4) color_mid(4) rect(4)
//! misc(4) grad(2)`.
//! `misc = (radius, border_width, mode, mid_pos)`; `mode`: 0 sólido,
//! 1 gradiente, 2 textura, 3 borda. `grad` é a direção do gradiente
//! já escalada para que `t = dot(pos - centro, grad) + 0.5` caia em
//! [0, 1] no retângulo (ver `gradient_vector`).

use polvo_renderer::{Color, Rect};

pub const FLOATS_PER_VERTEX: usize = 26;
pub const VERTICES_PER_QUAD: usize = 6;

/// Chave de agrupamento: quads com a mesma chave saem numa única
/// chamada de desenho, sem trocar textura nem uniforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupKey {
    Solid,
    Gradient,
    /// Glifos no atlas de alfa (uma textura só).
    Atlas,
    Texture(u64),
    Border,
}

impl GroupKey {
    pub fn mode(self) -> f32 {
        match self {
            GroupKey::Solid => 0.0,
            GroupKey::Gradient => 1.0,
            GroupKey::Atlas | GroupKey::Texture(_) => 2.0,
            GroupKey::Border => 3.0,
        }
    }
}

/// Um quad a desenhar.
#[derive(Debug, Clone, Copy)]
pub struct QuadSpec {
    pub key: GroupKey,
    /// Retângulo das posições dos vértices, em px físicos (já
    /// recortado, quando há dano).
    pub rect: Rect,
    /// Retângulo usado pelo SDF de cantos arredondados e pelo
    /// gradiente: o retângulo **original**, pré-recorte. Quando não
    /// há recorte, é igual a `rect`.
    pub sdf_rect: Rect,
    /// Coordenadas UV (u0, v0, u1, v1); (0,0,0,0) quando sem textura.
    pub uv: (f32, f32, f32, f32),
    /// Cor principal (sólido, gradiente-início, cor do texto).
    pub color: Color,
    /// Cor secundária (gradiente-fim, cor da borda).
    pub color2: Color,
    /// Parada do meio do gradiente (ignorada se `mid_pos < 0`).
    pub color_mid: Color,
    /// Posição da parada do meio em [0, 1]; negativo = sem meio.
    pub mid_pos: f32,
    pub radius: f32,
    pub border_w: f32,
    /// Direção do gradiente já escalada (ver `gradient_vector`).
    pub grad: (f32, f32),
}

/// Vetor de gradiente escalado para um retângulo e ângulo.
/// `angle_deg`: 0 = esquerda→direita, 90 = cima→baixo.
pub fn gradient_vector(rect: Rect, angle_deg: f32) -> (f32, f32) {
    let angle = angle_deg.to_radians();
    let (dx, dy) = (angle.cos(), angle.sin());
    let half_len = (rect.width as f32 * dx.abs() + rect.height as f32 * dy.abs()) / 2.0;
    if half_len <= 0.0 {
        return (0.0, 0.0);
    }
    let s = 0.5 / half_len;
    (dx * s, dy * s)
}

/// Lote de quads de um quadro.
#[derive(Debug, Default)]
pub struct QuadBatch {
    quads: Vec<(GroupKey, [f32; FLOATS_PER_VERTEX * VERTICES_PER_QUAD])>,
    verts: Vec<f32>,
    groups: Vec<(GroupKey, i32, i32)>,
}

impl QuadBatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.quads.clear();
        self.verts.clear();
        self.groups.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.quads.is_empty()
    }

    pub fn quad_count(&self) -> usize {
        self.quads.len()
    }

    pub fn push(&mut self, spec: QuadSpec) {
        let r = spec.rect;
        let (x0, y0) = (r.x as f32, r.y as f32);
        let (x1, y1) = (r.x as f32 + r.width as f32, r.y as f32 + r.height as f32);
        let (u0, v0, u1, v1) = spec.uv;
        let c = [
            spec.color.r as f32 / 255.0,
            spec.color.g as f32 / 255.0,
            spec.color.b as f32 / 255.0,
            spec.color.a as f32 / 255.0,
        ];
        let c2 = [
            spec.color2.r as f32 / 255.0,
            spec.color2.g as f32 / 255.0,
            spec.color2.b as f32 / 255.0,
            spec.color2.a as f32 / 255.0,
        ];
        let rect = [
            spec.sdf_rect.x as f32,
            spec.sdf_rect.y as f32,
            spec.sdf_rect.width as f32,
            spec.sdf_rect.height as f32,
        ];
        let cm = [
            spec.color_mid.r as f32 / 255.0,
            spec.color_mid.g as f32 / 255.0,
            spec.color_mid.b as f32 / 255.0,
            spec.color_mid.a as f32 / 255.0,
        ];
        let misc = [spec.radius, spec.border_w, spec.key.mode(), spec.mid_pos];
        let grad = [spec.grad.0, spec.grad.1];
        // Dois triângulos: TL, TR, BR, TL, BR, BL.
        let corners = [
            (x0, y0, u0, v0),
            (x1, y0, u1, v0),
            (x1, y1, u1, v1),
            (x0, y0, u0, v0),
            (x1, y1, u1, v1),
            (x0, y1, u0, v1),
        ];
        let mut data = [0.0f32; FLOATS_PER_VERTEX * VERTICES_PER_QUAD];
        for (i, (px, py, pu, pv)) in corners.iter().enumerate() {
            let o = i * FLOATS_PER_VERTEX;
            data[o] = *px;
            data[o + 1] = *py;
            data[o + 2] = *pu;
            data[o + 3] = *pv;
            data[o + 4..o + 8].copy_from_slice(&c);
            data[o + 8..o + 12].copy_from_slice(&c2);
            data[o + 12..o + 16].copy_from_slice(&cm);
            data[o + 16..o + 20].copy_from_slice(&rect);
            data[o + 20..o + 24].copy_from_slice(&misc);
            data[o + 24] = grad[0];
            data[o + 25] = grad[1];
        }
        self.quads.push((spec.key, data));
    }

    /// Ordena por chave e achata num único buffer de vértices.
    /// Devolve `(vértices, grupos)`, onde cada grupo é
    /// `(chave, primeiro_vértice, nº_de_vértices)`.
    pub fn finish(&mut self) -> (&[f32], &[(GroupKey, i32, i32)]) {
        self.quads.sort_by_key(|(k, _)| *k);
        self.verts.clear();
        self.groups.clear();
        let mut first: i32 = 0;
        let mut current: Option<GroupKey> = None;
        for (key, data) in &self.quads {
            if Some(*key) != current {
                if let Some(k) = current {
                    self.groups.push((
                        k,
                        first,
                        self.verts.len() as i32 / FLOATS_PER_VERTEX as i32 - first,
                    ));
                }
                current = Some(*key);
                first = self.verts.len() as i32 / FLOATS_PER_VERTEX as i32;
            }
            self.verts.extend_from_slice(data);
        }
        if let Some(k) = current {
            self.groups.push((
                k,
                first,
                self.verts.len() as i32 / FLOATS_PER_VERTEX as i32 - first,
            ));
        }
        (&self.verts, &self.groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(key: GroupKey, x: i32) -> QuadSpec {
        QuadSpec {
            key,
            rect: Rect::new(x, 0, 10, 10),
            sdf_rect: Rect::new(x, 0, 10, 10),
            uv: (0.0, 0.0, 1.0, 1.0),
            color: Color::rgb(255, 0, 0),
            color2: Color::rgb(0, 0, 255),
            color_mid: Color::rgb(0, 255, 0),
            mid_pos: 0.55,
            radius: 0.0,
            border_w: 0.0,
            grad: (0.0, 0.0),
        }
    }

    #[test]
    fn finish_groups_by_key_in_order() {
        let mut b = QuadBatch::new();
        b.push(spec(GroupKey::Texture(7), 0));
        b.push(spec(GroupKey::Solid, 10));
        b.push(spec(GroupKey::Texture(3), 20));
        b.push(spec(GroupKey::Solid, 30));
        b.push(spec(GroupKey::Border, 40));
        let (verts, groups) = b.finish();
        assert_eq!(verts.len(), 5 * VERTICES_PER_QUAD * FLOATS_PER_VERTEX);
        assert_eq!(groups.len(), 4);
        // Ordem derivada da declaração do enum: Solid, Atlas,
        // Texture(3), Texture(7), Border (não há quads de Gradient
        // nem Atlas neste teste).
        assert_eq!(groups[0].0, GroupKey::Solid);
        assert_eq!(groups[0].2, 2 * VERTICES_PER_QUAD as i32);
        assert_eq!(groups[1].0, GroupKey::Texture(3));
        assert_eq!(groups[2].0, GroupKey::Texture(7));
        assert_eq!(groups[3].0, GroupKey::Border);
        // Grupos cobrem os vértices sem buraco nem sobreposição.
        let mut next = 0;
        for (_, first, count) in groups {
            assert_eq!(*first, next);
            next += *count;
        }
        assert_eq!(next, 5 * VERTICES_PER_QUAD as i32);
    }

    #[test]
    fn vertex_layout_matches_shader_attributes() {
        let mut b = QuadBatch::new();
        b.push(spec(GroupKey::Solid, 10));
        let (verts, _) = b.finish();
        // Primeiro vértice (canto superior esquerdo): pos (10, 0).
        assert_eq!(verts[0], 10.0);
        assert_eq!(verts[1], 0.0);
        // Cor RGBA normalizada em [4..8).
        assert_eq!(verts[4], 1.0);
        assert_eq!(verts[5], 0.0);
        assert_eq!(verts[7], 1.0);
        // misc.mode em [22] = 0 (sólido); mid_pos em [23].
        assert_eq!(verts[22], 0.0);
        assert_eq!(verts[23], 0.55);
        // color_mid em [12..16).
        assert_eq!(verts[13], 1.0);
        // Terceiro vértice (canto inferior direito): pos (20, 10).
        let o = 2 * FLOATS_PER_VERTEX;
        assert_eq!(verts[o], 20.0);
        assert_eq!(verts[o + 1], 10.0);
    }

    #[test]
    fn gradient_vector_spans_zero_to_one() {
        let rect = Rect::new(0, 0, 100, 10);
        let (gx, gy) = gradient_vector(rect, 0.0);
        // t na borda esquerda (x=0, centro 50): dot(-50, gx) + 0.5 = 0.
        assert!(((-50.0 * gx) + 0.5).abs() < 1e-6);
        assert!(((50.0 * gx) + 0.5 - 1.0).abs() < 1e-6);
        assert_eq!(gy, 0.0);
        // 90°: varia em y, não em x.
        let (gx90, gy90) = gradient_vector(rect, 90.0);
        assert!(gx90.abs() < 1e-6);
        assert!(((-5.0 * gy90) + 0.5).abs() < 1e-6);
        // Retângulo vazio -> vetor zero (sem divisão por zero).
        assert_eq!(gradient_vector(Rect::new(0, 0, 0, 0), 0.0), (0.0, 0.0));
    }

    #[test]
    fn clear_reuses_allocation() {
        let mut b = QuadBatch::new();
        b.push(spec(GroupKey::Solid, 0));
        b.finish();
        let cap = b.verts.capacity();
        b.clear();
        assert!(b.is_empty());
        b.push(spec(GroupKey::Solid, 0));
        b.finish();
        assert_eq!(b.verts.capacity(), cap, "clear não deve realocar");
    }
}
