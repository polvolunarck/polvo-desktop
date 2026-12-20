//! Saídas (outputs) do compositor próprio — modelo de estado puro.
//!
//! Fase 10 (ADR 0018): sem nenhuma dependência do Smithay e sem E/S.
//! O backend DRM (`backend::probe_drm`) alimenta este modelo com os
//! modos reais de cada conector; aqui só vive a decisão: qual modo,
//! qual escala, qual saída é a primária.
//!
//! A escala é guardada em 1/120 (mesma unidade do protocolo
//! `wp_fractional_scale_v1` que a Fase 7 usa no lado cliente):
//! 120 = 1.0x, 180 = 1.5x. A primária é determinística — a de menor
//! nome — mesma regra da Fase 7 para a saída do painel.

/// Um modo de vídeo: resolução + taxa de atualização.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutputMode {
    /// Largura em pixels.
    pub width: u32,
    /// Altura em pixels.
    pub height: u32,
    /// Taxa de atualização em milihertz (60000 = 60 Hz).
    pub refresh_millihz: u32,
}

impl OutputMode {
    /// Taxa de atualização em Hz, com uma casa decimal implícita
    /// no valor (60000 → "60.000 Hz" no display).
    pub fn refresh_hz(&self) -> f64 {
        self.refresh_millihz as f64 / 1000.0
    }
}

/// Rotação/espelhamento da saída (os 8 valores do `wl_output`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transform {
    /// Sem rotação nem espelho.
    #[default]
    Normal,
    /// 90° no sentido horário.
    Rotate90,
    /// 180°.
    Rotate180,
    /// 270° no sentido horário.
    Rotate270,
    /// Espelhada horizontalmente.
    Flipped,
    /// Espelhada e 90°.
    Flipped90,
    /// Espelhada e 180°.
    Flipped180,
    /// Espelhada e 270°.
    Flipped270,
}

/// Escala mínima e máxima aceitas (0.25x a 8.0x, em 1/120).
pub const MIN_SCALE_120: u32 = 30;
/// Escala máxima aceita (8.0x, em 1/120).
pub const MAX_SCALE_120: u32 = 960;

/// Estado de uma saída (monitor/conector).
#[derive(Debug, Clone, PartialEq)]
pub struct OutputState {
    /// Nome do conector (`HDMI-A-1`, `eDP-1`, ...).
    pub name: String,
    /// Fabricante (EDID), se conhecido.
    pub make: String,
    /// Modelo (EDID), se conhecido.
    pub model: String,
    /// Modos anunciados pelo conector (ordem do DRM).
    pub modes: Vec<OutputMode>,
    /// Índice do modo corrente em `modes` (`None` sem modo).
    pub current_mode: Option<usize>,
    /// Escala em 1/120 (120 = 1.0x).
    pub scale_120: u32,
    /// Rotação/espelhamento.
    pub transform: Transform,
    /// Posição no layout global (canto superior esquerdo, px lógicos).
    pub x: i32,
    /// Posição no layout global (canto superior esquerdo, px lógicos).
    pub y: i32,
}

impl OutputState {
    /// Saída nova, sem modos, escala 1.0x, na origem.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            make: String::new(),
            model: String::new(),
            modes: Vec::new(),
            current_mode: None,
            scale_120: 120,
            transform: Transform::Normal,
            x: 0,
            y: 0,
        }
    }

    /// Escala como fator (1.0, 1.5, ...).
    pub fn scale(&self) -> f64 {
        self.scale_120 as f64 / 120.0
    }

    /// Define a escala em 1/120. Fora de 0.25x–8.0x, erro — a
    /// escala inválida nunca é guardada em silêncio.
    pub fn set_scale_120(&mut self, scale_120: u32) -> Result<(), String> {
        if !(MIN_SCALE_120..=MAX_SCALE_120).contains(&scale_120) {
            return Err(format!(
                "escala {scale_120}/120 fora de {MIN_SCALE_120}..={MAX_SCALE_120}"
            ));
        }
        self.scale_120 = scale_120;
        Ok(())
    }

    /// Modo corrente, se houver.
    pub fn current(&self) -> Option<OutputMode> {
        self.current_mode.and_then(|i| self.modes.get(i).copied())
    }

    /// Tamanho lógico (em px de layout) do modo corrente na escala
    /// atual. Sem modo, `(0, 0)`.
    pub fn logical_size(&self) -> (u32, u32) {
        match self.current() {
            Some(mode) => {
                let scale = self.scale();
                let w = (mode.width as f64 / scale).round() as u32;
                let h = (mode.height as f64 / scale).round() as u32;
                (w.max(1), h.max(1))
            }
            None => (0, 0),
        }
    }

    /// Escolhe um modo: o exato (resolução + refresh) primeiro;
    /// senão, a mesma resolução com o maior refresh; senão, o
    /// maior modo (área, depois refresh). `None` sem modos.
    /// Não muda o estado — o chamador aplica com `set_mode`.
    pub fn pick_mode(&self, width: u32, height: u32, refresh_millihz: u32) -> Option<usize> {
        if self.modes.is_empty() {
            return None;
        }
        if let Some(i) = self.modes.iter().position(|m| {
            m.width == width && m.height == height && m.refresh_millihz == refresh_millihz
        }) {
            return Some(i);
        }
        let same_size = self
            .modes
            .iter()
            .enumerate()
            .filter(|(_, m)| m.width == width && m.height == height)
            .max_by_key(|(_, m)| m.refresh_millihz);
        if let Some((i, _)) = same_size {
            return Some(i);
        }
        self.modes
            .iter()
            .enumerate()
            .max_by_key(|(_, m)| (m.width as u64 * m.height as u64, m.refresh_millihz))
            .map(|(i, _)| i)
    }

    /// Define o modo corrente pelo índice. Índice inválido é erro.
    pub fn set_mode(&mut self, index: usize) -> Result<(), String> {
        if index >= self.modes.len() {
            return Err(format!(
                "modo {index} inexistente na saída {} ({} modos)",
                self.name,
                self.modes.len()
            ));
        }
        self.current_mode = Some(index);
        Ok(())
    }
}

/// Conjunto de saídas do compositor, ordenado por nome.
#[derive(Debug, Default)]
pub struct OutputSet {
    outputs: std::collections::BTreeMap<String, OutputState>,
}

impl OutputSet {
    /// Conjunto vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insere ou substitui uma saída (por nome).
    pub fn upsert(&mut self, output: OutputState) {
        self.outputs.insert(output.name.clone(), output);
    }

    /// Remove uma saída por nome. `false` se não existia.
    pub fn remove(&mut self, name: &str) -> bool {
        self.outputs.remove(name).is_some()
    }

    /// Saída por nome.
    pub fn get(&self, name: &str) -> Option<&OutputState> {
        self.outputs.get(name)
    }

    /// Saída por nome (mutável).
    pub fn get_mut(&mut self, name: &str) -> Option<&mut OutputState> {
        self.outputs.get_mut(name)
    }

    /// Quantas saídas.
    pub fn len(&self) -> usize {
        self.outputs.len()
    }

    /// Sem saídas?
    pub fn is_empty(&self) -> bool {
        self.outputs.is_empty()
    }

    /// Todas as saídas, ordenadas por nome.
    pub fn all(&self) -> Vec<&OutputState> {
        self.outputs.values().collect()
    }

    /// A saída primária: a de menor nome (regra determinística,
    /// igual à da Fase 7). `None` sem saídas.
    pub fn primary(&self) -> Option<&OutputState> {
        self.outputs.values().next()
    }

    /// Nomes das saídas, ordenados.
    pub fn names(&self) -> Vec<&str> {
        self.outputs.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output_with_modes() -> OutputState {
        let mut o = OutputState::new("HDMI-A-1");
        o.modes = vec![
            OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 60000,
            },
            OutputMode {
                width: 1920,
                height: 1080,
                refresh_millihz: 120000,
            },
            OutputMode {
                width: 1280,
                height: 720,
                refresh_millihz: 60000,
            },
        ];
        o
    }

    #[test]
    fn pick_mode_prefers_exact_then_refresh_then_largest() {
        let o = output_with_modes();
        assert_eq!(o.pick_mode(1920, 1080, 60000), Some(0));
        // Mesmo tamanho, refresh inexistente: o maior refresh.
        assert_eq!(o.pick_mode(1920, 1080, 75000), Some(1));
        // Tamanho inexistente: o maior modo.
        assert_eq!(o.pick_mode(3840, 2160, 60000), Some(1));
        assert_eq!(OutputState::new("X").pick_mode(800, 600, 60000), None);
    }

    #[test]
    fn scale_range_is_enforced() {
        let mut o = OutputState::new("eDP-1");
        assert_eq!(o.scale(), 1.0);
        o.set_scale_120(180).unwrap();
        assert_eq!(o.scale(), 1.5);
        assert!(o.set_scale_120(29).is_err());
        assert!(o.set_scale_120(961).is_err());
        assert_eq!(o.scale_120, 180);
    }

    #[test]
    fn logical_size_divides_by_scale() {
        let mut o = output_with_modes();
        o.set_mode(0).unwrap();
        assert_eq!(o.logical_size(), (1920, 1080));
        o.set_scale_120(180).unwrap();
        assert_eq!(o.logical_size(), (1280, 720));
        assert_eq!(OutputState::new("X").logical_size(), (0, 0));
    }

    #[test]
    fn set_mode_rejects_bad_index() {
        let mut o = output_with_modes();
        assert!(o.set_mode(3).is_err());
        assert_eq!(o.current(), None);
        o.set_mode(2).unwrap();
        assert_eq!(o.current().unwrap().width, 1280);
    }

    #[test]
    fn primary_is_smallest_name() {
        let mut set = OutputSet::new();
        set.upsert(OutputState::new("HDMI-A-1"));
        set.upsert(OutputState::new("eDP-1"));
        set.upsert(OutputState::new("DP-1"));
        assert_eq!(set.primary().unwrap().name, "DP-1");
        assert_eq!(set.names(), vec!["DP-1", "HDMI-A-1", "eDP-1"]);
        assert!(set.remove("DP-1"));
        assert_eq!(set.primary().unwrap().name, "HDMI-A-1");
        assert!(!set.remove("DP-1"));
    }

    #[test]
    fn refresh_hz_converts_millihertz() {
        let m = OutputMode {
            width: 1920,
            height: 1080,
            refresh_millihz: 59940,
        };
        assert!((m.refresh_hz() - 59.94).abs() < 0.001);
    }
}
