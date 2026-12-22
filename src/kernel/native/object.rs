use super::abi::types::{ObjectKind, Signals};
use super::event::Event;
use super::fenetre::Fenetre;
use super::ipc::ChannelEndpoint;
use super::process::ProcessRef;
use super::shm::SharedRegion;
use super::waitset::WaitSet;

pub enum Object {
    Channel(ChannelEndpoint),
    Event(Event),
    WaitSet(WaitSet),
    SharedRegion(SharedRegion),
    Process(ProcessRef),
    /// Capacite de mise a jour : aucun etat, tout est dans le droit porte.
    Update,
    /// Capacite d'affichage (`affichage.rs`) : aucun etat, tout est dans le droit.
    Display,
    /// Fenetre d'application confiee au compositeur (`fenetre.rs`).
    Fenetre(Fenetre),
    /// Capacite graphique (`graphismes.rs`) : aucun etat, tout est dans le droit.
    Graphismes,
    Legacy(ObjectKind),
}

impl Object {
    pub fn kind(&self) -> ObjectKind {
        match self {
            Self::Channel(_) => ObjectKind::Channel,
            Self::Event(_) => ObjectKind::Event,
            Self::WaitSet(_) => ObjectKind::WaitSet,
            Self::SharedRegion(_) => ObjectKind::SharedRegion,
            Self::Process(_) => ObjectKind::Process,
            Self::Update => ObjectKind::Update,
            Self::Display => ObjectKind::Display,
            Self::Fenetre(_) => ObjectKind::Fenetre,
            Self::Graphismes => ObjectKind::Graphismes,
            Self::Legacy(kind) => *kind,
        }
    }

    pub fn signals(&self) -> Signals {
        match self {
            Self::Channel(channel) => channel.signals(),
            Self::Event(event) => event.signals(),
            Self::WaitSet(waitset) => waitset.signals(),
            Self::SharedRegion(region) => region.signals(),
            Self::Process(process) => process.signals(),
            Self::Update => Signals::NONE,
            // BOUCHAUD_ENTREES_RING3_V1 : lisible quand une entree attend.
            Self::Display => super::entrees::signaux(),
            Self::Fenetre(fenetre) => fenetre.signals(),
            Self::Graphismes => Signals::NONE,
            Self::Legacy(_) => Signals::NONE,
        }
    }
}
