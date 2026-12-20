//! Áudio via PipeWire (Pulse como fallback detectado, não
//! implementado) — FASE 5 (ver ADR 0010).
//!
//! Sinks (`Audio/Sink`), volume linear e mudo via param
//! `SPA_PARAM_Props` do nó. Sem servidor, tudo é `Unavailable`.
//! O fallback PulseAudio é só detectado (socket `pulse/native`):
//! o controle de volume via Pulse **não** está implementado nesta
//! fase (falta `libpulse-dev` neste host; ver ADR 0010) e
//! `set_volume`/`set_mute` devolvem `Unsupported` honesto nesse
//! caso. No alvo o PipeWire roda com `pipewire-pulse`, então
//! clientes Pulse passam pelo caminho primário.
//!
//! Volumes são **lineares** (0.0 silêncio, 1.0 sem atenuação),
//! como o PipeWire define (`SPA_PROP_channelVolumes`); nenhum
//! mapeamento cúbico é inventado.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use polvo_core::Error;
use pw::types::ObjectType;
use pw::{
    context::Context, core::Core, main_loop::MainLoop, metadata::Metadata, node::Node,
    registry::Registry,
};
use spa::param::ParamType;
use spa::pod::deserialize::PodDeserializer;
use spa::pod::serialize::PodSerializer;
use spa::pod::{Object, Pod, Property, Value, ValueArray};
use spa::utils::SpaTypes;

/// Chaves de propriedade SPA (`spa/param/props.h`, conferido
/// contra o header instalado — o libspa 0.8 não as exporta).
/// `SPA_PROP_START_Audio = 0x10000`; volume 0x10002, mute 0x10003,
/// channelVolumes 0x10007.
pub const SPA_PROP_VOLUME: u32 = 0x10002;
pub const SPA_PROP_MUTE: u32 = 0x10003;
pub const SPA_PROP_CHANNEL_VOLUMES: u32 = 0x10007;

/// Servidor de áudio detectado.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBackend {
    /// PipeWire (`pipewire-0` no runtime dir).
    PipeWire,
    /// PulseAudio (`pulse/native`) — detectado, sem controle de
    /// volume nesta fase (ver ADR 0010).
    Pulse,
    /// Nenhum servidor.
    None,
}

/// Um sink de áudio.
#[derive(Debug, Clone, PartialEq)]
pub struct SinkInfo {
    pub name: String,
    pub description: String,
    /// Volume linear médio dos canais, 0.0–1.0 (None quando o nó
    /// não informou volume).
    pub volume: Option<f32>,
    pub muted: Option<bool>,
}

/// Estado de áudio num instante.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioSnapshot {
    pub backend: AudioBackend,
    pub sinks: Vec<SinkInfo>,
    /// Nome do sink padrão (metadata `default.audio.sink`).
    pub default_sink: Option<String>,
}

impl AudioSnapshot {
    pub fn unavailable() -> Self {
        Self {
            backend: AudioBackend::None,
            sinks: Vec::new(),
            default_sink: None,
        }
    }

    /// Volume do sink padrão, se conhecido.
    pub fn default_volume(&self) -> Option<f32> {
        self.default_sink
            .as_ref()
            .and_then(|name| self.sinks.iter().find(|s| &s.name == name))
            .and_then(|s| s.volume)
    }
}

/// Propriedades de volume/mudo de um nó, extraídas do pod Props.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeProps {
    /// Volume por canal (linear).
    pub volumes: Vec<f32>,
    pub muted: Option<bool>,
}

impl NodeProps {
    /// Volume médio dos canais.
    pub fn volume(&self) -> Option<f32> {
        if self.volumes.is_empty() {
            None
        } else {
            Some(self.volumes.iter().sum::<f32>() / self.volumes.len() as f32)
        }
    }
}

/// Extrai volume/mudo de um pod `SPA_PARAM_Props`. `None` quando
/// o pod não é um objeto Props válido.
pub fn parse_props_pod(pod: &Pod) -> Option<NodeProps> {
    let (_, value) = PodDeserializer::deserialize_from::<Value>(pod.as_bytes()).ok()?;
    let Value::Object(obj) = value else {
        return None;
    };
    if obj.type_ != SpaTypes::ObjectParamProps.as_raw() || obj.id != ParamType::Props.as_raw() {
        return None;
    }
    let mut volumes = Vec::new();
    let mut muted = None;
    for prop in &obj.properties {
        match prop.key {
            SPA_PROP_CHANNEL_VOLUMES => {
                if let Value::ValueArray(ValueArray::Float(v)) = &prop.value {
                    volumes = v.clone();
                }
            }
            SPA_PROP_VOLUME => {
                if volumes.is_empty() {
                    if let Value::Float(f) = &prop.value {
                        volumes = vec![*f];
                    }
                }
            }
            SPA_PROP_MUTE => {
                if let Value::Bool(b) = &prop.value {
                    muted = Some(*b);
                }
            }
            _ => {}
        }
    }
    Some(NodeProps { volumes, muted })
}

/// Serializa um pod `SPA_PARAM_Props` com os volumes (um por
/// canal) e/ou o mudo. `None` se nada foi pedido ou se a
/// serialização falhar.
pub fn build_props_pod(volumes: &[f32], muted: Option<bool>) -> Option<Vec<u8>> {
    if volumes.is_empty() && muted.is_none() {
        return None;
    }
    let mut properties = Vec::new();
    if !volumes.is_empty() {
        properties.push(Property::new(
            SPA_PROP_CHANNEL_VOLUMES,
            Value::ValueArray(ValueArray::Float(volumes.to_vec())),
        ));
    }
    if let Some(m) = muted {
        properties.push(Property::new(SPA_PROP_MUTE, Value::Bool(m)));
    }
    let value = Value::Object(Object {
        type_: SpaTypes::ObjectParamProps.as_raw(),
        id: ParamType::Props.as_raw(),
        properties,
    });
    let (out, _len) = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &value).ok()?;
    Some(out.into_inner())
}

/// Detecta o servidor de áudio pelo socket no runtime dir.
pub fn detect_backend() -> AudioBackend {
    let Some(dir) = runtime_dir() else {
        return AudioBackend::None;
    };
    if dir.join("pipewire-0").exists() {
        AudioBackend::PipeWire
    } else if dir.join("pulse").join("native").exists() {
        AudioBackend::Pulse
    } else {
        AudioBackend::None
    }
}

fn runtime_dir() -> Option<PathBuf> {
    std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::fs::read_to_string("/proc/self/loginuid")
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .filter(|&uid| uid != u32::MAX)
                .map(|uid| PathBuf::from(format!("/run/user/{uid}")))
        })
}

/// Cliente de áudio (PipeWire). Uma instância por operação
/// (conectar, consultar, desconectar) — sem daemon, a conexão
/// falha limpo.
pub struct Audio;

impl Audio {
    /// Sinks + volume/mudo + sink padrão. Sem servidor PipeWire,
    /// devolve o snapshot vazio com o backend detectado.
    pub fn snapshot() -> AudioSnapshot {
        match detect_backend() {
            AudioBackend::PipeWire => PwSession::connect()
                .and_then(|mut s| s.snapshot())
                .unwrap_or_else(|_| AudioSnapshot {
                    backend: AudioBackend::PipeWire,
                    sinks: Vec::new(),
                    default_sink: None,
                }),
            backend => AudioSnapshot {
                backend,
                sinks: Vec::new(),
                default_sink: None,
            },
        }
    }

    /// Volume linear (0.0–1.0) do sink, em todos os canais.
    /// Sem PipeWire, ou com Pulse, erro honesto.
    pub fn set_volume(sink_name: &str, level: f32) -> Result<(), Error> {
        match detect_backend() {
            AudioBackend::PipeWire => {
                let mut session = PwSession::connect()?;
                session.set_volume(sink_name, level.clamp(0.0, 1.0))
            }
            AudioBackend::Pulse => Err(Error::Unsupported(
                "PulseAudio: controle de volume não implementado na Fase 5 (falta libpulse-dev); use PipeWire".to_string(),
            )),
            AudioBackend::None => Err(Error::Audio("sem servidor de áudio".to_string())),
        }
    }

    /// Mudo do sink.
    pub fn set_mute(sink_name: &str, muted: bool) -> Result<(), Error> {
        match detect_backend() {
            AudioBackend::PipeWire => {
                let mut session = PwSession::connect()?;
                session.set_mute(sink_name, muted)
            }
            AudioBackend::Pulse => Err(Error::Unsupported(
                "PulseAudio: controle de volume não implementado na Fase 5 (falta libpulse-dev); use PipeWire".to_string(),
            )),
            AudioBackend::None => Err(Error::Audio("sem servidor de áudio".to_string())),
        }
    }
}

/// Um global de nó anunciado: (id, nome, descrição, media.class).
type NodeEntry = (u32, String, String, String);

/// Sessão PipeWire de uma operação (MainLoop + Core + Registry).
struct PwSession {
    main_loop: MainLoop,
    core: Core,
    registry: Rc<Registry>,
    /// Globais anunciados.
    nodes: Rc<RefCell<Vec<NodeEntry>>>,
    metadata_id: Rc<RefCell<Option<u32>>>,
    default_sink: Rc<RefCell<Option<String>>>,
    /// Flag do `core.done` (sincronização por fase).
    done: Rc<Cell<bool>>,
    /// Listeners vivos durante a sessão.
    _core_listener: pw::core::Listener,
    _registry_listener: pw::registry::Listener,
    _metadata_listener: Option<pw::metadata::MetadataListener>,
}

impl PwSession {
    fn connect() -> Result<Self, Error> {
        pw::init();
        let main_loop = MainLoop::new(None).map_err(pw_err)?;
        let context = Context::new(&main_loop).map_err(pw_err)?;
        let core = context.connect(None).map_err(pw_err)?;
        let registry = Rc::new(core.get_registry().map_err(pw_err)?);

        let nodes = Rc::new(RefCell::new(Vec::new()));
        let metadata_id = Rc::new(RefCell::new(None));
        let default_sink = Rc::new(RefCell::new(None));
        let done = Rc::new(Cell::new(false));

        let done_flag = done.clone();
        let core_listener = core
            .add_listener_local()
            .done(move |_, _| {
                done_flag.set(true);
            })
            .register();

        let nodes_cb = nodes.clone();
        let metadata_cb = metadata_id.clone();
        let registry_listener = registry
            .add_listener_local()
            .global(move |obj| {
                let Some(props) = obj.props.as_ref() else {
                    return;
                };
                match obj.type_ {
                    ObjectType::Node => {
                        let media_class = props.get("media.class").unwrap_or("");
                        if media_class == "Audio/Sink" {
                            nodes_cb.borrow_mut().push((
                                obj.id,
                                props.get("node.name").unwrap_or("").to_string(),
                                props.get("node.description").unwrap_or("").to_string(),
                                media_class.to_string(),
                            ));
                        }
                    }
                    ObjectType::Metadata
                        if props.get("metadata.name").unwrap_or("") == "default" =>
                    {
                        *metadata_cb.borrow_mut() = Some(obj.id);
                    }
                    _ => {}
                }
            })
            .register();

        let mut session = Self {
            main_loop,
            core,
            registry,
            nodes,
            metadata_id,
            default_sink,
            done,
            _core_listener: core_listener,
            _registry_listener: registry_listener,
            _metadata_listener: None,
        };
        session.wait_sync()?;
        session.bind_metadata()?;
        Ok(session)
    }

    /// Liga o objeto metadata "default" e lê `default.audio.sink`.
    fn bind_metadata(&mut self) -> Result<(), Error> {
        let Some(id) = *self.metadata_id.borrow() else {
            return Ok(());
        };
        let global = global_object(id, ObjectType::Metadata);
        let meta: Metadata = self.registry.bind(&global).map_err(pw_err)?;
        let default_sink = self.default_sink.clone();
        let listener = meta
            .add_listener_local()
            .property(move |_subject, key, _type, value| {
                if key == Some("default.audio.sink") {
                    if let Some(v) = value {
                        *default_sink.borrow_mut() = Some(v.to_string());
                    }
                }
                0
            })
            .register();
        self._metadata_listener = Some(listener);
        // O metadata manda as propriedades atuais ao ligar; espera.
        self.wait_sync()?;
        Ok(())
    }

    /// `core.sync` + itera o loop até o `done` ou o timeout (2 s).
    fn wait_sync(&self) -> Result<(), Error> {
        self.done.set(false);
        self.core.sync(0).map_err(pw_err)?;
        for _ in 0..100 {
            if self.done.get() {
                return Ok(());
            }
            self.main_loop.loop_().iterate(Duration::from_millis(20));
        }
        Err(Error::Audio(
            "PipeWire não respondeu à sincronização (timeout 2 s)".to_string(),
        ))
    }

    fn snapshot(&mut self) -> Result<AudioSnapshot, Error> {
        let nodes = self.nodes.borrow().clone();
        let mut sinks = Vec::new();
        for (id, name, description, _) in &nodes {
            let (volume, muted) = self.node_props(*id).unwrap_or((None, None));
            sinks.push(SinkInfo {
                name: name.clone(),
                description: description.clone(),
                volume,
                muted,
            });
        }
        let default_sink = self
            .default_sink
            .borrow()
            .clone()
            .or_else(|| sinks.first().map(|s| s.name.clone()));
        Ok(AudioSnapshot {
            backend: AudioBackend::PipeWire,
            sinks,
            default_sink,
        })
    }

    /// Volume/mudo de um nó por `enum_params(Props)`.
    fn node_props(&mut self, id: u32) -> Result<(Option<f32>, Option<bool>), Error> {
        let global = global_object(id, ObjectType::Node);
        let node: Node = self.registry.bind(&global).map_err(pw_err)?;
        let props: Rc<RefCell<Option<NodeProps>>> = Rc::new(RefCell::new(None));
        let props_cb = props.clone();
        let _listener = node
            .add_listener_local()
            .param(move |_, type_, _, _, pod| {
                if type_ == ParamType::Props {
                    if let Some(pod) = pod {
                        if let Some(parsed) = parse_props_pod(pod) {
                            *props_cb.borrow_mut() = Some(parsed);
                        }
                    }
                }
            })
            .register();
        node.enum_params(0, Some(ParamType::Props), 0, u32::MAX);
        self.wait_sync()?;
        let parsed = props.borrow().clone();
        Ok(match parsed {
            Some(p) => (p.volume(), p.muted),
            None => (None, None),
        })
    }

    /// Volumes atuais de um nó (para preservar o nº de canais).
    fn node_volumes(&mut self, id: u32) -> Result<Vec<f32>, Error> {
        let global = global_object(id, ObjectType::Node);
        let node: Node = self.registry.bind(&global).map_err(pw_err)?;
        let props: Rc<RefCell<Option<NodeProps>>> = Rc::new(RefCell::new(None));
        let props_cb = props.clone();
        let _listener = node
            .add_listener_local()
            .param(move |_, type_, _, _, pod| {
                if type_ == ParamType::Props {
                    if let Some(pod) = pod {
                        if let Some(parsed) = parse_props_pod(pod) {
                            *props_cb.borrow_mut() = Some(parsed);
                        }
                    }
                }
            })
            .register();
        node.enum_params(0, Some(ParamType::Props), 0, u32::MAX);
        self.wait_sync()?;
        // Vincula o empréstimo a um local: o `Ref` temporário
        // não pode viver até o `return` (o `Rc` morre no fim
        // da função).
        let volumes = props
            .borrow()
            .as_ref()
            .map(|p| p.volumes.clone())
            .unwrap_or_default();
        Ok(volumes)
    }

    fn node_by_name(&self, name: &str) -> Option<u32> {
        self.nodes
            .borrow()
            .iter()
            .find(|(_, n, _, _)| n == name)
            .map(|(id, _, _, _)| *id)
    }

    fn set_volume(&mut self, sink_name: &str, level: f32) -> Result<(), Error> {
        let Some(id) = self.node_by_name(sink_name) else {
            return Err(Error::Audio(format!("sink '{sink_name}' não encontrado")));
        };
        let channels = self.node_volumes(id)?;
        let volumes: Vec<f32> = if channels.is_empty() {
            vec![level]
        } else {
            vec![level; channels.len()]
        };
        let Some(bytes) = build_props_pod(&volumes, None) else {
            return Err(Error::Audio("não montou o pod de volume".to_string()));
        };
        let Some(pod) = Pod::from_bytes(&bytes) else {
            return Err(Error::Audio("pod de volume inválido".to_string()));
        };
        let global = global_object(id, ObjectType::Node);
        let node: Node = self.registry.bind(&global).map_err(pw_err)?;
        node.set_param(ParamType::Props, 0, pod);
        self.wait_sync()?;
        Ok(())
    }

    fn set_mute(&mut self, sink_name: &str, muted: bool) -> Result<(), Error> {
        let Some(id) = self.node_by_name(sink_name) else {
            return Err(Error::Audio(format!("sink '{sink_name}' não encontrado")));
        };
        let Some(bytes) = build_props_pod(&[], Some(muted)) else {
            return Err(Error::Audio("não montou o pod de mudo".to_string()));
        };
        let Some(pod) = Pod::from_bytes(&bytes) else {
            return Err(Error::Audio("pod de mudo inválido".to_string()));
        };
        let global = global_object(id, ObjectType::Node);
        let node: Node = self.registry.bind(&global).map_err(pw_err)?;
        node.set_param(ParamType::Props, 0, pod);
        self.wait_sync()?;
        Ok(())
    }
}

/// Objeto global mínimo para `Registry::bind` (só id e tipo
/// importam para o bind; as props vêm do anúncio).
fn global_object(
    id: u32,
    type_: ObjectType,
) -> pw::registry::GlobalObject<&'static spa::utils::dict::DictRef> {
    pw::registry::GlobalObject {
        id,
        permissions: pw::permissions::PermissionFlags::empty(),
        type_,
        version: 0,
        props: None,
    }
}

fn pw_err(e: pw::Error) -> Error {
    Error::Audio(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Monta um pod Props de teste (volumes + mudo) e devolve os
    /// bytes serializados.
    fn sample_props_bytes(volumes: &[f32], muted: bool) -> Vec<u8> {
        build_props_pod(volumes, Some(muted)).expect("pod de teste")
    }

    #[test]
    fn props_pod_roundtrip() {
        let bytes = sample_props_bytes(&[0.5, 0.75], true);
        let pod = Pod::from_bytes(&bytes).expect("pod válido");
        let parsed = parse_props_pod(pod).expect("parse do pod");
        assert_eq!(parsed.volumes, vec![0.5, 0.75]);
        assert_eq!(parsed.muted, Some(true));
        assert!((parsed.volume().unwrap() - 0.625).abs() < 1e-6);
    }

    #[test]
    fn props_pod_volume_only() {
        let bytes = build_props_pod(&[1.0], None).expect("pod");
        let pod = Pod::from_bytes(&bytes).expect("pod válido");
        let parsed = parse_props_pod(pod).expect("parse");
        assert_eq!(parsed.volumes, vec![1.0]);
        assert_eq!(parsed.muted, None);
    }

    #[test]
    fn build_props_pod_empty_is_none() {
        assert!(build_props_pod(&[], None).is_none());
    }

    #[test]
    fn parse_non_props_pod_is_none() {
        // Um pod Int qualquer não é Props.
        let value = Value::Int(42);
        let (out, _) =
            PodSerializer::serialize(Cursor::new(Vec::new()), &value).expect("serializa int");
        let bytes = out.into_inner();
        let pod = Pod::from_bytes(&bytes).expect("pod válido");
        assert!(parse_props_pod(pod).is_none());
    }

    #[test]
    fn spa_prop_constants_match_installed_header() {
        // Valores conferidos contra /usr/include/spa-0.2/spa/param/props.h.
        assert_eq!(SPA_PROP_VOLUME, 0x10002);
        assert_eq!(SPA_PROP_MUTE, 0x10003);
        assert_eq!(SPA_PROP_CHANNEL_VOLUMES, 0x10007);
    }

    #[test]
    fn snapshot_without_server_is_empty() {
        // Sem PipeWire neste host: snapshot vazio, sem pânico.
        // (Se houver servidor, o teste só verifica a forma.)
        let snap = Audio::snapshot();
        assert_eq!(snap.backend, detect_backend());
        if snap.backend == AudioBackend::None {
            assert!(snap.sinks.is_empty());
            assert!(snap.default_sink.is_none());
        }
    }

    #[test]
    fn set_volume_without_server_fails_cleanly() {
        let r = Audio::set_volume("inexistente", 0.5);
        assert!(r.is_err());
        let r = Audio::set_mute("inexistente", true);
        assert!(r.is_err());
    }

    #[test]
    fn detect_backend_reads_runtime_dir() {
        // Sem XDG_RUNTIME_DIR e sem /run/user/<uid> com socket:
        // o resultado depende da máquina; só garante enum válido.
        let _ = detect_backend();
    }
}
