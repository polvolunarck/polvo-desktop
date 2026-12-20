//! Central de notificações: overlay do shell — FASE 6.
//!
//! Cena + hit-test sobre o `NotificationCenter` do `polvo-system`
//! (compartilhado com o servidor D-Bus). A lista mostra as mais
//! recentes primeiro; clicar numa linha dispensa a notificação;
//! clicar num botão de ação invoca a ação no app de origem
//! (`ActionInvoked` no barramento). Nada aqui inventa conteúdo:
//! sem notificações, a central mostra "Nenhuma notificação".

use polvo_renderer::{Rect, Scene, TextStyle};
use polvo_system::notifications::{Notification, NotificationCenter, Urgency};

use crate::theme::Theme;

pub const NOTIF_TOP: i32 = 80;
pub const NOTIF_ROW_H: i32 = 72;
pub const NOTIF_LEFT: i32 = 24;
/// Largura fixa de cada botão de ação (hit-test sem renderer).
const ACTION_W: i32 = 120;
const ACTION_H: i32 = 30;
const MAX_ACTIONS_SHOWN: usize = 2;

/// Resultado de um clique na central.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationHit {
    /// Botão "Limpar" (limpa o histórico).
    ClearAll,
    /// Dispensar a notificação (clique na linha).
    Close(u32),
    /// Invocar uma ação da notificação.
    Action(u32, String),
    /// Fora de qualquer controle (o `run()` fecha o overlay).
    None,
}

/// Notificações em ordem de exibição (mais recentes primeiro).
fn ordered(center: &NotificationCenter) -> Vec<&Notification> {
    center.notifications().iter().rev().collect()
}

/// Cena da central de notificações. `status` é o resultado da
/// última ação (ex.: erro ao invocar uma ação); sem ele, o rodapé
/// mostra a dica de uso.
pub fn scene(
    center: &NotificationCenter,
    status: Option<&str>,
    theme: &Theme,
    width: u32,
) -> Scene {
    let mut scene = Scene::new();
    let rows = ordered(center);
    let height = NOTIF_TOP + rows.len() as i32 * NOTIF_ROW_H + 48;
    scene.clear(theme.overlay_bg);
    scene.gradient(
        Rect::new(0, 0, width, height.max(200) as u32),
        theme.overview_gradient(),
        0,
    );
    let title = TextStyle::new(20.0, theme.card_text).bold();
    scene.text("Notificações", NOTIF_LEFT, 24, title, None);
    if !rows.is_empty() {
        let clear = Rect::new(width as i32 - NOTIF_LEFT - 100, 24, 100, 32);
        scene.fill_rect(clear, theme.card_bg, 8);
        scene.text(
            "Limpar",
            clear.x + 12,
            clear.y + 7,
            TextStyle::new(13.0, theme.card_text),
            None,
        );
    }
    if rows.is_empty() {
        scene.text(
            "Nenhuma notificação",
            NOTIF_LEFT,
            NOTIF_TOP,
            TextStyle::new(16.0, theme.card_text_dim),
            None,
        );
    }
    for (i, n) in rows.iter().enumerate() {
        let y = NOTIF_TOP + i as i32 * NOTIF_ROW_H;
        let app = if n.app_name.is_empty() {
            "app"
        } else {
            n.app_name.as_str()
        };
        let summary = format!("{app} — {}", n.summary);
        let urgency_style = if n.urgency == Urgency::Critical {
            TextStyle::new(16.0, theme.danger)
        } else {
            TextStyle::new(16.0, theme.card_text)
        };
        scene.text(&summary, NOTIF_LEFT, y + 10, urgency_style, None);
        if !n.body.is_empty() {
            let body: String = n
                .body
                .chars()
                .filter(|c| *c != '\n' && *c != '\r')
                .take(100)
                .collect();
            let body = if n.body.chars().count() > 100 {
                format!("{body}…")
            } else {
                body
            };
            scene.text(
                &body,
                NOTIF_LEFT,
                y + 34,
                TextStyle::new(13.0, theme.card_text_dim),
                None,
            );
        }
        // Botões de ação (no máximo 2), alinhados à direita.
        for (j, action) in n.actions.iter().take(MAX_ACTIONS_SHOWN).enumerate() {
            let x = width as i32 - NOTIF_LEFT - ACTION_W * (j as i32 + 1) - 8 * j as i32;
            let rect = Rect::new(x, y + 10, ACTION_W as u32, ACTION_H as u32);
            scene.fill_rect(rect, theme.card_bg, 8);
            scene.text(
                &action.label,
                rect.x + 10,
                rect.y + 7,
                TextStyle::new(13.0, theme.card_text),
                None,
            );
        }
    }
    let footer_y = NOTIF_TOP + rows.len() as i32 * NOTIF_ROW_H + 8;
    match status {
        Some(s) => {
            scene.text(
                s,
                NOTIF_LEFT,
                footer_y,
                TextStyle::new(13.0, theme.card_text),
                None,
            );
        }
        None => {
            scene.text(
                "clique na linha dispensa · Esc fecha",
                NOTIF_LEFT,
                footer_y,
                TextStyle::new(13.0, theme.card_text_dim),
                None,
            );
        }
    }
    scene
}

/// Clique em (x, y) na central.
pub fn hit_test(center: &NotificationCenter, x: i32, y: i32, width: u32) -> NotificationHit {
    let rows = ordered(center);
    if !rows.is_empty() && (24..56).contains(&y) {
        let clear = Rect::new(width as i32 - NOTIF_LEFT - 100, 24, 100, 32);
        if clear.contains(x, y) {
            return NotificationHit::ClearAll;
        }
    }
    if y < NOTIF_TOP {
        return NotificationHit::None;
    }
    let idx = ((y - NOTIF_TOP) / NOTIF_ROW_H) as usize;
    let Some(n) = rows.get(idx) else {
        return NotificationHit::None;
    };
    let row_y = NOTIF_TOP + idx as i32 * NOTIF_ROW_H;
    for (j, action) in n.actions.iter().take(MAX_ACTIONS_SHOWN).enumerate() {
        let ax = width as i32 - NOTIF_LEFT - ACTION_W * (j as i32 + 1) - 8 * j as i32;
        let rect = Rect::new(ax, row_y + 10, ACTION_W as u32, ACTION_H as u32);
        if rect.contains(x, y) {
            return NotificationHit::Action(n.id, action.key.clone());
        }
    }
    NotificationHit::Close(n.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_system::notifications::{NotificationAction, NotificationCenter};

    fn center_with_notifications() -> NotificationCenter {
        let mut c = NotificationCenter::new();
        c.add(
            "app-a".to_string(),
            0,
            String::new(),
            "Primeira".to_string(),
            "corpo um".to_string(),
            vec![NotificationAction {
                key: "default".to_string(),
                label: "Abrir".to_string(),
            }],
            Urgency::Normal,
            -1,
        );
        c.add(
            "app-b".to_string(),
            0,
            String::new(),
            "Segunda".to_string(),
            String::new(),
            Vec::new(),
            Urgency::Critical,
            -1,
        );
        c
    }

    #[test]
    fn scene_lists_newest_first() {
        let c = center_with_notifications();
        let s = scene(&c, None, &Theme::dark(), 1920);
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t.contains("Segunda")));
        assert!(texts.iter().any(|t| t.contains("Primeira")));
        // A mais recente ("Segunda") aparece antes no desenho.
        let pos_seg = texts.iter().position(|t| t.contains("Segunda")).unwrap();
        let pos_pri = texts.iter().position(|t| t.contains("Primeira")).unwrap();
        assert!(pos_seg < pos_pri);
        assert!(texts.iter().any(|t| t == "Limpar"));
    }

    #[test]
    fn scene_empty_state() {
        let c = NotificationCenter::new();
        let s = scene(&c, None, &Theme::dark(), 1920);
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "Nenhuma notificação"));
    }

    #[test]
    fn hit_test_resolves_rows_and_actions() {
        let c = center_with_notifications();
        // "Limpar" no canto superior direito.
        assert_eq!(
            hit_test(&c, 1920 - 24 - 50, 40, 1920),
            NotificationHit::ClearAll
        );
        // Linha 0 = "Segunda" (mais recente), sem ações: clique
        // na linha dispensa (id 2).
        assert_eq!(
            hit_test(&c, 500, NOTIF_TOP + 20, 1920),
            NotificationHit::Close(2)
        );
        // Linha 1 = "Primeira" (id 1), com ação "Abrir" no botão
        // da direita: clique no botão invoca a ação.
        let action_x = 1920 - NOTIF_LEFT - ACTION_W + ACTION_W / 2;
        assert_eq!(
            hit_test(&c, action_x, NOTIF_TOP + NOTIF_ROW_H + 20, 1920),
            NotificationHit::Action(1, "default".to_string())
        );
        // Mesma linha, fora do botão: dispensa.
        assert_eq!(
            hit_test(&c, 500, NOTIF_TOP + NOTIF_ROW_H + 20, 1920),
            NotificationHit::Close(1)
        );
        // Fora das linhas: nada.
        assert_eq!(hit_test(&c, 500, 10, 1920), NotificationHit::None);
    }
}
