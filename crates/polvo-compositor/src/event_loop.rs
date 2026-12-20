//! Loop de eventos do compositor próprio (calloop).
//!
//! Fase 11 (ADR 0020): o `CompositorLoop` é o loop contínuo do
//! compositor — fontes de eventos (timers, sinais, sockets), em
//! vez das sondas pontuais da Fase 10. Ele é genérico sobre o
//! dado do loop (`D`): a sessão local usa `SessionData`
//! (ver `local_session.rs`); os testes usam contadores.
//!
//! Pin: calloop 0.14.4 (ver ADR 0017 e o `Cargo.lock`) — a
//! 0.14.5 exige Rust 1.86, acima do 1.85.1 do Debian 13. O
//! `smithay` reexporta o mesmo calloop (`smithay::reexports::
//! calloop`); aqui se usa o crate direto, mesma versão do lock.

use std::time::Duration;

use calloop::signals::{Signal, Signals};
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, LoopHandle, LoopSignal, RegistrationToken};
use polvo_core::{Error, Result};

/// O loop de eventos do compositor, genérico sobre o dado `D`
/// que as fontes de eventos recebem e mutam.
///
/// O `'static` do `EventLoop` é o que permite guardar o
/// `LoopHandle` em fontes que vivem o loop inteiro (ex.:
/// `X11Wm::start_wm` exige `LoopHandle<'static, D>`).
pub struct CompositorLoop<D: 'static> {
    event_loop: EventLoop<'static, D>,
}

impl<D: 'static> CompositorLoop<D> {
    /// Loop novo (vazio: nenhuma fonte registrada).
    pub fn new() -> Result<Self> {
        let event_loop =
            EventLoop::try_new().map_err(|e| Error::Compositor(format!("loop de eventos: {e}")))?;
        Ok(Self { event_loop })
    }

    /// Handle para registrar fontes (timers, sinais, sockets).
    /// É `'static`: pode ser guardado nas fontes do loop (ex.:
    /// o `X11Wm` do XWayland, ver `xwayland.rs`).
    pub fn handle(&self) -> LoopHandle<'static, D> {
        self.event_loop.handle()
    }

    /// Sinal para parar/acordar o loop de fora de uma fonte
    /// (o `run` só termina quando ele é acionado, ou o timeout
    /// de cada `dispatch` expira).
    pub fn loop_signal(&self) -> LoopSignal {
        self.event_loop.get_signal()
    }

    /// Despacha os eventos prontos uma vez, esperando no máximo
    /// `timeout`. É o passo do `run`; os testes o usam direto.
    pub fn dispatch(&mut self, timeout: Duration, data: &mut D) -> Result<()> {
        self.event_loop
            .dispatch(timeout, data)
            .map_err(|e| Error::Compositor(format!("loop de eventos: {e}")))
    }

    /// Roda o loop até o `LoopSignal` parar ou o `timeout` de
    /// cada `dispatch` expirar sem eventos. O `callback` roda
    /// entre cada `dispatch` (é o ponto do `tick` do shell na
    /// sessão local). Com `timeout = None`, espera sem limite.
    pub fn run<F>(&mut self, timeout: Option<Duration>, data: &mut D, callback: F) -> Result<()>
    where
        F: FnMut(&mut D),
    {
        self.event_loop
            .run(timeout, data, callback)
            .map_err(|e| Error::Compositor(format!("loop de eventos: {e}")))
    }

    /// Timer de um disparo: `callback` roda uma vez após
    /// `delay` e o timer morre.
    pub fn insert_oneshot_timer<F>(
        &self,
        delay: Duration,
        mut callback: F,
    ) -> Result<RegistrationToken>
    where
        F: FnMut(&mut D) + 'static,
    {
        let timer = Timer::from_duration(delay);
        self.handle()
            .insert_source(timer, move |_, _, data| {
                callback(data);
                TimeoutAction::Drop
            })
            .map_err(|e| Error::Compositor(format!("timer do loop: {e}")))
    }

    /// Timer periódico: `callback` roda a cada `interval`
    /// (o primeiro disparo é após `interval`, não imediato).
    pub fn insert_periodic_timer<F>(
        &self,
        interval: Duration,
        mut callback: F,
    ) -> Result<RegistrationToken>
    where
        F: FnMut(&mut D) + 'static,
    {
        let timer = Timer::from_duration(interval);
        self.handle()
            .insert_source(timer, move |_, _, data| {
                callback(data);
                TimeoutAction::ToDuration(interval)
            })
            .map_err(|e| Error::Compositor(format!("timer do loop: {e}")))
    }

    /// Sinais de término (SIGINT/SIGTERM): ao chegar um deles,
    /// o loop para (`LoopSignal::stop`) — o `run` retorna e a
    /// sessão pode desligar limpo. O sinal não mata o processo
    /// na hora: o callback é quem decide parar o loop.
    pub fn insert_signals(&self) -> Result<RegistrationToken> {
        let signals = Signals::new(&[Signal::SIGINT, Signal::SIGTERM])
            .map_err(|e| Error::Compositor(format!("sinais do loop: {e}")))?;
        let signal = self.loop_signal();
        self.handle()
            .insert_source(signals, move |_, _, _| {
                signal.stop();
            })
            .map_err(|e| Error::Compositor(format!("sinais do loop: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    /// Dado de teste: contadores que as fontes incrementam.
    #[derive(Default)]
    struct Counters {
        oneshot: u32,
        periodic: u32,
        stopped: bool,
    }

    #[test]
    fn dispatch_without_sources_returns_quickly() {
        let mut compositor_loop = CompositorLoop::<Counters>::new().unwrap();
        let mut data = Counters::default();
        let start = std::time::Instant::now();
        compositor_loop
            .dispatch(Duration::from_millis(10), &mut data)
            .unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(data.oneshot, 0);
    }

    #[test]
    fn oneshot_timer_fires_once() {
        let mut compositor_loop = CompositorLoop::<Counters>::new().unwrap();
        compositor_loop
            .insert_oneshot_timer(Duration::from_millis(5), |data| {
                data.oneshot += 1;
            })
            .unwrap();
        let mut data = Counters::default();
        for _ in 0..10 {
            compositor_loop
                .dispatch(Duration::from_millis(20), &mut data)
                .unwrap();
            if data.oneshot == 1 {
                break;
            }
        }
        assert_eq!(data.oneshot, 1);
        // Despachos depois do disparo não repetem o timer.
        for _ in 0..3 {
            compositor_loop
                .dispatch(Duration::from_millis(10), &mut data)
                .unwrap();
        }
        assert_eq!(data.oneshot, 1);
    }

    #[test]
    fn periodic_timer_fires_repeatedly() {
        let mut compositor_loop = CompositorLoop::<Counters>::new().unwrap();
        compositor_loop
            .insert_periodic_timer(Duration::from_millis(5), |data| {
                data.periodic += 1;
            })
            .unwrap();
        let mut data = Counters::default();
        for _ in 0..20 {
            compositor_loop
                .dispatch(Duration::from_millis(20), &mut data)
                .unwrap();
            if data.periodic >= 3 {
                break;
            }
        }
        assert!(data.periodic >= 3, "periodic: {}", data.periodic);
    }

    #[test]
    fn loop_signal_stops_run() {
        let mut compositor_loop = CompositorLoop::<Counters>::new().unwrap();
        let signal = compositor_loop.loop_signal();
        // Rede de segurança: se a parada não chegar, o timer
        // para o loop após 2 s e o teste FALHA (em vez de
        // travar o `cargo test` para sempre).
        let timed_out = Arc::new(AtomicBool::new(false));
        let timed_out_clone = Arc::clone(&timed_out);
        let safety_signal = compositor_loop.loop_signal();
        compositor_loop
            .insert_oneshot_timer(Duration::from_secs(2), move |_| {
                timed_out_clone.store(true, Ordering::SeqCst);
                safety_signal.stop();
            })
            .unwrap();
        // Para o loop de fora, após um atraso curto.
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_clone = Arc::clone(&stopped);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            signal.stop();
            stopped_clone.store(true, Ordering::SeqCst);
        });
        let mut data = Counters::default();
        let start = std::time::Instant::now();
        compositor_loop
            .run(Some(Duration::from_millis(100)), &mut data, |_| {})
            .unwrap();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(stopped.load(Ordering::SeqCst));
        assert!(
            !timed_out.load(Ordering::SeqCst),
            "a parada não chegou; o timer de segurança parou o loop"
        );
        data.stopped = true;
        assert!(data.stopped);
    }

    #[test]
    fn sigterm_stops_run() {
        let mut compositor_loop = CompositorLoop::<Counters>::new().unwrap();
        compositor_loop.insert_signals().unwrap();
        // Rede de segurança: se o sinal não chegar, o timer
        // para o loop após 2 s e o teste FALHA (em vez de
        // travar o `cargo test` para sempre).
        let timed_out = Arc::new(AtomicBool::new(false));
        let timed_out_clone = Arc::clone(&timed_out);
        let safety_signal = compositor_loop.loop_signal();
        compositor_loop
            .insert_oneshot_timer(Duration::from_secs(2), move |_| {
                timed_out_clone.store(true, Ordering::SeqCst);
                safety_signal.stop();
            })
            .unwrap();
        // O SIGTERM é disparado por um timer do próprio loop,
        // ou seja, NA thread do loop: o `Signals::new` bloqueia
        // o sinal nessa thread e o signalfd só o vê se ele for
        // dirigido a ela. Um `raise` numa thread externa manda
        // o sinal para a thread errada (ficava pendente lá e o
        // loop nunca parava — travava o `cargo test`); um
        // `kill(getpid())` é dirigido ao processo e poderia
        // cair numa thread de outro teste e matar o processo.
        compositor_loop
            .insert_oneshot_timer(Duration::from_millis(50), |_| unsafe {
                libc::raise(libc::SIGTERM);
            })
            .unwrap();
        let mut data = Counters::default();
        let start = std::time::Instant::now();
        compositor_loop
            .run(Some(Duration::from_millis(100)), &mut data, |_| {})
            .unwrap();
        // Sem o sinal, o `run` só terminaria pelo timeout de
        // cada `dispatch` — mas o loop em si não pararia; aqui
        // ele parou pelo sinal bem antes de 5 s.
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(
            !timed_out.load(Ordering::SeqCst),
            "o sinal não parou o loop; o timer de segurança parou"
        );
    }
}
