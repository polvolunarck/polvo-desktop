//! Motor de texto do Polvo Desktop.
//!
//! Envolve o `cosmic-text` (ver `docs/decisions/0006-texto-cosmic-text.md`)
//! e expõe só o que os backends precisam:
//!
//! * `measure`: largura/altura de uma linha, com a fonte real;
//! * `layout`: glifos posicionados + bitmap rasterizado (pronto para
//!   blit no software ou upload no atlas do GLES).
//!
//! O motor é independente de backend e de Wayland: funciona sem GPU
//! e sem sessão (só precisa das fontes do sistema). Se nenhuma fonte
//! for encontrada, `TextEngine::new()` falha com `Error::Renderer`
//! — o chamador decide (o software continua sem texto; o shell
//! registra e segue com formas).
//!
//! Tipografia do tema: Inter 400/500/600 em subset latino
//! embutido (`assets/Inter-*.ttf.b64`, ~45 KB por peso, OFL 1.1 —
//! ver `assets/fonts/make-inter-subset.py`). O motor carrega as
//! três faces ao nascer e prefere "Inter" como família padrão;
//! sem ela (bytes inválidos), cai para a sans do sistema. Glifo
//! fora do subset (emoji, CJK) vem do fallback do cosmic-text
//! para as fontes do sistema.
//!
//! Cache: o layout de cada `(texto, tamanho, peso, largura máx.)` é
//! guardado (cap 256 entradas; ao estourar, limpa tudo — simples e
//! sem vazamento). Os bitmaps de glifo vivem no `SwashCache` interno
//! do cosmic-text, compartilhados por `Rc`.

use std::collections::HashMap;
use std::rc::Rc;

use cosmic_text::{
    Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent, Weight,
};
use polvo_core::{Error, Result};

/// Chave estável de um glifo (re-exportada para os backends usarem
/// no atlas de texturas).
pub use cosmic_text::CacheKey;

/// Quantas entradas de layout o cache guarda antes de limpar tudo.
/// Textos de shell (rótulos, relógio, nomes de apps) são poucos e se
/// repetem; 256 cobre o painel + grade com folga.
const LAYOUT_CACHE_CAP: usize = 256;

/// Hash FNV-1a (o mesmo usado em `polvo_renderer::Image::id`).
fn fnv(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Um glifo rasterizado, posicionado em relação à origem do bloco de
/// texto (canto superior esquerdo, px lógicos).
#[derive(Debug, Clone)]
pub struct PlacedGlyph {
    /// Posição do canto superior esquerdo do bitmap.
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Bitmap do glifo. `Mask`: 1 byte/px (alfa, tingir com a cor do
    /// texto). `Color`: 4 bytes/px BGRA (emoji; usar como está).
    pub data: Rc<[u8]>,
    pub kind: GlyphKind,
    /// Chave estável do glifo (fonte, glifo, tamanho): backends usam
    /// para deduplicar no atlas de texturas entre quadros.
    pub cache_key: CacheKey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlyphKind {
    Mask,
    Color,
}

/// Linha de texto já com layout: glifos + métricas.
#[derive(Debug, Clone)]
pub struct TextLayout {
    pub glyphs: Vec<PlacedGlyph>,
    /// Largura da linha mais larga, px.
    pub width: f32,
    /// Altura total do bloco (linhas * line height), px.
    pub height: f32,
}

/// Um glifo rasterizado sob demanda (ver `TextEngine::rasterize`).
#[derive(Debug, Clone)]
pub struct RasterizedGlyph {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub data: Rc<[u8]>,
    pub kind: GlyphKind,
}

/// Entrada do cache de layout: (texto, tamanho bits, peso,
/// largura máx. bits, hash da família, layout).
type LayoutCacheEntry = (String, u32, u16, u32, u64, Rc<TextLayout>);

/// Motor de texto: sistema de fontes + cache de rasterização.
pub struct TextEngine {
    font_system: FontSystem,
    swash: SwashCache,
    /// Inter embutida presente (família padrão do tema).
    has_inter: bool,
    /// Cache de layout indexado por hash de
    /// `(texto, tamanho, peso, largura máx., família)`. A chave é um
    /// hash (sem alocar `String` por chamada — o caminho quente do
    /// shell mede o mesmo rótulo todo quadro); a entrada guarda o
    /// texto original e a conferência de igualdade protege contra
    /// colisão de hash.
    layout_cache: HashMap<u64, LayoutCacheEntry>,
}

/// Subsets da Inter embutidos (b64 versionado; decodificado uma
/// vez ao criar o motor — nunca por quadro).
const INTER_B64: [&str; 3] = [
    include_str!("../assets/Inter-Regular.ttf.b64"),
    include_str!("../assets/Inter-Medium.ttf.b64"),
    include_str!("../assets/Inter-SemiBold.ttf.b64"),
];

/// Decodificador base64 mínimo (alfabeto padrão, ignora espaço).
fn decode_base64(text: &str) -> Vec<u8> {
    fn value(byte: u8) -> Option<u32> {
        match byte {
            b'A'..=b'Z' => Some((byte - b'A') as u32),
            b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
            b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for byte in text.bytes() {
        let Some(v) = value(byte) else { continue };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

impl TextEngine {
    /// Carrega as fontes do sistema + a Inter embutida do tema.
    /// Falha se nenhuma fonte for encontrada (ex.: sistema sem
    /// `fonts-*` e subset inválido).
    pub fn new() -> Result<Self> {
        let mut font_system = FontSystem::new();
        for encoded in INTER_B64 {
            font_system.db_mut().load_font_data(decode_base64(encoded));
        }
        let count = font_system.db().faces().count();
        if count == 0 {
            return Err(Error::Renderer(
                "nenhuma fonte encontrada (instale fonts-dejavu ou similar)".to_string(),
            ));
        }
        let mut engine = Self {
            font_system,
            swash: SwashCache::new(),
            has_inter: false,
            layout_cache: HashMap::new(),
        };
        engine.has_inter = engine.has_family("Inter");
        Ok(engine)
    }

    /// A Inter embutida carregou? (senão, sans do sistema)
    pub fn has_inter(&self) -> bool {
        self.has_inter
    }

    /// Quantas faces de fonte o sistema de fontes conhece.
    pub fn font_face_count(&self) -> usize {
        self.font_system.db().faces().count()
    }

    /// Carrega um arquivo de fonte extra (ex.: a fonte do relógio
    /// da tela de bloqueio, `PolvoClock.ttf` — ADR 0052) além das
    /// fontes do sistema. Depois disto, `layout_styled` com o nome
    /// da família encontra a fonte mesmo sem ela instalada no
    /// sistema. Erro se o arquivo não existir ou não for fonte.
    pub fn load_font_file(&mut self, path: &std::path::Path) -> Result<()> {
        self.font_system
            .db_mut()
            .load_font_file(path)
            .map_err(|e| Error::Renderer(format!("não carregou a fonte {path:?}: {e}")))
    }

    /// Carrega uma fonte de bytes em memória (a do relógio da
    /// trava vai embutida no binário do compositor — ADR
    /// 0052). Bytes que não são fonte são ignorados pelo
    /// fontdb; quem chama confere com `has_family`.
    pub fn load_font_data(&mut self, data: Vec<u8>) {
        self.font_system.db_mut().load_font_data(data);
    }

    /// A família existe entre as fontes conhecidas? (Para quem
    /// carrega fonte própria decidir o fallback sem adivinhar.)
    pub fn has_family(&self, family: &str) -> bool {
        self.font_system
            .db()
            .faces()
            .any(|face| face.families.iter().any(|(name, _)| name == family))
    }

    /// Quantas entradas de layout estão no cache.
    pub fn layout_cache_len(&self) -> usize {
        self.layout_cache.len()
    }

    /// Mede uma linha de texto: `(largura, altura da linha)` em px.
    /// `weight_bold` seleciona a variante negrito da família sans.
    pub fn measure(&mut self, text: &str, size_px: f32, weight_bold: bool) -> (f32, f32) {
        self.measure_styled(text, size_px, if weight_bold { 600 } else { 400 })
    }

    /// Mede com peso numérico (400/500/600 do tema).
    pub fn measure_styled(&mut self, text: &str, size_px: f32, weight: u16) -> (f32, f32) {
        if text.is_empty() || size_px <= 0.0 {
            return (0.0, 0.0);
        }
        let layout = self.layout_styled(text, size_px, weight, None, None);
        (layout.width, layout.height)
    }

    /// Faz o layout do texto (com quebra se `max_width` for dado) e
    /// rasteriza os glifos. O resultado é guardado em cache por
    /// `(texto, tamanho, peso, largura máx.)`.
    pub fn layout(
        &mut self,
        text: &str,
        size_px: f32,
        weight_bold: bool,
        max_width: Option<f32>,
    ) -> Rc<TextLayout> {
        let weight = if weight_bold { 600 } else { 400 };
        self.layout_styled(text, size_px, weight, None, max_width)
    }

    /// Layout com peso numérico (100–900) e família nomeada
    /// (`None` = sans do sistema). É o caminho do relógio da tela
    /// de bloqueio (família "Polvo Clock", peso 900 — ADR 0052);
    /// família desconhecida cai para a sans do sistema pelo
    /// casamento de fontes do cosmic-text, sem erro.
    pub fn layout_styled(
        &mut self,
        text: &str,
        size_px: f32,
        weight: u16,
        family: Option<&str>,
        max_width: Option<f32>,
    ) -> Rc<TextLayout> {
        let size_bits = size_px.to_bits();
        let width_bits = max_width.map_or(0, f32::to_bits);
        let family_hash = family.map_or(0, |f| fnv(f.as_bytes()));
        let mut h = fnv(text.as_bytes());
        h ^= size_bits as u64;
        h = h.wrapping_mul(0x100000001b3);
        h ^= weight as u64;
        h = h.wrapping_mul(0x100000001b3);
        h ^= width_bits as u64;
        h = h.wrapping_mul(0x100000001b3);
        h ^= family_hash;
        h = h.wrapping_mul(0x100000001b3);
        if let Some((cached_text, s, w, mw, fh, layout)) = self.layout_cache.get(&h) {
            if *cached_text == text
                && *s == size_bits
                && *w == weight
                && *mw == width_bits
                && *fh == family_hash
            {
                return Rc::clone(layout);
            }
            // Colisão de hash (praticamente impossível): trata como miss.
        }
        if self.layout_cache.len() >= LAYOUT_CACHE_CAP {
            self.layout_cache.clear();
        }
        let layout = Rc::new(self.layout_uncached(text, size_px, weight, family, max_width));
        self.layout_cache.insert(
            h,
            (
                text.to_string(),
                size_bits,
                weight,
                width_bits,
                family_hash,
                Rc::clone(&layout),
            ),
        );
        layout
    }

    fn layout_uncached(
        &mut self,
        text: &str,
        size_px: f32,
        weight: u16,
        family: Option<&str>,
        max_width: Option<f32>,
    ) -> TextLayout {
        if text.is_empty() || size_px <= 0.0 {
            return TextLayout {
                glyphs: Vec::new(),
                width: 0.0,
                height: 0.0,
            };
        }
        let metrics = Metrics::relative(size_px, 1.0);
        let mut buffer = Buffer::new(&mut self.font_system, metrics);
        let mut attrs = Attrs::new();
        attrs.family = match family {
            Some(name) => Family::Name(name),
            // Família padrão do tema: Inter embutida; sem ela,
            // a sans do sistema (fallback honesto).
            None if self.has_inter => Family::Name("Inter"),
            None => Family::SansSerif,
        };
        attrs.weight = Weight(weight);
        buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced);
        buffer.set_size(&mut self.font_system, max_width, None);
        buffer.shape_until_scroll(&mut self.font_system, false);

        let mut glyphs = Vec::new();
        let mut width: f32 = 0.0;
        let mut lines = 0usize;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            lines += 1;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, 0.0), 1.0);
                let Some(image) = self
                    .swash
                    .get_image(&mut self.font_system, physical.cache_key)
                    .clone()
                else {
                    continue;
                };
                // Glifos de espaço/control têm bitmap vazio: pular.
                if image.placement.width == 0 || image.placement.height == 0 {
                    continue;
                }
                let (data, kind) = match image.content {
                    SwashContent::Mask => (Rc::from(image.data.as_slice()), GlyphKind::Mask),
                    SwashContent::Color => (Rc::from(image.data.as_slice()), GlyphKind::Color),
                    // Máscara subpixel: o cosmic-text não a usa sem
                    // `fontdb` com LCD; se aparecer, trata como Mask
                    // (os bytes são alfa por canal e o blit tinge).
                    SwashContent::SubpixelMask => {
                        (Rc::from(image.data.as_slice()), GlyphKind::Mask)
                    }
                };
                glyphs.push(PlacedGlyph {
                    x: physical.x + image.placement.left,
                    y: run.line_y as i32 + physical.y - image.placement.top,
                    width: image.placement.width,
                    height: image.placement.height,
                    data,
                    kind,
                    cache_key: physical.cache_key,
                });
            }
        }
        // `line_w` pode ser 0 para texto só com espaços; nesse caso a
        // largura medida vem do avanço dos glifos (0 aqui é correto).
        let line_height = metrics.line_height;
        TextLayout {
            glyphs,
            width,
            height: line_height * lines.max(1) as f32,
        }
    }

    /// Rasteriza um único glifo (para o atlas do GLES): devolve o
    /// bitmap e o deslocamento relativo à origem do glifo.
    /// `cache_key` vem de `PlacedGlyph` — este método existe para
    /// backends que precisam do bitmap cru; o `layout` já o inclui.
    pub fn rasterize(&mut self, cache_key: CacheKey) -> Option<RasterizedGlyph> {
        let image = self
            .swash
            .get_image(&mut self.font_system, cache_key)
            .clone()?;
        if image.placement.width == 0 || image.placement.height == 0 {
            return None;
        }
        let (data, kind) = match image.content {
            SwashContent::Mask | SwashContent::SubpixelMask => {
                (Rc::from(image.data.as_slice()), GlyphKind::Mask)
            }
            SwashContent::Color => (Rc::from(image.data.as_slice()), GlyphKind::Color),
        };
        Some(RasterizedGlyph {
            left: image.placement.left,
            top: image.placement.top,
            width: image.placement.width,
            height: image.placement.height,
            data,
            kind,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> TextEngine {
        TextEngine::new().expect("fonte do sistema (DejaVu) presente neste host")
    }

    #[test]
    fn embedded_inter_loads_with_three_weights() {
        let mut e = engine();
        assert!(e.has_inter(), "subset da Inter não carregou");
        // Pesos 400/500/600 medem (e o 600 é mais largo que o 400
        // no mesmo texto — faces distintas de verdade).
        let (w400, _) = e.measure_styled("Atividades", 13.0, 400);
        let (w500, _) = e.measure_styled("Atividades", 13.0, 500);
        let (w600, _) = e.measure_styled("Atividades", 13.0, 600);
        assert!(w400 > 0.0 && w500 > 0.0 && w600 > 0.0);
        assert!(w600 >= w400, "600 ({w600}) deveria ser >= 400 ({w400})");
        // Acento do subset latino desenha.
        let layout = e.layout_styled("Configurações · çãõ", 14.0, 500, None, None);
        assert!(!layout.glyphs.is_empty());
    }

    #[test]
    fn loads_system_fonts() {
        let e = engine();
        assert!(e.font_face_count() > 0);
    }

    #[test]
    fn measure_is_positive_and_deterministic() {
        let mut e = engine();
        let (w1, h1) = e.measure("Atividades", 16.0, false);
        let (w2, h2) = e.measure("Atividades", 16.0, false);
        assert!(w1 > 0.0 && h1 > 0.0);
        assert_eq!((w1, h1), (w2, h2));
        // Maior tamanho -> maior largura e altura.
        let (w3, h3) = e.measure("Atividades", 32.0, false);
        assert!(w3 > w1 && h3 > h1);
        // Texto maior -> largura maior.
        let (w4, _) = e.measure("Atividades e Aplicativos", 16.0, false);
        assert!(w4 > w1);
        // Vazio -> zero.
        assert_eq!(e.measure("", 16.0, false), (0.0, 0.0));
        assert_eq!(e.measure("x", 0.0, false), (0.0, 0.0));
    }

    #[test]
    fn bold_is_wider_than_regular() {
        let mut e = engine();
        let (wr, _) = e.measure("Aplicativos", 16.0, false);
        let (wb, _) = e.measure("Aplicativos", 16.0, true);
        assert!(
            wb >= wr,
            "negrito não deveria ser mais estreito: {wb} < {wr}"
        );
    }

    #[test]
    fn layout_produces_visible_glyphs() {
        let mut e = engine();
        let layout = e.layout("Olá, Polvo!", 16.0, false, None);
        assert!(!layout.glyphs.is_empty());
        assert!(layout.width > 0.0);
        // Algum glifo tem pixels não transparentes.
        let any_opaque = layout.glyphs.iter().any(|g| match g.kind {
            GlyphKind::Mask => g.data.iter().any(|&a| a > 0),
            GlyphKind::Color => g.data.iter().any(|&b| b > 0),
        });
        assert!(any_opaque);
        // Glifos dentro da caixa do texto.
        for g in &layout.glyphs {
            assert!(g.x >= -2 && (g.x as f32) < layout.width + 2.0);
            assert!(g.y >= -2 && (g.y as f32) < layout.height + 2.0);
        }
    }

    #[test]
    fn layout_cache_returns_same_allocation() {
        let mut e = engine();
        let a = e.layout("Configurações", 14.0, false, None);
        let b = e.layout("Configurações", 14.0, false, None);
        assert!(Rc::ptr_eq(&a, &b));
        assert_eq!(e.layout_cache_len(), 1);
    }

    /// Base64 mínimo para o teste da fonte (o decoder de
    /// verdade é o do build.rs do compositor).
    fn decode_base64(text: &str) -> Vec<u8> {
        fn value(byte: u8) -> Option<u32> {
            match byte {
                b'A'..=b'Z' => Some((byte - b'A') as u32),
                b'a'..=b'z' => Some((byte - b'a' + 26) as u32),
                b'0'..=b'9' => Some((byte - b'0' + 52) as u32),
                b'+' => Some(62),
                b'/' => Some(63),
                _ => None,
            }
        }
        let mut out = Vec::new();
        let (mut acc, mut bits) = (0u32, 0);
        for byte in text.bytes() {
            if byte == b'=' {
                break;
            }
            let Some(v) = value(byte) else { continue };
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        out
    }

    #[test]
    fn clock_font_loads_and_renders_digits() {
        // A fonte do relógio da tela de bloqueio (ADR 0052):
        // subset só-dígitos em assets/fonts, família "Polvo Clock".
        let mut e = engine();
        // A forma versionada é o .b64 (texto); o build.rs do
        // compositor decodifica e embute. Aqui o teste
        // decodifica igual e carrega de memória.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/PolvoClock.ttf.b64");
        let encoded = std::fs::read_to_string(&path).expect("lê PolvoClock.ttf.b64");
        e.load_font_data(decode_base64(&encoded));
        assert!(e.has_family("Polvo Clock"));
        let layout = e.layout_styled("23", 200.0, 900, Some("Polvo Clock"), None);
        assert_eq!(layout.glyphs.len(), 2);
        assert!(layout.width > 0.0);
        // Condensada pesada: avanço de dígito ~0,586em (medido),
        // dois dígitos a 200px ≈ 234px.
        assert!(
            layout.width > 200.0 && layout.width < 250.0,
            "largura {}",
            layout.width
        );
        // Arquivo inexistente é erro, não silêncio.
        assert!(e
            .load_font_file(std::path::Path::new("/não/existe.ttf"))
            .is_err());
    }

    #[test]
    fn wrapped_layout_breaks_lines() {
        let mut e = engine();
        let single = e.layout("Aplicativos Configurações Rede", 16.0, false, None);
        let wrapped = e.layout("Aplicativos Configurações Rede", 16.0, false, Some(80.0));
        assert!(
            wrapped.height > single.height,
            "quebra deveria criar mais linhas"
        );
        assert!(wrapped.width <= 80.0 + 1.0);
    }
}
