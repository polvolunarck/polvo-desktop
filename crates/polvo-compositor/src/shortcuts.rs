//! Atalhos de teclado do compositor — configuráveis via
//! `polvo-config` (seção `[shortcuts]` do TOML), sem
//! hardcode espalhado pelo servidor.
//!
//! Formato de cada atalho: modificadores + tecla, separados
//! por `+`, sem distinção de maiúsculas — `"Alt+Tab"`,
//! `"Super+Left"`, `"Ctrl+Alt+Backspace"`, `"Alt+F4"`.
//! Modificadores: `Ctrl`/`Control`, `Alt`, `Shift`,
//! `Super`/`Logo`/`Meta`. Teclas: letras, dígitos, `Tab`,
//! `Escape`, `Return`/`Enter`, `Space`, `Backspace`,
//! `Left`/`Right`/`Up`/`Down`, `F1`–`F12` e as demais da
//! tabela em `key_code`. String vazia desliga o atalho.
//! Atalho inválido ou duplicado NÃO derruba a sessão: é
//! ignorado com aviso no log (config quebrada tem de
//! aparecer, não travar o login) e os demais continuam.
//!
//! O casamento é exato nos modificadores: `Alt+Tab` não
//! dispara com Shift também pressionado (esse é o
//! `Alt+Shift+Tab`), e vice-versa — o mesmo critério do
//! GNOME. Os keycodes são evdev, como em `input.rs`.

use polvo_config::ShortcutsConfig;

use crate::input::Modifiers;

/// Ação de um atalho do compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutAction {
    /// Encerrar a sessão (volta ao greeter).
    Exit,
    /// Trocar de janela (Alt+Tab; `backward` = sentido
    /// inverso, Alt+Shift+Tab).
    SwitchWindow {
        /// Sentido inverso na lista de janelas recentes.
        backward: bool,
    },
    /// Fechar a janela focada (pede o fecho ao cliente).
    CloseWindow,
    /// Encaixar a janela focada na metade esquerda.
    SnapLeft,
    /// Encaixar a janela focada na metade direita.
    SnapRight,
    /// Maximizar a janela focada.
    Maximize,
    /// Restaurar a janela focada (se maximizada/encaixada)
    /// ou minimizá-la (se flutuante) — o Super+Down do GNOME.
    RestoreOrMinimize,
    /// Ir para o workspace de índice 1–9 na saída focada.
    Workspace(u8),
    /// Workspace anterior na mesma saída.
    WorkspacePrevious,
    /// Workspace seguinte na mesma saída.
    WorkspaceNext,
    /// Mover a janela focada ao workspace de índice 1–9,
    /// seguindo-a (Super+Shift+1..9 — ADR 0050).
    MoveWindowToWorkspace(u8),
    /// Mover a janela focada ao workspace anterior, seguindo.
    MoveWindowPrevious,
    /// Mover a janela focada ao workspace seguinte, seguindo.
    MoveWindowNext,
    /// Travar a tela (Super+L — tela de bloqueio com o
    /// relógio, ADR 0052).
    Lock,
}

/// Toque em Super (pressionar e soltar sem outra tecla nem
/// clique no meio) alterna o overview — a máquina de estado
/// pura, testável sem servidor (ADR 0050). Qualquer outra
/// tecla pressionada com o Super segurado cancela o toque
/// (é um atalho Super+X, não um toque); clique do ponteiro
/// também cancela (Super+clique não é toque).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SuperTap {
    /// Super pressionado sozinho, ainda candidato a toque.
    candidate: bool,
}

impl SuperTap {
    /// Tecla pressionada. `is_super` = é o Super/Logo (um
    /// dos lados); `other_keys_down` = já havia outra tecla
    /// pressionada antes desta.
    pub fn key_pressed(&mut self, is_super: bool, other_keys_down: bool) {
        if is_super {
            // Segundo Super (outro lado) com o primeiro
            // segurado continua candidato; Super com outra
            // tecla já segurada, não.
            if !other_keys_down {
                self.candidate = true;
            }
        } else {
            self.candidate = false;
        }
    }

    /// Clique do ponteiro cancela o toque.
    pub fn pointer_button(&mut self) {
        self.candidate = false;
    }

    /// Super solto: `true` se foi um toque (alternar o
    /// overview). Consome o candidato.
    pub fn super_released(&mut self) -> bool {
        std::mem::take(&mut self.candidate)
    }
}

/// Um atalho resolvido: modificadores exatos + keycode evdev.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Binding {
    modifiers: Modifiers,
    code: u32,
    action: ShortcutAction,
}

/// Mapa de atalhos resolvido da config. Consulta é varredura
/// linear sobre ~20 entradas, só em tecla pressionada — sem
/// alocação e sem custo no caminho de renderização.
#[derive(Debug, Clone, Default)]
pub struct ShortcutMap {
    bindings: Vec<Binding>,
    /// Toque em Super alterna o overview (config
    /// `overview_tap`).
    overview_tap: bool,
}

impl ShortcutMap {
    /// Resolve os atalhos da config. Devolve o mapa e os
    /// avisos (atalho inválido/duplicado ignorado) para quem
    /// chama registrar no log.
    pub fn from_config(config: &ShortcutsConfig) -> (Self, Vec<String>) {
        let mut map = ShortcutMap::default();
        let mut warnings = Vec::new();
        let mut add = |text: &str, action: ShortcutAction, warnings: &mut Vec<String>| {
            if text.trim().is_empty() {
                return; // desligado de propósito
            }
            match parse_binding(text) {
                Ok((modifiers, code)) => {
                    if map
                        .bindings
                        .iter()
                        .any(|b| b.modifiers == modifiers && b.code == code)
                    {
                        warnings.push(format!(
                            "atalho duplicado ignorado: {text:?} (já ligado a outra ação)"
                        ));
                    } else {
                        map.bindings.push(Binding {
                            modifiers,
                            code,
                            action,
                        });
                    }
                }
                Err(e) => warnings.push(format!("atalho inválido ignorado: {text:?} ({e})")),
            }
        };
        for text in &config.exit {
            add(text, ShortcutAction::Exit, &mut warnings);
        }
        add(
            &config.switch_window,
            ShortcutAction::SwitchWindow { backward: false },
            &mut warnings,
        );
        add(
            &config.switch_window_backward,
            ShortcutAction::SwitchWindow { backward: true },
            &mut warnings,
        );
        add(
            &config.close_window,
            ShortcutAction::CloseWindow,
            &mut warnings,
        );
        add(&config.snap_left, ShortcutAction::SnapLeft, &mut warnings);
        add(&config.snap_right, ShortcutAction::SnapRight, &mut warnings);
        add(&config.maximize, ShortcutAction::Maximize, &mut warnings);
        add(
            &config.restore_or_minimize,
            ShortcutAction::RestoreOrMinimize,
            &mut warnings,
        );
        // Super+1..9: o prefixo é configurável, os dígitos
        // são fixos (é o que o usuário espera do GNOME).
        if !config.workspace_prefix.trim().is_empty() {
            for index in 1..=9u8 {
                let text = format!("{}+{index}", config.workspace_prefix.trim());
                add(&text, ShortcutAction::Workspace(index), &mut warnings);
            }
        }
        add(
            &config.workspace_previous,
            ShortcutAction::WorkspacePrevious,
            &mut warnings,
        );
        add(
            &config.workspace_next,
            ShortcutAction::WorkspaceNext,
            &mut warnings,
        );
        if !config.move_window_prefix.trim().is_empty() {
            for index in 1..=9u8 {
                let text = format!("{}+{index}", config.move_window_prefix.trim());
                add(
                    &text,
                    ShortcutAction::MoveWindowToWorkspace(index),
                    &mut warnings,
                );
            }
        }
        add(
            &config.move_window_previous,
            ShortcutAction::MoveWindowPrevious,
            &mut warnings,
        );
        add(
            &config.move_window_next,
            ShortcutAction::MoveWindowNext,
            &mut warnings,
        );
        add(&config.lock, ShortcutAction::Lock, &mut warnings);
        map.overview_tap = config.overview_tap;
        (map, warnings)
    }

    /// Mapa com os padrões (a config padrão do `polvo-config`).
    pub fn defaults() -> Self {
        Self::from_config(&ShortcutsConfig::default()).0
    }

    /// A ação ligada a esta tecla com estes modificadores
    /// exatos, se houver.
    pub fn action_for(&self, code: u32, modifiers: Modifiers) -> Option<ShortcutAction> {
        self.bindings
            .iter()
            .find(|b| b.code == code && b.modifiers == modifiers)
            .map(|b| b.action)
    }

    /// Toque em Super alterna o overview?
    pub fn overview_tap(&self) -> bool {
        self.overview_tap
    }

    /// Quantos atalhos resolvidos (para log/teste).
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Sem atalho nenhum?
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}

/// Parse de `"Mod+Mod+Tecla"`. Erro descreve o pedaço
/// desconhecido — vai para o log, nunca é silencioso.
pub fn parse_binding(text: &str) -> Result<(Modifiers, u32), String> {
    let mut modifiers = Modifiers::default();
    let parts: Vec<&str> = text.split('+').map(str::trim).collect();
    let (key, mods) = parts
        .split_last()
        .ok_or_else(|| "atalho vazio".to_string())?;
    for part in mods {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.ctrl = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "super" | "logo" | "meta" | "win" => modifiers.logo = true,
            other => return Err(format!("modificador desconhecido: {other:?}")),
        }
    }
    let code = key_code(key).ok_or_else(|| format!("tecla desconhecida: {key:?}"))?;
    Ok((modifiers, code))
}

/// Keycode evdev pelo nome da tecla (sem distinção de
/// maiúsculas). Letras e dígitos seguem o layout físico
/// evdev (a posição da tecla, não o caractere do layout —
/// ABNT2 incluso: o `ç` físico é a posição do `;` US).
pub fn key_code(name: &str) -> Option<u32> {
    let lower = name.to_ascii_lowercase();
    // Letras: fileiras do teclado físico (evdev).
    let letter = match lower.as_str() {
        "q" => 16,
        "w" => 17,
        "e" => 18,
        "r" => 19,
        "t" => 20,
        "y" => 21,
        "u" => 22,
        "i" => 23,
        "o" => 24,
        "p" => 25,
        "a" => 30,
        "s" => 31,
        "d" => 32,
        "f" => 33,
        "g" => 34,
        "h" => 35,
        "j" => 36,
        "k" => 37,
        "l" => 38,
        "z" => 44,
        "x" => 45,
        "c" => 46,
        "v" => 47,
        "b" => 48,
        "n" => 49,
        "m" => 50,
        _ => 0,
    };
    if letter != 0 {
        return Some(letter);
    }
    // Dígitos da fileira superior: 1=2, 2=3, ..., 9=10, 0=11.
    if lower.len() == 1 {
        if let Some(digit) = lower.chars().next().and_then(|c| c.to_digit(10)) {
            return Some(if digit == 0 { 11 } else { digit + 1 });
        }
    }
    // F1–F10 = 59–68, F11 = 87, F12 = 88.
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            return match n {
                1..=10 => Some(58 + n),
                11 => Some(87),
                12 => Some(88),
                _ => None,
            };
        }
    }
    match lower.as_str() {
        "escape" | "esc" => Some(1),
        "backspace" => Some(14),
        "tab" => Some(15),
        "return" | "enter" => Some(28),
        "space" => Some(57),
        "home" => Some(102),
        "up" => Some(103),
        "pageup" | "page_up" | "prior" => Some(104),
        "left" => Some(105),
        "right" => Some(106),
        "end" => Some(107),
        "down" => Some(108),
        "pagedown" | "page_down" | "next" => Some(109),
        "insert" => Some(110),
        "delete" | "del" => Some(111),
        "minus" => Some(12),
        "equal" => Some(13),
        "comma" => Some(51),
        "period" | "dot" => Some(52),
        "slash" => Some(53),
        "semicolon" => Some(39),
        "apostrophe" => Some(40),
        "grave" => Some(41),
        "backslash" => Some(43),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(ctrl: bool, alt: bool, shift: bool, logo: bool) -> Modifiers {
        Modifiers {
            ctrl,
            alt,
            shift,
            logo,
        }
    }

    #[test]
    fn defaults_cover_the_gnome_set_and_exit() {
        let map = ShortcutMap::defaults();
        let none = mods(false, false, false, false);
        // Alt+Tab / Alt+Shift+Tab (Tab = 15).
        assert_eq!(
            map.action_for(15, mods(false, true, false, false)),
            Some(ShortcutAction::SwitchWindow { backward: false })
        );
        assert_eq!(
            map.action_for(15, mods(false, true, true, false)),
            Some(ShortcutAction::SwitchWindow { backward: true })
        );
        // Alt+F4 (F4 = 62) fecha; F4 sozinho não.
        assert_eq!(
            map.action_for(62, mods(false, true, false, false)),
            Some(ShortcutAction::CloseWindow)
        );
        assert_eq!(map.action_for(62, none), None);
        // Super+setas (Left=105, Right=106, Up=103, Down=108).
        let logo = mods(false, false, false, true);
        assert_eq!(map.action_for(105, logo), Some(ShortcutAction::SnapLeft));
        assert_eq!(map.action_for(106, logo), Some(ShortcutAction::SnapRight));
        assert_eq!(map.action_for(103, logo), Some(ShortcutAction::Maximize));
        assert_eq!(
            map.action_for(108, logo),
            Some(ShortcutAction::RestoreOrMinimize)
        );
        // Super+1..9 (dígito 1 = evdev 2, 9 = evdev 10).
        assert_eq!(map.action_for(2, logo), Some(ShortcutAction::Workspace(1)));
        assert_eq!(map.action_for(10, logo), Some(ShortcutAction::Workspace(9)));
        // Ctrl+Alt+setas troca de workspace.
        let ctrl_alt = mods(true, true, false, false);
        assert_eq!(
            map.action_for(105, ctrl_alt),
            Some(ShortcutAction::WorkspacePrevious)
        );
        assert_eq!(
            map.action_for(106, ctrl_alt),
            Some(ShortcutAction::WorkspaceNext)
        );
        // Saída mantida: Super+Q (16) e Ctrl+Alt+Backspace (14).
        assert_eq!(map.action_for(16, logo), Some(ShortcutAction::Exit));
        assert_eq!(map.action_for(14, ctrl_alt), Some(ShortcutAction::Exit));
        // Casamento exato: Alt+Shift+Q não é Super+Q nem nada.
        assert_eq!(map.action_for(16, mods(false, true, true, false)), None);
        // Mover janela: Super+Shift+1..9 e Ctrl+Alt+Shift+setas.
        let logo_shift = mods(false, false, true, true);
        assert_eq!(
            map.action_for(2, logo_shift),
            Some(ShortcutAction::MoveWindowToWorkspace(1))
        );
        assert_eq!(
            map.action_for(10, logo_shift),
            Some(ShortcutAction::MoveWindowToWorkspace(9))
        );
        let ctrl_alt_shift = mods(true, true, true, false);
        assert_eq!(
            map.action_for(105, ctrl_alt_shift),
            Some(ShortcutAction::MoveWindowPrevious)
        );
        assert_eq!(
            map.action_for(106, ctrl_alt_shift),
            Some(ShortcutAction::MoveWindowNext)
        );
        assert!(map.overview_tap());
    }

    #[test]
    fn super_tap_only_when_super_alone() {
        let mut tap = SuperTap::default();
        // Toque limpo: Super sozinho, solta -> alterna.
        tap.key_pressed(true, false);
        assert!(tap.super_released());
        // Super+tecla: cancela.
        tap.key_pressed(true, false);
        tap.key_pressed(false, true);
        assert!(!tap.super_released());
        // Super com outra tecla já segurada: não é toque.
        tap.key_pressed(true, true);
        assert!(!tap.super_released());
        // Super+clique: cancela.
        tap.key_pressed(true, false);
        tap.pointer_button();
        assert!(!tap.super_released());
        // Soltar sem pressionar: nada.
        assert!(!tap.super_released());
    }

    #[test]
    fn parse_binding_accepts_names_and_rejects_unknown() {
        assert_eq!(
            parse_binding("super + q").unwrap(),
            (mods(false, false, false, true), 16)
        );
        assert_eq!(
            parse_binding("Control+Alt+Delete").unwrap(),
            (mods(true, true, false, false), 111)
        );
        assert!(parse_binding("Hyper+Q").is_err());
        assert!(parse_binding("Alt+Banana").is_err());
        assert!(parse_binding("").is_err());
    }

    #[test]
    fn config_can_rebind_disable_and_warn() {
        let config = ShortcutsConfig {
            switch_window: "Super+Tab".to_string(),
            close_window: String::new(),         // desligado
            snap_left: "Alt+Banana".to_string(), // inválido
            snap_right: "Super+Tab".to_string(), // duplicado
            ..Default::default()
        };
        let (map, warnings) = ShortcutMap::from_config(&config);
        assert_eq!(
            map.action_for(15, mods(false, false, false, true)),
            Some(ShortcutAction::SwitchWindow { backward: false })
        );
        assert_eq!(map.action_for(62, mods(false, true, false, false)), None);
        assert_eq!(warnings.len(), 2, "avisos: {warnings:?}");
    }

    #[test]
    fn key_code_table() {
        assert_eq!(key_code("Tab"), Some(15));
        assert_eq!(key_code("f4"), Some(62));
        assert_eq!(key_code("F12"), Some(88));
        assert_eq!(key_code("1"), Some(2));
        assert_eq!(key_code("0"), Some(11));
        assert_eq!(key_code("Left"), Some(105));
        assert_eq!(key_code("banana"), None);
    }
}
