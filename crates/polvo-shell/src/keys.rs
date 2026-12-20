//! Teclado: keycodes evdev → teclas do shell.
//!
//! Os eventos de teclado do `polvo-wayland` chegam como keycode
//! evdev (linux/input-event-codes.h, conferido neste host). A
//! tradução para caractere é por tabela própria (layout US para
//! letras/dígitos/pontuação; modificadores rastreados) quando não
//! há keymap — e por **xkbcommon** (Fase 5, ver ADR 0010) quando o
//! compositor enviou o keymap: aí o layout real vale (ABNT2, dead
//! keys, `ç`). Sem keymap ou com keymap inválido, cai para a
//! tabela US — nunca quebra a digitação por falta de xkb.

use xkbcommon::xkb::{self, Keysym};

/// Tecla traduzida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Escape,
    Enter,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Function(u8),
    Super,
    Unknown,
}

/// Modificadores rastreados (para atalhos futuros).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub super_: bool,
}

impl Modifiers {
    pub fn any(&self) -> bool {
        self.shift || self.ctrl || self.alt || self.super_
    }
}

const KEY_ESC: u32 = 1;
const KEY_BACKSPACE: u32 = 14;
const KEY_TAB: u32 = 15;
const KEY_ENTER: u32 = 28;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_LEFTALT: u32 = 56;
const KEY_SPACE: u32 = 57;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_HOME: u32 = 102;
const KEY_UP: u32 = 103;
const KEY_PAGEUP: u32 = 104;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const KEY_END: u32 = 107;
const KEY_DOWN: u32 = 108;
const KEY_PAGEDOWN: u32 = 109;
const KEY_DELETE: u32 = 111;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;

/// Tradutor com estado de modificadores.
#[derive(Debug, Default)]
pub struct KeyTranslator {
    modifiers: Modifiers,
    xkb: XkbTranslator,
}

impl KeyTranslator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Instala o keymap do compositor (string XKB v1, vinda do
    /// evento `Keymap` do `wl_keyboard`). `false` = keymap
    /// inválido; o tradutor continua na tabela US.
    pub fn set_keymap(&mut self, keymap: &str) -> bool {
        self.xkb.set_keymap(keymap)
    }

    /// Atualiza as máscaras de modificadores do xkb (evento
    /// `Modifiers` do `wl_keyboard`).
    pub fn update_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        self.xkb.update_modifiers(depressed, latched, locked, group);
    }

    /// Há keymap xkb ativo?
    pub fn has_keymap(&self) -> bool {
        self.xkb.has_keymap()
    }

    /// Alimenta um evento evdev (`keycode`, `pressed`). Retorna a
    /// tecla no pressionar; no soltar, atualiza modificadores e
    /// retorna `None`.
    ///
    /// O estado xkb é alimentado com o próprio evento
    /// (`update_key`) — é ele que sabe que o Shift está seguro
    /// quando a próxima tecla chega, sem depender da ordem do
    /// evento `Modifiers` do compositor (que também atualiza o
    /// estado, com as máscaras absolutas).
    pub fn feed(&mut self, keycode: u32, pressed: bool) -> Option<Key> {
        self.xkb.update_key(
            keycode,
            if pressed {
                xkb::KeyDirection::Down
            } else {
                xkb::KeyDirection::Up
            },
        );
        match keycode {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => {
                self.modifiers.shift = pressed;
                return None;
            }
            KEY_LEFTCTRL | KEY_RIGHTCTRL => {
                self.modifiers.ctrl = pressed;
                return None;
            }
            KEY_LEFTALT | KEY_RIGHTALT => {
                self.modifiers.alt = pressed;
                return None;
            }
            KEY_LEFTMETA | KEY_RIGHTMETA => {
                self.modifiers.super_ = pressed;
                return if pressed { Some(Key::Super) } else { None };
            }
            _ => {}
        }
        if !pressed {
            return None;
        }
        // Com keymap xkb, a tradução é dele (layout real, dead
        // keys): `None` significa "nada a digitar ainda" (tecla
        // morta aguardando composição) e NÃO cai no fallback.
        // Sem keymap, a tabela US da Fase 4.
        if self.xkb.has_keymap() {
            return self.xkb.translate(keycode);
        }
        Some(translate(keycode, self.modifiers.shift))
    }
}

/// Tradutor por xkbcommon (layout real do compositor).
///
/// O keymap vem do compositor como string XKB v1 (evento `Keymap`
/// do `wl_keyboard`); o estado é atualizado com as máscaras do
/// evento `Modifiers`. Keycode evdev + 8 (convenção xkb).
///
/// Dead keys NÃO são compostas pelo `key_get_utf8` (ele devolve
/// string vazia para a tecla morta e o caractere puro para a
/// seguinte) — a composição é do **compose state** do xkbcommon
/// (`xkb::compose::State`, tabela do locale): a tecla morta
/// alimenta a sequência (`Composing`, nada a digitar) e a tecla
/// seguinte completa (`Composed`, ex.: `´` + `a` → `á`).
///
/// `Keymap`/`State` do xkbcommon não implementam `Debug`; o
/// `Debug` manual mostra só se há keymap.
#[derive(Default)]
pub struct XkbTranslator {
    keymap: Option<xkb::Keymap>,
    state: Option<xkb::State>,
    compose: Option<xkb::compose::State>,
}

impl std::fmt::Debug for XkbTranslator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XkbTranslator")
            .field("has_keymap", &self.has_keymap())
            .field("has_compose", &self.compose.is_some())
            .finish()
    }
}

impl XkbTranslator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_keymap(&self) -> bool {
        self.state.is_some()
    }

    /// (Re)cria o estado a partir da string do keymap.
    /// `false` quando a string não compila (mantém o estado
    /// anterior, se houver).
    pub fn set_keymap(&mut self, keymap_str: &str) -> bool {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let Some(keymap) = xkb::Keymap::new_from_string(
            &context,
            keymap_str.to_string(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        ) else {
            return false;
        };
        let state = xkb::State::new(&keymap);
        self.compose = compose_state(&context);
        self.keymap = Some(keymap);
        self.state = Some(state);
        true
    }

    /// Máscaras do evento `Modifiers` do `wl_keyboard`.
    pub fn update_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(state) = self.state.as_mut() {
            state.update_mask(depressed, latched, locked, 0, 0, group);
        }
    }

    /// Alimenta o estado xkb com um evento de tecla (para ele
    /// acompanhar modificadores e composição). Sem keymap, não
    /// faz nada.
    pub fn update_key(&mut self, keycode: u32, direction: xkb::KeyDirection) {
        if let Some(state) = self.state.as_mut() {
            state.update_key(xkb::Keycode::new(keycode + 8), direction);
        }
    }

    /// Traduz um keycode evdev para `Key` via xkb. `None` sem
    /// keymap, com dead key aguardando composição ou com tecla
    /// sem símbolo — o chamador usa o fallback (tabela US).
    pub fn translate(&mut self, keycode: u32) -> Option<Key> {
        let code = xkb::Keycode::new(keycode + 8);
        let sym = self.state.as_ref()?.key_get_one_sym(code);
        match sym {
            Keysym::Escape => return Some(Key::Escape),
            Keysym::Return => return Some(Key::Enter),
            Keysym::Tab => return Some(Key::Tab),
            Keysym::BackSpace => return Some(Key::Backspace),
            Keysym::Delete => return Some(Key::Delete),
            Keysym::Up => return Some(Key::Up),
            Keysym::Down => return Some(Key::Down),
            Keysym::Left => return Some(Key::Left),
            Keysym::Right => return Some(Key::Right),
            Keysym::Home => return Some(Key::Home),
            Keysym::End => return Some(Key::End),
            Keysym::Page_Up => return Some(Key::PageUp),
            Keysym::Page_Down => return Some(Key::PageDown),
            _ => {}
        }
        // Teclas de função F1–F12 (keysyms consecutivos 0xffbe..0xffc9).
        if (Keysym::F1..=Keysym::F12).contains(&sym) {
            let raw: u32 = sym.into();
            return Some(Key::Function((raw - 0xffbe + 1) as u8));
        }
        // Composição de dead keys pelo compose state (antes do
        // `key_get_utf8`, que não compõe).
        if let Some(compose) = self.compose.as_mut() {
            let _ = compose.feed(sym);
            match compose.status() {
                xkb::compose::Status::Composed => {
                    let text = compose.utf8().unwrap_or_default();
                    let mut chars = text.chars();
                    return match (chars.next(), chars.next()) {
                        (Some(c), None) => Some(Key::Char(c)),
                        _ => None,
                    };
                }
                xkb::compose::Status::Composing => return None,
                xkb::compose::Status::Cancelled => compose.reset(),
                xkb::compose::Status::Nothing => {}
            }
        }
        let state = self.state.as_ref()?;
        let text = state.key_get_utf8(code);
        let mut chars = text.chars();
        match (chars.next(), chars.next()) {
            (Some(c), None) => Some(Key::Char(c)),
            _ => None,
        }
    }
}

/// Tabela de compose do locale do processo (para dead keys).
/// Tenta `LC_ALL`, `LC_CTYPE`, `LANG` e, sem locale, o
/// `en_US.UTF-8` (arquivo Compose padrão, presente no Debian e
/// no Ubuntu). `None` sem arquivo Compose — aí as dead keys não
/// compõem (a tecla morta vira `None`, a seguinte sai pura).
fn compose_state(context: &xkb::Context) -> Option<xkb::compose::State> {
    let locale = std::env::var("LC_ALL")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("LC_CTYPE").ok().filter(|s| !s.is_empty()))
        .or_else(|| std::env::var("LANG").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "en_US.UTF-8".to_string());
    let table = xkb::compose::Table::new_from_locale(
        context,
        std::ffi::OsStr::new(&locale),
        xkb::compose::COMPILE_NO_FLAGS,
    )
    .ok()?;
    Some(xkb::compose::State::new(
        &table,
        xkb::compose::STATE_NO_FLAGS,
    ))
}

/// Tradução sem estado (só keycode + shift).
pub fn translate(keycode: u32, shift: bool) -> Key {
    match keycode {
        KEY_ESC => Key::Escape,
        KEY_ENTER => Key::Enter,
        KEY_TAB => Key::Tab,
        KEY_BACKSPACE => Key::Backspace,
        KEY_DELETE => Key::Delete,
        KEY_UP => Key::Up,
        KEY_DOWN => Key::Down,
        KEY_LEFT => Key::Left,
        KEY_RIGHT => Key::Right,
        KEY_HOME => Key::Home,
        KEY_END => Key::End,
        KEY_PAGEUP => Key::PageUp,
        KEY_PAGEDOWN => Key::PageDown,
        KEY_SPACE => Key::Char(' '),
        59..=68 => Key::Function((keycode - 58) as u8),
        87 => Key::Function(11),
        88 => Key::Function(12),
        _ => match char_for(keycode, shift) {
            Some(c) => Key::Char(c),
            None => Key::Unknown,
        },
    }
}

/// Letra/dígito/pontuação (layout US). `None` fora da tabela.
fn char_for(keycode: u32, shift: bool) -> Option<char> {
    let (lower, upper): (char, char) = match keycode {
        30 => ('a', 'A'),
        48 => ('b', 'B'),
        46 => ('c', 'C'),
        32 => ('d', 'D'),
        18 => ('e', 'E'),
        33 => ('f', 'F'),
        34 => ('g', 'G'),
        35 => ('h', 'H'),
        23 => ('i', 'I'),
        36 => ('j', 'J'),
        37 => ('k', 'K'),
        38 => ('l', 'L'),
        50 => ('m', 'M'),
        49 => ('n', 'N'),
        24 => ('o', 'O'),
        25 => ('p', 'P'),
        16 => ('q', 'Q'),
        19 => ('r', 'R'),
        31 => ('s', 'S'),
        20 => ('t', 'T'),
        22 => ('u', 'U'),
        47 => ('v', 'V'),
        44 => ('w', 'W'),
        45 => ('x', 'X'),
        21 => ('y', 'Y'),
        17 => ('z', 'Z'),
        2 => ('1', '!'),
        3 => ('2', '@'),
        4 => ('3', '#'),
        5 => ('4', '$'),
        6 => ('5', '%'),
        7 => ('6', '^'),
        8 => ('7', '&'),
        9 => ('8', '*'),
        10 => ('9', '('),
        11 => ('0', ')'),
        12 => ('-', '_'),
        13 => ('=', '+'),
        26 => ('[', '{'),
        27 => (']', '}'),
        39 => (';', ':'),
        40 => ('\'', '"'),
        41 => ('`', '~'),
        43 => ('\\', '|'),
        51 => (',', '<'),
        52 => ('.', '>'),
        53 => ('/', '?'),
        _ => return None,
    };
    Some(if shift { upper } else { lower })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_and_shift() {
        let mut t = KeyTranslator::new();
        assert_eq!(t.feed(30, true), Some(Key::Char('a'))); // KEY_A
        assert_eq!(t.feed(42, true), None); // shift pressionado
        assert!(t.modifiers().shift);
        assert_eq!(t.feed(30, true), Some(Key::Char('A')));
        assert_eq!(t.feed(42, false), None);
        assert!(!t.modifiers().shift);
        assert_eq!(t.feed(30, true), Some(Key::Char('a')));
    }

    #[test]
    fn special_keys() {
        assert_eq!(translate(1, false), Key::Escape);
        assert_eq!(translate(28, false), Key::Enter);
        assert_eq!(translate(15, false), Key::Tab);
        assert_eq!(translate(14, false), Key::Backspace);
        assert_eq!(translate(111, false), Key::Delete);
        assert_eq!(translate(103, false), Key::Up);
        assert_eq!(translate(108, false), Key::Down);
        assert_eq!(translate(105, false), Key::Left);
        assert_eq!(translate(106, false), Key::Right);
        assert_eq!(translate(59, false), Key::Function(1));
        assert_eq!(translate(87, false), Key::Function(11));
        assert_eq!(translate(88, false), Key::Function(12));
        assert_eq!(translate(57, false), Key::Char(' '));
    }

    #[test]
    fn digits_and_punctuation_with_shift() {
        assert_eq!(translate(2, false), Key::Char('1'));
        assert_eq!(translate(2, true), Key::Char('!'));
        assert_eq!(translate(3, true), Key::Char('@'));
        assert_eq!(translate(12, false), Key::Char('-'));
        assert_eq!(translate(12, true), Key::Char('_'));
        assert_eq!(translate(53, false), Key::Char('/'));
        assert_eq!(translate(53, true), Key::Char('?'));
    }

    #[test]
    fn release_produces_nothing() {
        let mut t = KeyTranslator::new();
        assert_eq!(t.feed(30, false), None);
        assert_eq!(t.feed(28, false), None);
    }

    #[test]
    fn unknown_keycode_is_unknown_not_panic() {
        assert_eq!(translate(999, false), Key::Unknown);
        // KEY_CAPSLOCK (58) não está na tabela: Unknown honesto.
        assert_eq!(translate(58, false), Key::Unknown);
    }

    #[test]
    fn super_key_reports_and_tracks() {
        let mut t = KeyTranslator::new();
        assert_eq!(t.feed(125, true), Some(Key::Super));
        assert!(t.modifiers().super_);
        assert_eq!(t.feed(125, false), None);
        assert!(!t.modifiers().super_);
    }

    /// Monta um keymap real a partir dos dados xkb do sistema
    /// (`/usr/share/X11/xkb`). `None` sem os dados instalados.
    fn keymap_from_names(layout: &str, variant: &str) -> Option<xkbcommon::xkb::Keymap> {
        let ctx = xkbcommon::xkb::Context::new(xkbcommon::xkb::CONTEXT_NO_FLAGS);
        xkbcommon::xkb::Keymap::new_from_names(
            &ctx,
            "evdev",
            "pc105",
            layout,
            variant,
            None,
            xkbcommon::xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
    }

    #[test]
    fn xkb_us_layout_translates() {
        let Some(keymap) = keymap_from_names("us", "") else {
            eprintln!("SKIP: sem dados xkb para o layout us");
            return;
        };
        let mut t = KeyTranslator::new();
        // Converte o keymap compilado de volta para string (é o
        // formato que o compositor envia no evento Keymap).
        let keymap_str = keymap.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
        assert!(t.set_keymap(&keymap_str));
        assert!(t.has_keymap());
        assert_eq!(t.feed(30, true), Some(Key::Char('a'))); // KEY_A
        assert_eq!(t.feed(16, true), Some(Key::Char('q'))); // KEY_Q
        assert_eq!(t.feed(1, true), Some(Key::Escape));
        assert_eq!(t.feed(28, true), Some(Key::Enter));
    }

    #[test]
    fn xkb_abnt2_translates_cedilla_and_dead_keys() {
        let Some(keymap) = keymap_from_names("br", "abnt2") else {
            eprintln!("SKIP: sem dados xkb para o layout br/abnt2");
            return;
        };
        let mut t = KeyTranslator::new();
        let keymap_str = keymap.get_as_string(xkbcommon::xkb::KEYMAP_FORMAT_TEXT_V1);
        assert!(t.set_keymap(&keymap_str));
        // <AC10> = evdev 39: `ç` no ABNT2 (a tabela US diria ';').
        assert_eq!(t.feed(39, true), Some(Key::Char('ç')));
        // Shift + <AC10> = `Ç`.
        assert_eq!(t.feed(42, true), None); // shift
        assert_eq!(t.feed(39, true), Some(Key::Char('Ç')));
        assert_eq!(t.feed(42, false), None);
        // <AD11> = evdev 26: dead acute; sozinho não digita nada.
        assert_eq!(t.feed(26, true), None);
        // Dead acute + `a` = `á` (composição do xkb).
        assert_eq!(t.feed(30, true), Some(Key::Char('á')));
    }

    #[test]
    fn xkb_invalid_keymap_falls_back_to_us_table() {
        let mut t = KeyTranslator::new();
        assert!(!t.set_keymap("isto não é um keymap"));
        assert!(!t.has_keymap());
        assert_eq!(t.feed(30, true), Some(Key::Char('a')));
    }
}
