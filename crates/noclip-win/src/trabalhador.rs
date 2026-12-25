//! Thread única do motor: fila de comandos, conexão com a IA, memória e encerramento ocioso.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use noclip_core::agente::Agentes;
use noclip_core::cancelamento::Cancelamento;
use noclip_core::config::Config;
use noclip_core::contrato::{
    Clock, Command, Connection, Decider, DiagError, DoneKind, Event, Hands, Icon, Mode, Model,
    ModelError, Phase, Screen,
};
use noclip_core::controle::Controle;
use noclip_core::medidas::Medidas;
use noclip_core::memoria::Memoria;
use noclip_core::motor::{Motor, Tarefa};
use noclip_core::voz::Wav;

const PRAZO_OCIOSO: Duration = Duration::from_secs(30 * 60);
const MSG_SEM_CONEXAO: &str = "Conecte a IA para eu trabalhar.";
const MSG_FALHA_CORPO: &str = "Não foi possível iniciar o controle do PC.";
const MSG_REABRINDO: &str = "Reabrindo a IA…";
const MSG_CANCELADO: &str = "Cancelado pelo usuário.";
const MSG_NAO_ENCONTRADO: &str = "O programa da IA não foi encontrado.";

/// O que o motor usa do computador. Nasce na thread do motor.
pub struct Corpo {
    pub screen: Box<dyn Screen>,
    pub hands: Box<dyn Hands>,
    pub clock: Box<dyn Clock>,
    pub decider: Option<Box<dyn Decider>>,
    pub agentes: Option<Box<dyn Agentes>>,
    /// Chamado antes de cada tarefa: a vigia do teclado passa a avisar este controle.
    pub nova_tarefa: Box<dyn FnMut(&Controle)>,
    /// Adianta lista de aplicativos, controles e rede. Uma falha aqui não aparece para a pessoa.
    /// Deve só dar a partida e voltar: um pedido feito nesse meio tempo espera por isto.
    pub aquecer: Box<dyn FnMut(&Cancelamento)>,
}

pub struct Pecas {
    pub config: Arc<Config>,
    pub metrics: Arc<Medidas>,
    pub emit: Box<dyn Fn(Event) + Send>,
    pub conexao: Box<dyn Conexao>,
    pub corpo: Box<dyn FnMut() -> Result<Corpo, DiagError> + Send>,
}

/// Achar, baixar e abrir o programa da IA.
pub trait Conexao: Send {
    fn localizar(&mut self, c: &Cancelamento) -> Option<PathBuf>;
    /// O texto e o `can_download` de `Connection::Missing`.
    fn falta(&self) -> (String, bool);
    fn baixar(&mut self, avisar: &mut dyn FnMut(&str), c: &Cancelamento)
    -> Result<PathBuf, String>;
    fn conectar(
        &mut self,
        exe: &Path,
        pode_entrar: bool,
        avisar: &mut dyn FnMut(&str),
        c: &Cancelamento,
    ) -> Result<Box<dyn Model>, ModelError>;
}

enum Item {
    Connect {
        attempt: u64,
        download: bool,
        cancel: Cancelamento,
    },
    Disconnect,
    Run(Pedido),
    Quit,
}

#[derive(Default)]
struct EstadoCompartilhado {
    fila: VecDeque<Item>,
    acordar_pendente: bool,
    encerrado: bool,
    terminou: bool,
    tarefa_atual: Option<(u64, Controle)>,
    conexao_cancel: Option<Cancelamento>,
}

struct Compartilhado {
    estado: Mutex<EstadoCompartilhado>,
    cv_fila: Condvar,
    cv_fim: Condvar,
}

impl Compartilhado {
    fn novo() -> Self {
        Self {
            estado: Mutex::new(EstadoCompartilhado::default()),
            cv_fila: Condvar::new(),
            cv_fim: Condvar::new(),
        }
    }
}

fn travar<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

enum EstadoIa {
    Desconectado,
    Aberta {
        model: Box<dyn Model>,
        attempt: u64,
        ocioso_desde: Instant,
    },
    /// Fechou por falta de uso. Para a interface, continua conectada.
    Dormindo {
        attempt: u64,
    },
}

impl EstadoIa {
    fn aberta(model: Box<dyn Model>, attempt: u64) -> Self {
        Self::Aberta {
            model,
            attempt,
            ocioso_desde: Instant::now(),
        }
    }
}

enum Proximo {
    Item(Item),
    Acordar,
    Ocioso,
}

/// Interface sem bloqueio para a thread única do motor.
pub struct Trabalhador {
    comp: Arc<Compartilhado>,
    metrics: Arc<Medidas>,
    /// O da última tarefa: o próximo continua a numeração dos cartões dele.
    controle: Controle,
    thread: Option<JoinHandle<()>>,
}

impl Trabalhador {
    pub fn iniciar(pecas: Pecas) -> std::io::Result<Self> {
        Self::iniciar_com_prazo(pecas, PRAZO_OCIOSO)
    }

    #[doc(hidden)]
    pub fn iniciar_com_prazo(pecas: Pecas, prazo_ocioso: Duration) -> std::io::Result<Self> {
        let comp = Arc::new(Compartilhado::novo());
        let metrics = Arc::clone(&pecas.metrics);
        let da_thread = Arc::clone(&comp);
        let handle = thread::Builder::new()
            .name("noclip-motor".into())
            .spawn(move || {
                Oficina {
                    pecas,
                    comp: da_thread,
                    prazo_ocioso,
                    ia: EstadoIa::Desconectado,
                    corpo: None,
                    memoria: Memoria::default(),
                }
                .trabalhar()
            })?;
        Ok(Self {
            comp,
            metrics,
            controle: Controle::default(),
            thread: Some(handle),
        })
    }

    /// Volta na hora, sempre.
    pub fn enviar(&mut self, cmd: Command) {
        match cmd {
            Command::Cancel => {
                let atual = {
                    let mut st = travar(&self.comp.estado);
                    if st.encerrado {
                        return;
                    }
                    st.tarefa_atual.take().map(|(_, c)| c)
                };
                if let Some(c) = atual {
                    c.cancel(MSG_CANCELADO);
                    self.metrics.inc("tasks_cancelled", 1);
                }
            }
            Command::Pause => {
                if let Some(c) = self.controle_atual() {
                    c.pause();
                }
            }
            Command::Resume => {
                if let Some(c) = self.controle_atual() {
                    c.resume();
                }
            }
            Command::Steer { text, audio } => {
                if let Some(c) = self.controle_atual() {
                    c.steer(text, audio);
                    self.metrics.inc("steers", 1);
                }
            }
            Command::Answer { id, ok } => {
                if let Some(c) = self.controle_atual() {
                    c.answer(id, ok);
                }
            }
            Command::Run {
                task,
                text,
                mode,
                audio,
            } => {
                // Criado sem a trava: nunca se prende uma dentro da outra.
                let (novo, cancel) = self.controle.next_task();
                let anterior = {
                    let mut st = travar(&self.comp.estado);
                    if st.encerrado {
                        return;
                    }
                    st.fila.push_back(Item::Run(Pedido {
                        task,
                        text,
                        mode,
                        audio,
                        controle: novo.clone(),
                        cancel,
                    }));
                    self.comp.cv_fila.notify_one();
                    st.tarefa_atual.replace((task, novo.clone()))
                };
                self.controle = novo;
                if let Some((_, c_ant)) = anterior {
                    c_ant.cancel(MSG_CANCELADO);
                }
                self.metrics.inc("tasks_started", 1);
            }
            Command::Connect { attempt, download } => {
                let cancel = Cancelamento::novo();
                let (ant_conn, ant_task) = {
                    let mut st = travar(&self.comp.estado);
                    if st.encerrado {
                        return;
                    }
                    let ant_conn = st.conexao_cancel.replace(cancel.clone());
                    let ant_task = st.tarefa_atual.take().map(|(_, c)| c);
                    st.acordar_pendente = false;
                    st.fila.push_back(Item::Connect {
                        attempt,
                        download,
                        cancel,
                    });
                    self.comp.cv_fila.notify_one();
                    (ant_conn, ant_task)
                };
                if let Some(c) = ant_conn {
                    c.cancelar();
                }
                if let Some(c) = ant_task {
                    c.cancel(MSG_CANCELADO);
                }
            }
            Command::Disconnect => {
                let (ant_conn, ant_task) = {
                    let mut st = travar(&self.comp.estado);
                    if st.encerrado {
                        return;
                    }
                    let ant_conn = st.conexao_cancel.take();
                    let ant_task = st.tarefa_atual.take().map(|(_, c)| c);
                    st.acordar_pendente = false;
                    st.fila.push_back(Item::Disconnect);
                    self.comp.cv_fila.notify_one();
                    (ant_conn, ant_task)
                };
                if let Some(c) = ant_conn {
                    c.cancelar();
                }
                if let Some(c) = ant_task {
                    c.cancel(MSG_CANCELADO);
                }
            }
            Command::Quit => {
                self.sinalizar_quit();
            }
        }
    }

    /// A pessoa abriu o campo ou começou a falar: reabre a IA se ela fechou por falta de uso.
    pub fn acordar(&mut self) {
        let mut st = travar(&self.comp.estado);
        if st.encerrado {
            return;
        }
        if !st.acordar_pendente {
            st.acordar_pendente = true;
            self.comp.cv_fila.notify_one();
        }
    }

    /// Cancela tudo e espera no máximo `prazo`. `false` se a thread ainda não terminou.
    pub fn encerrar(mut self, prazo: Duration) -> bool {
        self.sinalizar_quit();
        let fim = Instant::now() + prazo;
        let terminou = {
            let mut st = travar(&self.comp.estado);
            while !st.terminou {
                let Some(restante) = fim.checked_duration_since(Instant::now()) else {
                    break;
                };
                let (novo_st, _) = self
                    .comp
                    .cv_fim
                    .wait_timeout(st, restante)
                    .unwrap_or_else(PoisonError::into_inner);
                st = novo_st;
            }
            st.terminou
        };
        if terminou && let Some(h) = self.thread.take() {
            let _ = h.join();
        }
        terminou
    }

    fn controle_atual(&self) -> Option<Controle> {
        let st = travar(&self.comp.estado);
        if st.encerrado {
            return None;
        }
        st.tarefa_atual.as_ref().map(|(_, c)| c.clone())
    }

    fn sinalizar_quit(&self) {
        let (ant_conn, ant_task) = {
            let mut st = travar(&self.comp.estado);
            if st.encerrado {
                return;
            }
            st.encerrado = true;
            st.acordar_pendente = false;
            let ant_conn = st.conexao_cancel.take();
            let ant_task = st.tarefa_atual.take().map(|(_, c)| c);
            st.fila.push_back(Item::Quit);
            self.comp.cv_fila.notify_one();
            (ant_conn, ant_task)
        };
        if let Some(c) = ant_conn {
            c.cancelar();
        }
        if let Some(c) = ant_task {
            c.cancel(MSG_CANCELADO);
        }
    }
}

impl Drop for Trabalhador {
    fn drop(&mut self) {
        self.sinalizar_quit();
    }
}

/// O que vive na thread do motor.
struct Oficina {
    pecas: Pecas,
    comp: Arc<Compartilhado>,
    prazo_ocioso: Duration,
    ia: EstadoIa,
    corpo: Option<Corpo>,
    memoria: Memoria,
}

/// Uma tarefa tirada da fila.
struct Pedido {
    task: u64,
    text: String,
    mode: Mode,
    audio: Option<Wav>,
    controle: Controle,
    cancel: Cancelamento,
}

impl Pedido {
    fn motivo(&self) -> String {
        self.controle
            .reason()
            .unwrap_or_else(|| MSG_CANCELADO.to_owned())
    }
}

impl Oficina {
    fn trabalhar(mut self) {
        loop {
            match self.proximo() {
                Proximo::Acordar => self.acordar(),
                Proximo::Ocioso => {
                    if let EstadoIa::Aberta { attempt, .. } = self.ia {
                        self.ia = EstadoIa::Dormindo { attempt };
                    }
                }
                Proximo::Item(Item::Connect {
                    attempt,
                    download,
                    cancel,
                }) => {
                    self.esquecer();
                    if let Err(state) = self.conectar(attempt, download, &cancel)
                        && !cancel.cancelado()
                    {
                        self.avisar_conexao(attempt, state);
                    }
                }
                Proximo::Item(Item::Disconnect) => self.esquecer(),
                Proximo::Item(Item::Run(pedido)) => self.rodar(pedido),
                // O que estava na fila já saiu antes: depois do `Quit` nada mais entra.
                Proximo::Item(Item::Quit) => break,
            }
        }
        let comp = Arc::clone(&self.comp);
        drop(self);
        travar(&comp.estado).terminou = true;
        comp.cv_fim.notify_all();
    }

    /// Dorme até chegar algo ou até a IA completar o prazo sem uso.
    fn proximo(&self) -> Proximo {
        let mut st = travar(&self.comp.estado);
        loop {
            if let Some(item) = st.fila.pop_front() {
                return Proximo::Item(item);
            }
            if std::mem::take(&mut st.acordar_pendente) {
                return Proximo::Acordar;
            }
            st = match &self.ia {
                EstadoIa::Aberta { ocioso_desde, .. } => {
                    let resta = self.prazo_ocioso.saturating_sub(ocioso_desde.elapsed());
                    if resta.is_zero() {
                        return Proximo::Ocioso;
                    }
                    self.comp
                        .cv_fila
                        .wait_timeout(st, resta)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                _ => self
                    .comp
                    .cv_fila
                    .wait(st)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }

    fn avisar_conexao(&self, attempt: u64, state: Connection) {
        (self.pecas.emit)(Event::Connection { attempt, state });
    }

    /// Solta a IA e a conversa.
    fn esquecer(&mut self) {
        self.ia = EstadoIa::Desconectado;
        self.memoria = Memoria::default();
    }

    /// O `Err` é o desfecho a mostrar. Quem chama o ignora se a tentativa foi cancelada.
    fn conectar(
        &mut self,
        attempt: u64,
        download: bool,
        cancel: &Cancelamento,
    ) -> Result<(), Connection> {
        let falhou = |text: String| Connection::Failed { text };
        let Pecas {
            emit,
            conexao,
            corpo: criar_corpo,
            ..
        } = &mut self.pecas;
        let mut avisar = |texto: &str| {
            if !cancel.cancelado() {
                emit(Event::Connection {
                    attempt,
                    state: Connection::Progress { text: texto.into() },
                })
            }
        };
        if cancel.cancelado() {
            return Ok(());
        }
        let exe = match conexao.localizar(cancel) {
            _ if cancel.cancelado() => return Ok(()),
            Some(exe) => exe,
            None => {
                let (text, can_download) = conexao.falta();
                if !can_download {
                    return Err(Connection::PrecisaInstalar);
                }
                if !download {
                    return Err(Connection::Missing { text, can_download });
                }
                conexao.baixar(&mut avisar, cancel).map_err(falhou)?
            }
        };
        if cancel.cancelado() {
            return Ok(());
        }
        let mut model = match conexao.conectar(&exe, true, &mut avisar, cancel) {
            Ok(model) => model,
            Err(ModelError::Cancelled) => return Ok(()),
            Err(ModelError::Login(_)) => return Err(Connection::PrecisaEntrar),
            Err(ModelError::Gone(text) | ModelError::Retry(text)) => return Err(falhou(text)),
        };
        if cancel.cancelado() {
            return Ok(());
        }
        let corpo = match &mut self.corpo {
            Some(corpo) => corpo,
            vazio => {
                let novo = criar_corpo().map_err(|_| falhou(MSG_FALHA_CORPO.into()))?;
                vazio.insert(novo)
            }
        };
        if cancel.cancelado() {
            return Ok(());
        }
        emit(Event::Connection {
            attempt,
            state: Connection::Connected {
                model: model.label().to_owned(),
                audio: model.accepts_audio(),
            },
        });
        (corpo.aquecer)(cancel);
        if !cancel.cancelado() {
            model.warm()
        }
        self.ia = EstadoIa::aberta(model, attempt);
        Ok(())
    }

    /// Reabre a IA que fechou por falta de uso. Não baixa nem pede login.
    fn reabrir(&mut self, attempt: u64, cancel: &Cancelamento) -> Result<(), ModelError> {
        let conexao = &mut self.pecas.conexao;
        let Some(exe) = conexao.localizar(cancel) else {
            let (text, _) = conexao.falta();
            return Err(ModelError::Gone(if text.is_empty() {
                MSG_NAO_ENCONTRADO.into()
            } else {
                text
            }));
        };
        if cancel.cancelado() {
            return Err(ModelError::Cancelled);
        }
        let model = conexao.conectar(&exe, false, &mut |_| {}, cancel)?;
        if cancel.cancelado() {
            return Err(ModelError::Cancelled);
        }
        self.ia = EstadoIa::aberta(model, attempt);
        Ok(())
    }

    fn acordar(&mut self) {
        match &mut self.ia {
            EstadoIa::Aberta { ocioso_desde, .. } => *ocioso_desde = Instant::now(),
            &mut EstadoIa::Dormindo { attempt } => {
                let cancel = Cancelamento::novo();
                {
                    let mut st = travar(&self.comp.estado);
                    // Quem chegou à fila decide: um `Run` reabre sozinho, um `Disconnect` não quer.
                    if st.encerrado || !st.fila.is_empty() {
                        return;
                    }
                    st.conexao_cancel = Some(cancel.clone());
                }
                // Falhou? O próximo pedido tenta de novo e conta o motivo.
                let _ = self.reabrir(attempt, &cancel);
            }
            EstadoIa::Desconectado => {}
        }
    }

    /// Cada pedido termina com exatamente um `Event::Done`.
    fn rodar(&mut self, pedido: Pedido) {
        let (kind, text) = self
            .executar(&pedido)
            .unwrap_or_else(|text| (DoneKind::Error, text));
        let task = pedido.task;
        drop(pedido);
        {
            // Antes do aviso: depois dele, um comando atrasado não acha mais tarefa.
            let mut st = travar(&self.comp.estado);
            if st.tarefa_atual.as_ref().is_some_and(|(id, _)| *id == task) {
                st.tarefa_atual = None;
            }
        }
        (self.pecas.emit)(Event::Done { task, kind, text });
    }

    fn executar(&mut self, pedido: &Pedido) -> Result<(DoneKind, String), String> {
        if pedido.cancel.cancelado() {
            return Err(pedido.motivo());
        }
        if let EstadoIa::Dormindo { attempt } = self.ia {
            (self.pecas.emit)(Event::Activity {
                task: pedido.task,
                text: MSG_REABRINDO.into(),
                icon: Some(Icon::Globo),
                phase: Phase::Pensando,
            });
            let result = self.reabrir(attempt, &pedido.cancel);
            if pedido.cancel.cancelado() {
                return Err(pedido.motivo());
            }
            match result {
                Ok(()) => {}
                Err(ModelError::Cancelled) => return Err(pedido.motivo()),
                Err(ModelError::Gone(text) | ModelError::Login(text) | ModelError::Retry(text)) => {
                    self.esquecer();
                    self.avisar_conexao(attempt, Connection::Disconnected);
                    return Err(text);
                }
            }
        }
        let (
            EstadoIa::Aberta {
                model,
                attempt,
                ocioso_desde,
            },
            Some(corpo),
        ) = (&mut self.ia, &mut self.corpo)
        else {
            return Err(MSG_SEM_CONEXAO.into());
        };

        (corpo.nova_tarefa)(&pedido.controle);
        let mut tarefa = Tarefa::default();
        tarefa.id = pedido.task;
        let mut motor = Motor {
            screen: &mut *corpo.screen,
            hands: &mut *corpo.hands,
            clock: &*corpo.clock,
            decider: corpo.decider.as_mut().map(|d| &mut **d as &mut dyn Decider),
            agentes: corpo.agentes.as_mut().map(|a| &mut **a as &mut dyn Agentes),
            controle: pedido.controle.clone(),
            cancel: pedido.cancel.clone(),
            config: &self.pecas.config,
            metrics: &self.pecas.metrics,
            emit: &mut |ev| (self.pecas.emit)(ev),
            task: tarefa,
        };
        let (text, audio) = (&pedido.text, pedido.audio.as_ref());
        let result = match pedido.mode {
            Mode::Mostrar => motor.run_mostrar(&mut **model, &mut self.memoria, text, audio),
            modo => {
                let confirm_all = modo == Mode::Manual;
                motor.run(&mut **model, &mut self.memoria, text, audio, confirm_all)
            }
        };
        if model.alive() {
            *ocioso_desde = Instant::now();
        } else {
            let attempt = *attempt;
            self.esquecer();
            self.avisar_conexao(attempt, Connection::Disconnected);
        }
        result.map_err(|e| e.message)
    }
}
