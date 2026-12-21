//! Calendário e notificações (mockup DateMenu, etapa
//! visual 2): popup central de 740 px — à esquerda as
//! notificações reais da central (cartões raio 14, "Limpar",
//! interruptor Não perturbe), à direita o mês real (setas
//! circulares, D S T Q Q S S, 7 colunas, hoje em círculo de
//! destaque com texto escuro, outros meses a 55%).
//!
//! Clicar num cartão dispensa a notificação; botão de ação
//! invoca a ação no app de origem. Nada é inventado: sem
//! notificações, a esquerda mostra "Nenhuma notificação".

use polvo_renderer::{Color, FontWeight, Rect, Renderer, Scene, TextStyle};
use polvo_system::notifications::{Notification, NotificationCenter, Urgency};

use crate::clock::{days_in_month, month_name, weekday_of, Clock, LocalTime};
use crate::icons::{Glyph, GlyphCache};
use crate::metrics;
use crate::theme::Theme;
use crate::widgets;

/// Resultado de um clique no popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DateMenuHit {
    ClearAll,
    Close(u32),
    Action(u32, String),
    ToggleDoNotDisturb,
    PrevMonth,
    NextMonth,
    None,
}

/// Estado do popup: mês exibido (começa no mês atual).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateMenuModel {
    pub year: i32,
    pub month: u32,
}

impl DateMenuModel {
    pub fn new(now: LocalTime) -> Self {
        Self {
            year: now.year,
            month: now.month,
        }
    }

    pub fn prev_month(&mut self) {
        if self.month == 1 {
            self.month = 12;
            self.year -= 1;
        } else {
            self.month -= 1;
        }
    }

    pub fn next_month(&mut self) {
        if self.month == 12 {
            self.month = 1;
            self.year += 1;
        } else {
            self.month += 1;
        }
    }

    /// Células do mês exibido: (dia, é do mês, é hoje) em
    /// fileiras de 7, começando no domingo — como o mockup
    /// (dez/2026: 29, 30, 1…31, 1, 2).
    pub fn cells(&self, today: LocalTime) -> Vec<(u32, bool, bool)> {
        let first_weekday = weekday_of(self.year, self.month, 1);
        let days = days_in_month(self.year, self.month);
        let (prev_year, prev_month) = if self.month == 1 {
            (self.year - 1, 12)
        } else {
            (self.year, self.month - 1)
        };
        let prev_days = days_in_month(prev_year, prev_month);
        let total = (first_weekday + days).div_ceil(7) * 7;
        (0..total)
            .map(|i| {
                if i < first_weekday {
                    (prev_days - first_weekday + 1 + i, false, false)
                } else if i < first_weekday + days {
                    let day = i - first_weekday + 1;
                    let is_today =
                        today.year == self.year && today.month == self.month && today.day == day;
                    (day, true, is_today)
                } else {
                    (i - first_weekday - days + 1, false, false)
                }
            })
            .collect()
    }
}

fn ordered(center: &NotificationCenter) -> Vec<&Notification> {
    center.notifications().iter().rev().collect()
}

/// Altura do popup: a do calendário (cabeçalho + semana +
/// 5–6 fileiras) ou a da lista, a maior das duas.
fn popup_height(model: &DateMenuModel, today: LocalTime, shown: usize) -> u32 {
    let rows = (model.cells(today).len() / 7) as i32;
    let calendar = metrics::POPUP_PADDING * 2
        + metrics::POPUP_PADDING * 2
        + 32
        + 10
        + 18
        + 10
        + rows * metrics::CALENDAR_DAY_CELL_H as i32
        + (rows - 1) * 2;
    let list = metrics::POPUP_PADDING * 2
        + 32
        + metrics::NOTIFICATION_CARD_GAP
        + shown.max(1) as i32 * 60
        + (shown.max(1) as i32 - 1) * metrics::NOTIFICATION_CARD_GAP
        + metrics::NOTIFICATION_CARD_GAP
        + 44;
    calendar.max(list) as u32
}

/// Retângulo do popup centralizado.
pub fn popup_rect(
    model: &DateMenuModel,
    today: LocalTime,
    center: &NotificationCenter,
    width: u32,
) -> Rect {
    let w = metrics::DATE_MENU_W.min(width.saturating_sub(16));
    let shown = ordered(center).len().min(4);
    Rect::new(
        (width as i32 - w as i32) / 2,
        metrics::DATE_MENU_TOP,
        w,
        popup_height(model, today, shown),
    )
}

struct Layout {
    popup: Rect,
    clear: Rect,
    cards: Vec<Rect>,
    dnd_row: Rect,
    prev: Rect,
    next: Rect,
    calendar: Rect,
}

fn layout(
    model: &DateMenuModel,
    today: LocalTime,
    center: &NotificationCenter,
    width: u32,
) -> Layout {
    let popup = popup_rect(model, today, center, width);
    let pad = metrics::POPUP_PADDING;
    let calendar_w = metrics::DATE_MENU_CALENDAR_W as i32;
    let calendar = Rect::new(
        popup.x + popup.width as i32 - pad - calendar_w,
        popup.y + pad,
        calendar_w as u32,
        popup.height - pad as u32 * 2,
    );
    let left_x = popup.x + pad;
    let left_w = calendar.x - metrics::DATE_MENU_GAP - left_x;
    let clear = Rect::new(left_x + left_w - 76, popup.y + pad + 2, 76, 28);
    let shown = ordered(center).len().min(4);
    let mut cards = Vec::with_capacity(shown);
    let mut y = popup.y + pad + 32 + metrics::NOTIFICATION_CARD_GAP;
    for _ in 0..shown {
        cards.push(Rect::new(left_x, y, left_w as u32, 60));
        y += 60 + metrics::NOTIFICATION_CARD_GAP;
    }
    let dnd_row = Rect::new(
        left_x,
        popup.y + popup.height as i32 - pad - 44,
        left_w as u32,
        44,
    );
    let arrow = 28;
    let next = Rect::new(
        calendar.x + calendar.width as i32 - pad - arrow,
        calendar.y + pad + 2,
        arrow as u32,
        arrow as u32,
    );
    let prev = Rect::new(next.x - 6 - arrow, next.y, arrow as u32, arrow as u32);
    Layout {
        popup,
        clear,
        cards,
        dnd_row,
        prev,
        next,
        calendar,
    }
}

/// Cena do popup (fundo transparente fora dele).
#[allow(clippy::too_many_arguments)]
pub fn scene(
    model: &DateMenuModel,
    center: &NotificationCenter,
    clock: &Clock,
    do_not_disturb: bool,
    status: Option<&str>,
    theme: &Theme,
    width: u32,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
) -> Scene {
    scene_at(
        model,
        center,
        clock,
        clock.now(),
        do_not_disturb,
        status,
        theme,
        width,
        renderer,
        glyphs,
    )
}

/// Cena com "hoje" explícito (capturas/testes).
#[allow(clippy::too_many_arguments)]
pub fn scene_at(
    model: &DateMenuModel,
    center: &NotificationCenter,
    clock: &Clock,
    today: LocalTime,
    do_not_disturb: bool,
    status: Option<&str>,
    theme: &Theme,
    width: u32,
    renderer: &mut dyn Renderer,
    glyphs: &mut GlyphCache,
) -> Scene {
    let l = layout(model, today, center, width);
    let mut scene = Scene::new();
    scene.clear(Color::rgba(0, 0, 0, 0));
    widgets::popup_shadow(&mut scene, l.popup, metrics::RADIUS_POPUP);
    scene.fill_rect(l.popup, theme.popup_bg, metrics::RADIUS_POPUP);
    let pad = metrics::POPUP_PADDING;
    // Esquerda: Notificações + Limpar.
    scene.text(
        "Notificações",
        l.popup.x + pad,
        l.popup.y + pad + 8,
        TextStyle::new(metrics::FONT_BODY, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    let rows = ordered(center);
    if !rows.is_empty() {
        scene.fill_rect(l.clear, theme.off_bg, 14);
        widgets::centered_text(
            &mut scene,
            renderer,
            l.clear,
            "Limpar",
            metrics::FONT_SECONDARY,
            FontWeight::Medium,
            theme.card_text,
        );
    }
    if rows.is_empty() {
        scene.text(
            "Nenhuma notificação",
            l.popup.x + pad,
            l.popup.y + pad + 48,
            TextStyle::new(metrics::FONT_BODY, theme.card_text_dim),
            None,
        );
    }
    for (rect, n) in l.cards.iter().zip(rows.iter()) {
        let app = if n.app_name.is_empty() {
            "app"
        } else {
            n.app_name.as_str()
        };
        let title = if n.urgency == Urgency::Critical {
            format!("{} (crítica)", n.summary)
        } else {
            n.summary.clone()
        };
        let body: String = n
            .body
            .chars()
            .filter(|c| *c != '\n' && *c != '\r')
            .take(80)
            .collect();
        let time = clock.at(n.received_at).format_time();
        widgets::notification_card(
            &mut scene, renderer, glyphs, theme, *rect, app, app, &title, &body, &time,
        );
        // Ações (no máximo 2) como pílulas no rodapé do cartão.
        for (j, action) in n.actions.iter().take(2).enumerate() {
            let w =
                widgets::pill_button_width(renderer, &action.label, widgets::ButtonStyle::Panel)
                    .max(64);
            let arect = Rect::new(
                rect.x + rect.width as i32 - 12 - (w as i32) * (j as i32 + 1) - 8 * j as i32,
                rect.y + rect.height as i32 - 28,
                w,
                24,
            );
            widgets::pill_button(
                &mut scene,
                renderer,
                theme,
                arect,
                &action.label,
                widgets::ButtonStyle::Panel,
            );
        }
    }
    // Não perturbe: pílula com interruptor.
    scene.fill_rect(l.dnd_row, theme.card_bg, 22);
    scene.text(
        "Não perturbe",
        l.dnd_row.x + 14,
        l.dnd_row.y + (44 - metrics::FONT_LABEL as i32) / 2,
        TextStyle::new(metrics::FONT_LABEL, theme.card_text).weight(FontWeight::Medium),
        None,
    );
    widgets::switch(
        &mut scene,
        theme,
        Rect::new(
            l.dnd_row.x + l.dnd_row.width as i32 - 14 - metrics::SWITCH_W as i32,
            l.dnd_row.y + (44 - metrics::SWITCH_H as i32) / 2,
            metrics::SWITCH_W,
            metrics::SWITCH_H,
        ),
        do_not_disturb,
    );
    if let Some(status) = status {
        scene.text(
            status,
            l.popup.x + pad,
            l.dnd_row.y - 20,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim),
            None,
        );
    }
    // Direita: calendário do mês.
    scene.fill_rect(l.calendar, theme.card_bg, 16);
    let cal_x = l.calendar.x + pad;
    let cal_w = l.calendar.width as i32 - pad * 2;
    scene.text(
        &format!("{} {}", month_name(model.month), model.year),
        cal_x,
        l.calendar.y + pad + 6,
        TextStyle::new(metrics::FONT_SECTION, theme.card_text).weight(FontWeight::Semibold),
        None,
    );
    for (rect, glyph) in [(l.prev, Glyph::ChevronLeft), (l.next, Glyph::ChevronRight)] {
        scene.fill_rect(rect, theme.off_bg, 14);
        let img = glyphs.glyph(glyph, theme.card_text, 14);
        scene.image(Rect::new(rect.x + 7, rect.y + 7, 14, 14), img, 1.0);
    }
    let week_y = l.calendar.y + pad + 32 + 10;
    let cell_w = cal_w / 7;
    for (i, label) in ["D", "S", "T", "Q", "Q", "S", "S"].iter().enumerate() {
        let (w, _) =
            renderer.measure_text_styled(label, metrics::FONT_SECONDARY, FontWeight::Medium);
        scene.text(
            label,
            cal_x + i as i32 * cell_w + (cell_w - w as i32) / 2,
            week_y,
            TextStyle::new(metrics::FONT_SECONDARY, theme.card_text_dim).weight(FontWeight::Medium),
            None,
        );
    }
    let days_y = week_y + 18 + 10;
    for (i, (day, in_month, is_today)) in model.cells(today).iter().enumerate() {
        let col = (i % 7) as i32;
        let row = (i / 7) as i32;
        let cx = cal_x + col * cell_w + cell_w / 2;
        let cy = days_y + row * (metrics::CALENDAR_DAY_CELL_H as i32 + 2);
        let circle = metrics::CALENDAR_DAY_CIRCLE as i32;
        if *is_today {
            scene.fill_rect(
                Rect::new(cx - circle / 2, cy, circle as u32, circle as u32),
                theme.accent,
                metrics::CALENDAR_DAY_CIRCLE / 2,
            );
        }
        let color = if *is_today {
            theme.accent_text
        } else if *in_month {
            theme.card_text
        } else {
            Color::rgba(theme.card_text.r, theme.card_text.g, theme.card_text.b, 140)
        };
        let weight = if *is_today {
            FontWeight::Semibold
        } else {
            FontWeight::Regular
        };
        let text = day.to_string();
        let (w, _) = renderer.measure_text_styled(&text, metrics::FONT_LABEL, weight);
        scene.text(
            &text,
            cx - w as i32 / 2,
            cy + (circle - metrics::FONT_LABEL as i32) / 2,
            TextStyle::new(metrics::FONT_LABEL, color).weight(weight),
            None,
        );
    }
    scene
}

/// Clique em (x, y) no popup.
pub fn hit_test(
    model: &DateMenuModel,
    center: &NotificationCenter,
    clock: &Clock,
    x: i32,
    y: i32,
    width: u32,
    renderer: &mut dyn Renderer,
) -> DateMenuHit {
    let l = layout(model, clock.now(), center, width);
    let rows = ordered(center);
    if !rows.is_empty() && l.clear.contains(x, y) {
        return DateMenuHit::ClearAll;
    }
    if l.prev.contains(x, y) {
        return DateMenuHit::PrevMonth;
    }
    if l.next.contains(x, y) {
        return DateMenuHit::NextMonth;
    }
    if l.dnd_row.contains(x, y) {
        return DateMenuHit::ToggleDoNotDisturb;
    }
    for (rect, n) in l.cards.iter().zip(rows.iter()) {
        if rect.contains(x, y) {
            for (j, action) in n.actions.iter().take(2).enumerate() {
                let w = widgets::pill_button_width(
                    renderer,
                    &action.label,
                    widgets::ButtonStyle::Panel,
                )
                .max(64);
                let arect = Rect::new(
                    rect.x + rect.width as i32 - 12 - (w as i32) * (j as i32 + 1) - 8 * j as i32,
                    rect.y + rect.height as i32 - 28,
                    w,
                    24,
                );
                if arect.contains(x, y) {
                    return DateMenuHit::Action(n.id, action.key.clone());
                }
            }
            return DateMenuHit::Close(n.id);
        }
    }
    DateMenuHit::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use polvo_renderer_software::SoftwareRenderer;
    use polvo_system::notifications::NotificationAction;

    fn today() -> LocalTime {
        LocalTime {
            year: 2026,
            month: 12,
            day: 20,
            weekday: 0,
            hour: 20,
            minute: 45,
            second: 0,
        }
    }

    #[test]
    fn december_2026_cells_match_mockup() {
        let model = DateMenuModel::new(today());
        let cells = model.cells(today());
        let days: Vec<u32> = cells.iter().map(|c| c.0).collect();
        assert_eq!(
            days,
            vec![
                29, 30, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21,
                22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 1, 2
            ]
        );
        assert!(!cells[0].1 && !cells[1].1, "outro mês a 55%");
        assert!(cells[21].2, "hoje é 20");
        assert_eq!(cells.iter().filter(|c| c.2).count(), 1);
    }

    #[test]
    fn month_navigation_wraps_year() {
        let mut model = DateMenuModel {
            year: 2026,
            month: 12,
        };
        model.next_month();
        assert_eq!((model.year, model.month), (2027, 1));
        model.prev_month();
        model.prev_month();
        assert_eq!((model.year, model.month), (2026, 11));
    }

    #[test]
    fn scene_and_hit_test() {
        let mut center = NotificationCenter::new();
        center.add(
            "Loja".to_string(),
            0,
            String::new(),
            "Atualizações disponíveis".to_string(),
            "12 pacotes podem ser atualizados.".to_string(),
            vec![NotificationAction {
                key: "default".to_string(),
                label: "Abrir".to_string(),
            }],
            Urgency::Normal,
            -1,
        );
        let clock = Clock::utc();
        let model = DateMenuModel::new(today());
        let mut r = SoftwareRenderer::new(1280, 720).unwrap();
        let mut glyphs = GlyphCache::new();
        let s = scene(
            &model,
            &center,
            &clock,
            false,
            None,
            &Theme::dark(),
            1280,
            &mut r,
            &mut glyphs,
        );
        let texts: Vec<String> = s
            .commands
            .iter()
            .filter_map(|c| match c {
                polvo_renderer::DrawCommand::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert!(texts.iter().any(|t| t == "dezembro 2026"));
        assert!(texts.iter().any(|t| t == "Não perturbe"));
        assert!(texts.iter().any(|t| t == "Limpar"));
        let popup = popup_rect(&model, today(), &center, 1280);
        assert_eq!(popup.width, 740);
        assert_eq!(popup.x, (1280 - 740) / 2);
        assert_eq!(popup.y, 40);
        // Hoje em círculo de destaque.
        assert!(s.commands.iter().any(|c| matches!(
            c,
            polvo_renderer::DrawCommand::FillRect { rect, color, radius: 16 }
                if rect.width == 32 && *color == Theme::dark().accent
        )));
        let l = layout(&model, today(), &center, 1280);
        assert_eq!(
            hit_test(
                &model,
                &center,
                &clock,
                l.next.x + 5,
                l.next.y + 5,
                1280,
                &mut r
            ),
            DateMenuHit::NextMonth
        );
        assert_eq!(
            hit_test(
                &model,
                &center,
                &clock,
                l.dnd_row.x + 20,
                l.dnd_row.y + 20,
                1280,
                &mut r
            ),
            DateMenuHit::ToggleDoNotDisturb
        );
        let card = l.cards[0];
        assert_eq!(
            hit_test(
                &model,
                &center,
                &clock,
                card.x + 60,
                card.y + 20,
                1280,
                &mut r
            ),
            DateMenuHit::Close(1)
        );
    }
}
