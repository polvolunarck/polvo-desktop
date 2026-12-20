//! Central de notificações (`org.freedesktop.Notifications`) — FASE 6
//! (ver `docs/decisions/0011-notificacoes-fase6.md`).
//!
//! O `NotificationCenter` é o modelo puro (receber, histórico,
//! fechar, ações, agrupamento por app). O `NotificationService`
//! serve o protocolo freedesktop no barramento da sessão com o
//! zbus: apps chamam `Notify` e a central guarda; o shell lê o
//! mesmo centro (compartilhado por `Arc<Mutex<...>>`) para exibir
//! o overlay. Sinais `NotificationClosed`/`ActionInvoked` são
//! emitidos pela thread do servidor.
//!
//! Sem barramento da sessão, ou com o nome já ocupado (ex.: o
//! mako do Polvo OS 0.1), o `serve()` falha com erro claro e a
//! central fica só local — nunca finge que recebeu notificações.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use polvo_core::{Error, Result};
use zbus::object_server::SignalContext;
use zbus::zvariant::OwnedValue;

use crate::dbus::map_err;

pub const NOTIFICATIONS_NAME: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
/// Nome da interface D-Bus (útil para clientes que montam proxies).
pub const NOTIFICATIONS_IFACE: &str = "org.freedesktop.Notifications";

/// Capacidades anunciadas (`GetCapabilities`).
pub const CAPABILITIES: &[&str] = &["actions", "body", "icon-static", "persistence"];

/// Urgência (`hint` `urgency`: 0 baixa, 1 normal, 2 crítica).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

impl Urgency {
    pub fn from_byte(b: u8) -> Self {
        match b {
            0 => Urgency::Low,
            2 => Urgency::Critical,
            _ => Urgency::Normal,
        }
    }

    /// Texto curto para a central (pt-BR).
    pub fn text(self) -> &'static str {
        match self {
            Urgency::Low => "baixa",
            Urgency::Normal => "normal",
            Urgency::Critical => "crítica",
        }
    }
}

/// Uma ação oferecida pela notificação (`(chave, rótulo)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationAction {
    pub key: String,
    pub label: String,
}

/// Uma notificação recebida.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub id: u32,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub icon: String,
    pub urgency: Urgency,
    pub actions: Vec<NotificationAction>,
    pub received_at: SystemTime,
    /// `expire_timeout` pedido pelo app, em ms (-1 padrão, 0 nunca).
    /// A central não expira sozinha (capacidade `persistence`):
    /// a notificação fica até ser dispensada.
    pub expire_timeout_ms: i32,
}

/// Histórico de notificações (a central). Ordem de chegada; a
/// exibição mostra as mais recentes primeiro.
pub struct NotificationCenter {
    notifications: Vec<Notification>,
    next_id: u32,
    max_history: usize,
}

impl NotificationCenter {
    pub fn new() -> Self {
        Self {
            notifications: Vec::new(),
            next_id: 1,
            max_history: 50,
        }
    }

    /// Adiciona uma notificação. `replaces_id != 0` e existente:
    /// substitui o conteúdo mantendo o id. Retorna o id.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<NotificationAction>,
        urgency: Urgency,
        expire_timeout_ms: i32,
    ) -> u32 {
        if replaces_id != 0 {
            if let Some(slot) = self.notifications.iter_mut().find(|n| n.id == replaces_id) {
                slot.app_name = app_name;
                slot.summary = summary;
                slot.body = body;
                slot.icon = app_icon;
                slot.urgency = urgency;
                slot.actions = actions;
                slot.received_at = SystemTime::now();
                slot.expire_timeout_ms = expire_timeout_ms;
                return replaces_id;
            }
        }
        let id = self.alloc_id();
        self.notifications.push(Notification {
            id,
            app_name,
            summary,
            body,
            icon: app_icon,
            urgency,
            actions,
            received_at: SystemTime::now(),
            expire_timeout_ms,
        });
        while self.notifications.len() > self.max_history {
            self.notifications.remove(0);
        }
        id
    }

    /// Remove a notificação. `true` quando existia.
    pub fn close(&mut self, id: u32) -> bool {
        let before = self.notifications.len();
        self.notifications.retain(|n| n.id != id);
        self.notifications.len() != before
    }

    /// Limpa o histórico.
    pub fn clear(&mut self) {
        self.notifications.clear();
    }

    pub fn get(&self, id: u32) -> Option<&Notification> {
        self.notifications.iter().find(|n| n.id == id)
    }

    pub fn notifications(&self) -> &[Notification] {
        &self.notifications
    }

    pub fn len(&self) -> usize {
        self.notifications.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notifications.is_empty()
    }

    /// Agrupamento por aplicativo: (app, quantidade), por
    /// quantidade decrescente e depois por nome.
    pub fn counts_by_app(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for n in &self.notifications {
            match counts.iter_mut().find(|(app, _)| app == &n.app_name) {
                Some((_, c)) => *c += 1,
                None => counts.push((n.app_name.clone(), 1)),
            }
        }
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        counts
    }

    fn alloc_id(&mut self) -> u32 {
        loop {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1).max(1);
            if self.next_id == 0 {
                self.next_id = 1;
            }
            if self.notifications.iter().all(|n| n.id != id) {
                return id;
            }
        }
    }
}

impl Default for NotificationCenter {
    fn default() -> Self {
        Self::new()
    }
}

/// Sinal a emitir no barramento (a thread do servidor emite;
/// o handler D-Bus só enfileira).
enum ServerSignal {
    /// (id, motivo): 1 expirou, 2 dispensada pelo usuário,
    /// 3 fechada por `CloseNotification`.
    Closed(u32, u32),
    /// (id, chave da ação).
    ActionInvoked(u32, String),
}

/// Serviço de notificações: centro compartilhado + servidor D-Bus.
///
/// Uso: `let svc = Arc::new(NotificationService::new());` — o
/// shell guarda o `Arc` (lê o centro e invoca ações) e uma thread
/// roda `svc.serve()`, que bloqueia até o processo morrer.
pub struct NotificationService {
    center: Arc<Mutex<NotificationCenter>>,
    signals_tx: Sender<ServerSignal>,
    signals_rx: Mutex<Option<Receiver<ServerSignal>>>,
    /// `true` enquanto `serve()` está com o nome no barramento.
    serving: AtomicBool,
}

impl Default for NotificationService {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationService {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            center: Arc::new(Mutex::new(NotificationCenter::new())),
            signals_tx: tx,
            signals_rx: Mutex::new(Some(rx)),
            serving: AtomicBool::new(false),
        }
    }

    pub fn center(&self) -> Arc<Mutex<NotificationCenter>> {
        Arc::clone(&self.center)
    }

    /// O servidor está com o nome no barramento (os apps recebem
    /// os sinais)? Sem ele, `invoke_action` falha honesto.
    pub fn is_serving(&self) -> bool {
        self.serving.load(Ordering::SeqCst)
    }

    /// O usuário escolheu uma ação na central: avisa o app de
    /// origem (`ActionInvoked`), fecha a notificação localmente e
    /// enfileira `NotificationClosed` (motivo 2). Erro se o
    /// servidor não está rodando (o app não será avisado).
    pub fn invoke_action(&self, id: u32, key: &str) -> Result<()> {
        if !self.is_serving() {
            return Err(Error::Dbus(
                "servidor de notificações não está rodando".to_string(),
            ));
        }
        let exists = {
            let mut center = self
                .center
                .lock()
                .map_err(|_| Error::Dbus("central de notificações travada".to_string()))?;
            center.close(id)
        };
        if !exists {
            return Err(Error::Dbus(format!("notificação {id} não existe")));
        }
        self.signals_tx
            .send(ServerSignal::ActionInvoked(id, key.to_string()))
            .map_err(|_| Error::Dbus("servidor de notificações não está rodando".to_string()))?;
        self.signals_tx
            .send(ServerSignal::Closed(id, 2))
            .map_err(|_| Error::Dbus("servidor de notificações não está rodando".to_string()))?;
        Ok(())
    }

    /// Sobe o servidor no barramento da sessão e bloqueia a
    /// thread atual emitindo os sinais enfileirados. Erro sem
    /// barramento da sessão ou com o nome já ocupado.
    pub fn serve(&self) -> Result<()> {
        let builder = zbus::blocking::connection::Builder::session().map_err(map_err)?;
        self.serve_with(builder)
    }

    /// Sobe o servidor num barramento por endereço (testes com
    /// barramento privado).
    pub fn serve_on(&self, addr: &str) -> Result<()> {
        let builder = zbus::blocking::connection::Builder::address(addr).map_err(map_err)?;
        self.serve_with(builder)
    }

    fn serve_with(&self, builder: zbus::blocking::connection::Builder<'_>) -> Result<()> {
        let rx = self
            .signals_rx
            .lock()
            .map_err(|_| Error::Dbus("servidor já em execução".to_string()))?
            .take()
            .ok_or_else(|| Error::Dbus("servidor já em execução".to_string()))?;
        let server = NotificationServer {
            center: Arc::clone(&self.center),
            signals_tx: self.signals_tx.clone(),
        };
        let conn = builder
            .serve_at(NOTIFICATIONS_PATH, server)
            .map_err(map_err)?
            .name(NOTIFICATIONS_NAME)
            .map_err(map_err)?
            .build()
            .map_err(map_err)?;
        self.serving.store(true, Ordering::SeqCst);
        log::info!("servidor de notificações no ar ({NOTIFICATIONS_NAME})");
        while let Ok(signal) = rx.recv() {
            match conn
                .object_server()
                .interface::<_, NotificationServer>(NOTIFICATIONS_PATH)
            {
                Ok(iface_ref) => {
                    let ctxt = iface_ref.signal_context();
                    let emitted = match signal {
                        ServerSignal::Closed(id, reason) => zbus::block_on(
                            NotificationServer::notification_closed(ctxt, id, reason),
                        ),
                        ServerSignal::ActionInvoked(id, key) => {
                            zbus::block_on(NotificationServer::action_invoked(ctxt, id, key))
                        }
                    };
                    if let Err(e) = emitted {
                        log::warn!("não emitiu sinal de notificação ({e})");
                    }
                }
                Err(e) => log::warn!("interface de notificações sumiu ({e})"),
            }
        }
        self.serving.store(false, Ordering::SeqCst);
        Ok(())
    }
}

/// Interface D-Bus `org.freedesktop.Notifications` (o zbus
/// converte `snake_case` em `CamelCase` nos nomes dos métodos).
struct NotificationServer {
    center: Arc<Mutex<NotificationCenter>>,
    signals_tx: Sender<ServerSignal>,
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotificationServer {
    /// Recebe uma notificação de um app e devolve o id.
    /// Assinatura freedesktop: (app_name, replaces_id, app_icon,
    /// summary, body, actions, hints, expire_timeout).
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let parsed_actions = parse_actions(&actions);
        let urgency = hints
            .get("urgency")
            .and_then(|v| v.try_into().ok())
            .map(Urgency::from_byte)
            .unwrap_or_default();
        let mut center = match self.center.lock() {
            Ok(c) => c,
            Err(_) => return 0,
        };
        center.add(
            app_name,
            replaces_id,
            app_icon,
            summary,
            body,
            parsed_actions,
            urgency,
            expire_timeout,
        )
    }

    /// Fecha uma notificação (pedido de um app). Enfileira
    /// `NotificationClosed` com motivo 3.
    fn close_notification(&self, id: u32) {
        let removed = match self.center.lock() {
            Ok(mut c) => c.close(id),
            Err(_) => false,
        };
        if removed {
            let _ = self.signals_tx.send(ServerSignal::Closed(id, 3));
        }
    }

    fn get_capabilities(&self) -> Vec<String> {
        CAPABILITIES.iter().map(|c| c.to_string()).collect()
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Polvo Desktop".to_string(),
            "Polvo Desktop".to_string(),
            polvo_core::VERSION.to_string(),
            "1.2".to_string(),
        )
    }

    #[zbus(signal)]
    async fn notification_closed(
        ctxt: &SignalContext<'_>,
        id: u32,
        reason: u32,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(
        ctxt: &SignalContext<'_>,
        id: u32,
        action_key: String,
    ) -> zbus::Result<()>;
}

/// Lista plana `[chave, rótulo, ...]` → ações. Elemento ímpar
/// sem par é ignorado.
fn parse_actions(flat: &[String]) -> Vec<NotificationAction> {
    flat.chunks_exact(2)
        .map(|pair| NotificationAction {
            key: pair[0].clone(),
            label: pair[1].clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbus::tests::TestBus;
    use crate::dbus::SystemBus;

    fn note(center: &mut NotificationCenter, app: &str, summary: &str) -> u32 {
        center.add(
            app.to_string(),
            0,
            String::new(),
            summary.to_string(),
            String::new(),
            Vec::new(),
            Urgency::Normal,
            -1,
        )
    }

    #[test]
    fn center_assigns_incrementing_ids() {
        let mut center = NotificationCenter::new();
        assert_eq!(note(&mut center, "app", "um"), 1);
        assert_eq!(note(&mut center, "app", "dois"), 2);
        assert_eq!(center.len(), 2);
        assert_eq!(center.get(1).unwrap().summary, "um");
    }

    #[test]
    fn center_replaces_by_id() {
        let mut center = NotificationCenter::new();
        let id = note(&mut center, "app", "original");
        let again = center.add(
            "app".to_string(),
            id,
            String::new(),
            "substituída".to_string(),
            String::new(),
            Vec::new(),
            Urgency::Critical,
            -1,
        );
        assert_eq!(again, id);
        assert_eq!(center.len(), 1);
        assert_eq!(center.get(id).unwrap().summary, "substituída");
        assert_eq!(center.get(id).unwrap().urgency, Urgency::Critical);
    }

    #[test]
    fn center_close_and_clear() {
        let mut center = NotificationCenter::new();
        let a = note(&mut center, "app", "a");
        let _b = note(&mut center, "app", "b");
        assert!(center.close(a));
        assert!(!center.close(a));
        assert_eq!(center.len(), 1);
        center.clear();
        assert!(center.is_empty());
    }

    #[test]
    fn center_caps_history_at_50() {
        let mut center = NotificationCenter::new();
        for i in 0..55 {
            note(&mut center, "app", &format!("n{i}"));
        }
        assert_eq!(center.len(), 50);
        // As 5 mais antigas saíram; a primeira restante é a n5.
        assert_eq!(center.notifications()[0].summary, "n5");
    }

    #[test]
    fn center_groups_by_app() {
        let mut center = NotificationCenter::new();
        note(&mut center, "firefox", "a");
        note(&mut center, "mako", "b");
        note(&mut center, "firefox", "c");
        assert_eq!(
            center.counts_by_app(),
            vec![("firefox".to_string(), 2), ("mako".to_string(), 1),]
        );
    }

    #[test]
    fn parse_actions_pairs_flat_list() {
        let actions = parse_actions(&[
            "default".to_string(),
            "Abrir".to_string(),
            "dismiss".to_string(),
            "Dispensar".to_string(),
            "órfão".to_string(),
        ]);
        assert_eq!(actions.len(), 2);
        assert_eq!(actions[0].key, "default");
        assert_eq!(actions[1].label, "Dispensar");
    }

    #[test]
    fn urgency_from_byte() {
        assert_eq!(Urgency::from_byte(0), Urgency::Low);
        assert_eq!(Urgency::from_byte(1), Urgency::Normal);
        assert_eq!(Urgency::from_byte(2), Urgency::Critical);
        assert_eq!(Urgency::from_byte(9), Urgency::Normal);
        assert_eq!(Urgency::Critical.text(), "crítica");
    }

    /// Sobe o servidor num barramento privado (thread) e fala com
    /// ele por proxy, como um app faria: `Notify` cria, `Close`
    /// remove, `GetCapabilities`/`GetServerInformation` respondem,
    /// e o `NotificationClosed` chega como sinal no barramento.
    #[test]
    fn server_on_private_bus() {
        let Some(test_bus) = TestBus::spawn() else {
            eprintln!("SKIP: sem dbus-daemon para o barramento privado");
            return;
        };
        let svc = Arc::new(NotificationService::new());
        let center = svc.center();
        let addr = test_bus.addr.clone();
        let svc_for_thread = Arc::clone(&svc);
        std::thread::spawn(move || {
            let _ = svc_for_thread.serve_on(&addr);
        });

        // Espera o servidor adquirir o nome (até 2 s).
        let bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let mut waited = 0;
        while !bus.has_owner(NOTIFICATIONS_NAME) && waited < 40 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            waited += 1;
        }
        assert!(bus.has_owner(NOTIFICATIONS_NAME), "servidor não subiu");

        // Assina o sinal ANTES de fechar (o sinal só chega a quem
        // já escuta). A leitura roda numa thread com timeout para
        // o teste nunca travar se a emissão falhar.
        let sig_bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let sig_proxy = sig_bus
            .proxy(NOTIFICATIONS_NAME, NOTIFICATIONS_PATH, NOTIFICATIONS_IFACE)
            .expect("proxy de sinais");
        let mut signals = sig_proxy
            .receive_signal("NotificationClosed")
            .expect("assina NotificationClosed");
        let (sig_tx, sig_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let got = signals.next().map(|m| m.body().deserialize::<(u32, u32)>());
            let _ = sig_tx.send(got);
        });

        let call_bus = SystemBus::address(&test_bus.addr).expect("barramento privado");
        let proxy = call_bus
            .proxy(NOTIFICATIONS_NAME, NOTIFICATIONS_PATH, NOTIFICATIONS_IFACE)
            .expect("proxy do cliente");
        let caps: Vec<String> = proxy.call("GetCapabilities", &()).expect("capacidades");
        assert!(caps.contains(&"actions".to_string()));
        assert!(caps.contains(&"body".to_string()));
        let (name, _vendor, _version, spec): (String, String, String, String) = proxy
            .call("GetServerInformation", &())
            .expect("info do servidor");
        assert_eq!(name, "Polvo Desktop");
        assert_eq!(spec, "1.2");

        let hints: HashMap<String, OwnedValue> = HashMap::new();
        let id: u32 = proxy
            .call(
                "Notify",
                &(
                    "app-teste",
                    0u32,
                    "",
                    "Olá",
                    "corpo da notificação",
                    Vec::<String>::new(),
                    hints,
                    -1i32,
                ),
            )
            .expect("Notify");
        assert_eq!(id, 1);
        {
            let c = center.lock().unwrap();
            assert_eq!(c.len(), 1);
            assert_eq!(c.get(1).unwrap().summary, "Olá");
            assert_eq!(c.get(1).unwrap().app_name, "app-teste");
        }
        // replaces_id substitui sem criar outra.
        let hints: HashMap<String, OwnedValue> = HashMap::new();
        let id2: u32 = proxy
            .call(
                "Notify",
                &(
                    "app-teste",
                    1u32,
                    "",
                    "Olá de novo",
                    "",
                    Vec::<String>::new(),
                    hints,
                    -1i32,
                ),
            )
            .expect("Notify replaces");
        assert_eq!(id2, 1);
        assert_eq!(center.lock().unwrap().len(), 1);
        assert_eq!(
            center.lock().unwrap().get(1).unwrap().summary,
            "Olá de novo"
        );

        let _: () = proxy
            .call("CloseNotification", &id)
            .expect("CloseNotification");
        assert!(center.lock().unwrap().is_empty());
        // O sinal NotificationClosed(id, 3) chega no barramento.
        let got = sig_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("sinal não chegou em 5 s");
        let (sig_id, reason) = got.expect("mensagem de sinal").expect("corpo do sinal");
        assert_eq!(sig_id, 1);
        assert_eq!(reason, 3);

        // Ação: o app envia uma notificação com ação, o usuário
        // a invoca pela central e o `ActionInvoked` chega ao app.
        let mut actions_iter = sig_proxy
            .receive_signal("ActionInvoked")
            .expect("assina ActionInvoked");
        let (act_tx, act_rx) = mpsc::channel();
        std::thread::spawn(move || {
            let got = actions_iter
                .next()
                .map(|m| m.body().deserialize::<(u32, String)>());
            let _ = act_tx.send(got);
        });
        let hints: HashMap<String, OwnedValue> = HashMap::new();
        let id3: u32 = proxy
            .call(
                "Notify",
                &(
                    "app-teste",
                    0u32,
                    "",
                    "Com ação",
                    "",
                    vec!["default".to_string(), "Abrir".to_string()],
                    hints,
                    -1i32,
                ),
            )
            .expect("Notify com ação");
        assert!(svc.is_serving());
        svc.invoke_action(id3, "default").expect("invoca a ação");
        assert!(center.lock().unwrap().is_empty());
        let got = act_rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("ActionInvoked não chegou em 5 s");
        let (act_id, act_key) = got.expect("mensagem de ação").expect("corpo da ação");
        assert_eq!(act_id, id3);
        assert_eq!(act_key, "default");
    }

    #[test]
    fn invoke_action_without_server_is_an_error() {
        let svc = NotificationService::new();
        // Sem servidor rodando, invocar uma ação falha honesto
        // (o app de origem não seria avisado).
        let id = {
            let mut c = svc.center.lock().unwrap();
            c.add(
                "app".to_string(),
                0,
                String::new(),
                "teste".to_string(),
                String::new(),
                vec![NotificationAction {
                    key: "default".to_string(),
                    label: "Abrir".to_string(),
                }],
                Urgency::Normal,
                -1,
            )
        };
        assert!(svc.invoke_action(id, "default").is_err());
        // Sem servidor, nada muda localmente: a notificação fica,
        // para ser dispensada explicitamente (a ação não foi
        // entregue ao app, então não há o que "confirmar").
        assert_eq!(svc.center.lock().unwrap().len(), 1);
        assert!(svc.invoke_action(999, "default").is_err());
    }
}
