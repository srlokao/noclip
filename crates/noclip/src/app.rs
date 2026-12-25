//! Ligação entre a cápsula (`noclip-ui`), o `Controller` (`noclip-core`) e o motor (`noclip-win`).
//!
//! Tudo aqui roda na thread da cápsula. O motor vive na dele: recebe comandos pelo `Trabalhador` e
//! devolve eventos por uma fila, acordando a cápsula a cada um.

use std::{
    cell::RefCell,
    collections::VecDeque,
    mem,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use noclip_core::{
    agente::Agente,
    atalho_global::{hotkey_label, parse_hotkey},
    cancelamento::Cancelamento,
    capsula::{Area, Controller, Field, MAX_VOICE_DURATION, Out, Preference, is_menu_view},
    config::Config,
    contrato::{DiagError, Event, Provedor, View},
    diagnostico::{EntradaDiagnostico, secoes},
    estado::Estado,
    medidas::Medidas,
};
use noclip_ui::{
    diagnostico::JanelaDiagnostico,
    janela::{
        Acordador, Capsula, EstadoCapsula, EventoCampo, OpcoesCapsula, Ponteiro, animacoes_ativadas,
    },
    realces::{ControleRealces, OpcoesRealces, Realces},
};
use noclip_win::{
    agente::{Central, OpcoesAgentes},
    atalho::{AtalhoGlobal, ID_ATALHO_PADRAO},
    ia::{self, ConexaoReal},
    inicio,
    roteador::Router,
    trabalhador::{Conexao, Corpo, Pecas, Trabalhador},
    voz::{Situacao, VoiceRecorder},
};

use crate::corpo::{self, OpcoesCorpo};

/// De quanto em quanto tempo a onda da voz anda, só durante a gravação.
const PASSO_VOZ: Duration = Duration::from_millis(50);
/// Quanto o motor tem para parar quando a pessoa fecha o Noclip.
const PRAZO_ENCERRAR: Duration = Duration::from_secs(3);

/// Outro programa, como o Noclip antigo, pode já ter o atalho escolhido.
const ATALHO_RESERVA: &str = "ctrl+alt+shift+m";
/// Só troca de versão depois deste tempo sem uso: é também quanto dura a memória da conversa.
const PARADO_PARA_ATUALIZAR: Duration = Duration::from_secs(30 * 60);
const PRIMEIRA_PROCURA: Duration = Duration::from_secs(60);
const ENTRE_PROCURAS: Duration = Duration::from_secs(6 * 60 * 60);

/// Na pasta de dados: quando e em que linha do código foi a última queda.
pub const ARQUIVO_QUEDA: &str = "queda.txt";

const NAO_GRAVOU: &str = "Não consegui guardar essa escolha.";
/// Trocar de IA reabre o Noclip, e isso pararia o agente.
const AGENTE_TRABALHANDO: &str = "Um agente está trabalhando. Troque de IA quando ele terminar.";
const NAO_ABRIU: &str = "Não consegui abrir essa janela.";

/// O que falta fazer depois que a cápsula fecha.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Saida {
    #[default]
    Fim,
    Reabrir,
    Atualizar,
    Apagar,
}

/// O que o menu e os cartões fazem fora do Noclip. Os testes trocam por versões que só anotam.
struct Fora {
    iniciar_com_windows: fn(bool) -> std::io::Result<()>,
    abrir_pagina: fn(Provedor) -> bool,
    abrir_login: fn(Provedor) -> bool,
}

/// O que a cápsula faz assim que aparece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comeco {
    /// Quem já entrou uma vez volta conectado sozinho.
    Sozinho,
    /// Nenhuma IA escolhida nem no PC: pergunta qual usar.
    Perguntar,
    /// A pessoa acabou de escolher a IA: entra nela.
    Entrar,
}

/// Procura versão nova; `true` quando ela está baixada e conferida.
pub type Procura = Box<dyn FnMut(&Cancelamento) -> bool + Send>;

type FabricaCorpo = Box<dyn FnMut() -> Result<Corpo, DiagError> + Send>;

fn travar<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O que a cápsula avisa ao programa.
enum Aviso {
    Ponteiro(Ponteiro),
    Campo(EventoCampo),
    SoltouArrasto((i32, i32)),
    Atalho,
    Timer,
    Motor,
    Fechar,
}

/// Entrega um aviso por vez. O Windows chama de volta no meio de um tratamento (limpar o campo
/// já avisa que o texto mudou): o que nascer ali espera a vez em vez de se perder.
struct Fila<A, E> {
    dono: RefCell<A>,
    avisos: RefCell<VecDeque<E>>,
}

impl<A, E> Fila<A, E> {
    fn nova(dono: A) -> Self {
        Self {
            dono: RefCell::new(dono),
            avisos: RefCell::new(VecDeque::new()),
        }
    }

    fn entregar(&self, aviso: E, mut tratar: impl FnMut(&mut A, E)) {
        self.avisos.borrow_mut().push_back(aviso);
        // Já há um tratamento em curso: ele mesmo esvazia a fila antes de terminar.
        let Ok(mut dono) = self.dono.try_borrow_mut() else {
            return;
        };
        loop {
            let proximo = self.avisos.borrow_mut().pop_front();
            let Some(aviso) = proximo else {
                break;
            };
            tratar(&mut dono, aviso);
        }
    }
}

/// As janelas do Noclip que o motor não pode ver nem usar. A de desenho vem primeiro: é a área
/// ignorada quando ele confere se a tela mudou.
#[derive(Clone)]
struct JanelasNoclip {
    capsula: Vec<isize>,
    diagnostico: Arc<AtomicIsize>,
}

impl JanelasNoclip {
    fn lista(&self) -> Vec<isize> {
        let mut janelas = self.capsula.clone();
        let diagnostico = self.diagnostico.load(Ordering::Acquire);
        if diagnostico != 0 {
            janelas.push(diagnostico);
        }
        janelas
    }
}

/// O que a casca entrega a quem monta o corpo do motor.
struct Ligacoes {
    realces: ControleRealces,
    janelas: JanelasNoclip,
    leitura_presa: Arc<AtomicBool>,
    agentes: Central,
}

struct App {
    config: Arc<Config>,
    estado: Estado,
    pasta_dados: Option<PathBuf>,
    controller: Controller,
    medidas: Arc<Medidas>,
    /// Sai daqui no encerramento, para esperar por ele em outra thread.
    trabalhador: Option<Trabalhador>,
    agentes: Central,
    eventos: Arc<Mutex<VecDeque<Event>>>,
    router: Option<Arc<Router>>,
    gravador: VoiceRecorder,
    /// Próxima leitura do volume; `None` fora da gravação.
    proximo_nivel: Option<Duration>,
    realces: Realces,
    diagnostico: JanelaDiagnostico,
    janelas: JanelasNoclip,
    pedir_foco: bool,
    atalho_texto: String,
    origem: Instant,
    fechando: bool,
    fora: Fora,
    saida: Saida,
    /// A procura achou versão nova.
    versao_pronta: Arc<AtomicBool>,
    parado_para_atualizar: Duration,
    ultimo_uso: Duration,
}

impl App {
    fn agora(&self) -> Duration {
        self.origem.elapsed()
    }

    fn salvar_estado(&self) {
        if let Some(pasta) = &self.pasta_dados {
            let _ = self.estado.salvar(&pasta.join("estado.json"));
        }
    }

    fn aplicar_preferencia(&mut self, pref: Preference) {
        match pref {
            Preference::Mode(modo) => self.estado.mode = Some(modo.nome().to_owned()),
            Preference::ReducedMotion(reduzido) => {
                self.estado.reduced_motion = Some(reduzido);
                self.realces
                    .definir_movimento_reduzido(self.controller.machine.reduced);
            }
            Preference::VisibleInCapture(visivel) => self.estado.visible_in_capture = visivel,
            Preference::LoggedIn(logado) => self.estado.logged_in = logado,
            Preference::Startup(ligar) => {
                if (self.fora.iniciar_com_windows)(ligar).is_err() {
                    self.controller.machine.startup = !ligar;
                    self.controller.preference_failed(NAO_GRAVOU, self.agora());
                }
                return;
            }
            Preference::Ia(_) if self.agentes.ocupada() => {
                let atual = Provedor::de_nome(&self.config.agent_provider);
                self.controller.machine.ia = atual.unwrap_or(Provedor::Claude);
                self.controller
                    .preference_failed(AGENTE_TRABALHANDO, self.agora());
                return;
            }
            Preference::Ia(ia) => {
                let gravou = self
                    .pasta_dados
                    .as_ref()
                    .is_some_and(|p| Config::trocar_ia(&p.join("config.json"), ia).is_ok());
                if gravou {
                    self.saida = Saida::Reabrir;
                } else {
                    let atual = Provedor::de_nome(&self.config.agent_provider);
                    self.controller.machine.ia = atual.unwrap_or(Provedor::Claude);
                    self.controller.preference_failed(NAO_GRAVOU, self.agora());
                }
                return;
            }
        }
        self.salvar_estado();
    }

    /// Quando dá para trocar de versão; `None` sem versão nova ou com algo na tela. Pedido, conexão
    /// e gravação têm vistas próprias.
    fn hora_de_atualizar(&self) -> Option<Duration> {
        let livre = self.versao_pronta.load(Ordering::Acquire)
            && matches!(
                self.controller.machine.view,
                View::Parado | View::Desconectado
            )
            && self.diagnostico.hwnd().is_none();
        livre.then(|| self.ultimo_uso + self.parado_para_atualizar)
    }

    fn salvar_posicao(&mut self, x: i32, y: i32) {
        if self.estado.x == Some(x) && self.estado.y == Some(y) {
            return;
        }
        self.estado.x = Some(x);
        self.estado.y = Some(y);
        self.salvar_estado();
    }

    fn abrir_diagnostico(&self, est: &EstadoCapsula) {
        let navegacao = self
            .router
            .as_ref()
            .filter(|_| self.config.enable_local_shortcuts)
            .map(|r| r.diagnostic());
        let queda = self
            .pasta_dados
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p.join(ARQUIVO_QUEDA)).ok());
        let entrada = EntradaDiagnostico {
            conectando: self.controller.connecting(),
            ocupado: self.controller.machine.busy,
            conectado: self.controller.machine.connected,
            ultimo_passo: self.controller.last_step(),
            modo: self.controller.machine.mode,
            modelo: &self.controller.machine.model,
            provedor: &self.config.agent_provider,
            navegacao_rapida: navegacao.as_deref(),
            imagem: self.controller.machine.connected,
            audio_modelo: self.controller.machine.audio,
            microfone: true,
            destaques: self.config.enable_overlay,
            uia: self.config.enable_uia,
            captura_rapida: true,
            movimento_reduzido: self.controller.machine.reduced,
            uso_ultimo_turno: &[],
            medidas: self.medidas.resumo(),
            atalho: &self.atalho_texto,
            versao: env!("CARGO_PKG_VERSION"),
            ultima_queda: queda.as_deref(),
        };
        let _ = self.diagnostico.mostrar(&secoes(&entrada), est.ancora());
        self.anotar_diagnostico();
    }

    fn anotar_diagnostico(&self) {
        let hwnd = self.diagnostico.hwnd().map_or(0, |h| h.0 as isize);
        self.janelas.diagnostico.store(hwnd, Ordering::Release);
    }

    fn sincronizar_timer(&self, est: &EstadoCapsula) {
        let prazos = [
            self.controller.next_deadline(),
            self.proximo_nivel,
            self.hora_de_atualizar(),
        ];
        if let Some(prazo) = prazos.into_iter().flatten().min() {
            let agora = self.agora();
            let espera_ms = prazo
                .saturating_sub(agora)
                .as_millis()
                .clamp(1, u32::MAX as u128) as u32;
            est.agendar_timer(espera_ms);
        } else {
            est.cancelar_timer();
        }
    }

    fn encerrar(&mut self, est: &EstadoCapsula, postar_quit: bool) {
        if self.fechando {
            return;
        }
        self.fechar(est.ancora());
        est.cancelar_timer();
        if postar_quit {
            est.encerrar();
        }
    }

    /// Guarda a posição e fecha o que é da tela. O motor para em `Casca::encerrar`, logo depois.
    fn fechar(&mut self, (x, y): (i32, i32)) {
        self.fechando = true;
        self.salvar_posicao(x, y);
        self.diagnostico.fechar();
        self.anotar_diagnostico();
        self.controller.close();
        let _ = self.controller.take_effects();
        self.proximo_nivel = None;
        self.gravador.cancel();
        self.realces.controle().clear();
        self.realces.controle().hide_cursor();
    }

    fn executar_efeitos(&mut self, est: &EstadoCapsula) {
        loop {
            let efeitos = self.controller.take_effects();
            if efeitos.is_empty() {
                break;
            }
            for efeito in efeitos {
                match efeito {
                    Out::WantFocus => {
                        self.acordar_ia();
                        if self.pedir_foco {
                            est.pedir_foco();
                        }
                    }
                    Out::ReleaseFocus => est.devolver_foco(),
                    Out::ClearEntry => est.limpar_campo(),
                    Out::Remember(pref) => {
                        self.aplicar_preferencia(pref);
                        if self.saida != Saida::Fim {
                            self.encerrar(est, true);
                            return;
                        }
                    }
                    Out::Rebuild => {
                        let excluir = !self.controller.machine.visible;
                        let ok = est.definir_excluir_captura(excluir);
                        self.diagnostico.definir_excluir_captura(excluir && ok);
                        self.realces.definir_excluir_captura(excluir);
                    }
                    Out::ShowDiagnostics => self.abrir_diagnostico(est),
                    Out::OpenInstallPage(ia) => self.abrir_fora(self.fora.abrir_pagina, ia),
                    Out::OpenLogin(ia) => self.abrir_fora(self.fora.abrir_login, ia),
                    Out::Erase => {
                        self.saida = Saida::Apagar;
                        self.encerrar(est, true);
                        return;
                    }
                    Out::StopAgent => {
                        self.agentes.mandar_parar();
                    }
                    Out::Quit => {
                        self.encerrar(est, true);
                        return;
                    }
                    Out::Send(cmd) => {
                        if let Some(t) = &mut self.trabalhador {
                            t.enviar(cmd);
                        }
                    }
                    Out::StartRecording => {
                        self.acordar_ia();
                        self.gravador.start(MAX_VOICE_DURATION);
                        self.proximo_nivel = Some(self.agora() + PASSO_VOZ);
                    }
                    Out::StopRecording => self.entregar_gravacao(est),
                    Out::CancelRecording => {
                        self.proximo_nivel = None;
                        self.gravador.cancel();
                    }
                    Out::ClearHighlights => self.realces.controle().clear(),
                    Out::HideCursor => self.realces.controle().hide_cursor(),
                }
            }
        }
    }

    fn abrir_fora(&mut self, abrir: fn(Provedor) -> bool, ia: Provedor) {
        if !abrir(ia) {
            self.controller.preference_failed(NAO_ABRIU, self.agora());
        }
    }

    /// Abriu o campo ou começou a falar: a IA que fechou por falta de uso já vai voltando.
    fn acordar_ia(&mut self) {
        if let Some(t) = &mut self.trabalhador {
            t.acordar();
        }
    }

    fn entregar_gravacao(&mut self, est: &EstadoCapsula) {
        self.proximo_nivel = None;
        let falhou = matches!(self.gravador.situacao(), Situacao::Falhou(_));
        let wav = self.gravador.stop();
        let agora = self.agora();
        if falhou {
            self.controller.recording_failed(agora);
            return;
        }
        let texto = est.texto_do_campo();
        let campo = Field {
            text: &texto,
            focused: est.campo_com_foco(),
        };
        self.controller.recorded(wav, campo, agora);
    }

    fn andar_voz(&mut self, agora: Duration) {
        if self.proximo_nivel.is_none_or(|prazo| agora < prazo) {
            return;
        }
        match self.gravador.situacao() {
            Situacao::Falhou(_) => {
                self.proximo_nivel = None;
                self.gravador.cancel();
                self.controller.recording_failed(agora);
            }
            Situacao::Terminou => self.controller.finish_voice(),
            _ => {
                self.controller.level(self.gravador.level() as f32, agora);
                self.proximo_nivel = Some(agora + PASSO_VOZ);
            }
        }
    }

    fn aplicar_e_atualizar(&mut self, est: &EstadoCapsula) {
        self.executar_efeitos(est);
        if !self.fechando {
            est.atualizar(&self.controller.machine);
            self.anotar_diagnostico();
            self.sincronizar_timer(est);
        }
    }

    fn tratar(&mut self, est: &EstadoCapsula, aviso: Aviso) {
        if self.fechando {
            return;
        }
        if !matches!(aviso, Aviso::Timer) {
            self.ultimo_uso = self.agora();
        }
        match aviso {
            Aviso::Ponteiro(evento) => self.ao_ponteiro(est, evento),
            Aviso::Campo(evento) => self.ao_campo(est, evento),
            Aviso::SoltouArrasto((x, y)) => self.salvar_posicao(x, y),
            Aviso::Atalho => self.ao_atalho(est),
            Aviso::Timer => self.ao_timer(est),
            Aviso::Motor => self.ao_motor(est),
            Aviso::Fechar => self.encerrar(est, false),
        }
    }

    fn ao_ponteiro(&mut self, est: &EstadoCapsula, evento: Ponteiro) {
        let agora = self.agora();
        match evento {
            Ponteiro::Sobre(area) => self.controller.hover(area, agora),
            Ponteiro::Apertou(area) => {
                self.controller.machine.press = Some(area);
                if area == Area::Mic {
                    self.controller.mic_down(agora);
                }
            }
            Ponteiro::Soltou(area) => {
                self.controller.machine.press = None;
                if area == Area::Mic {
                    self.controller.mic_up(agora);
                }
            }
            Ponteiro::Clicou(area) => {
                let texto = est.texto_do_campo();
                let campo = Field {
                    text: &texto,
                    focused: est.campo_com_foco(),
                };
                self.controller.click(area, campo, agora);
            }
            Ponteiro::BotaoDireito => self.controller.right_click(),
        }
        self.aplicar_e_atualizar(est);
    }

    fn ao_campo(&mut self, est: &EstadoCapsula, evento: EventoCampo) {
        let agora = self.agora();
        match evento {
            EventoCampo::Mudou { rascunho, linhas } => {
                self.controller.field_changed(rascunho, linhas);
            }
            EventoCampo::Enviar => {
                let texto = est.texto_do_campo();
                let _ = self.controller.send(&texto, agora);
            }
            EventoCampo::Escape => {
                let texto = est.texto_do_campo();
                let campo = Field {
                    text: &texto,
                    focused: est.campo_com_foco(),
                };
                self.controller.escape(campo, agora);
            }
            EventoCampo::Diagnostico => {
                self.abrir_diagnostico(est);
                return;
            }
        }
        self.aplicar_e_atualizar(est);
    }

    fn ao_atalho(&mut self, est: &EstadoCapsula) {
        if !est.esta_visivel() {
            est.mostrar();
            return;
        }
        // Sem conexão não há campo para abrir: o atalho mostra e esconde a cápsula.
        let maquina = &self.controller.machine;
        if !maquina.connected
            && !self.controller.connecting()
            && (matches!(maquina.view, View::Desconectado | View::Erro)
                || is_menu_view(maquina.view))
        {
            est.alternar_visibilidade();
            return;
        }
        let agora = self.agora();
        let texto = est.texto_do_campo();
        let campo = Field {
            text: &texto,
            focused: est.campo_com_foco(),
        };
        self.controller.hotkey(campo, agora);
        self.aplicar_e_atualizar(est);
    }

    fn ao_timer(&mut self, est: &EstadoCapsula) {
        let agora = self.agora();
        self.andar_voz(agora);
        self.controller.tick(agora);
        if self.hora_de_atualizar().is_some_and(|hora| agora >= hora) {
            self.saida = Saida::Atualizar;
            self.encerrar(est, true);
            return;
        }
        self.aplicar_e_atualizar(est);
    }

    fn ao_motor(&mut self, est: &EstadoCapsula) {
        let eventos = mem::take(&mut *travar(&self.eventos));
        let agora = self.agora();
        for evento in eventos {
            self.controller.on_event(evento, agora);
        }
        self.aplicar_e_atualizar(est);
    }
}

fn resolver_atalho(combo: &str) -> Option<(u32, u32)> {
    parse_hotkey(combo).or_else(|| parse_hotkey(&Config::default().hotkey))
}

/// Como o motor fala com a cápsula, da thread dele e sem esperar por ela.
fn emissor(
    eventos: Arc<Mutex<VecDeque<Event>>>,
    acordador: Acordador,
) -> Box<dyn Fn(Event) + Send + Sync> {
    Box::new(move |evento| {
        travar(&eventos).push_back(evento);
        acordador.acordar();
    })
}

/// Procura uma versão nova de vez em quando, numa thread que não segura o fim do programa.
fn vigiar_versao(mut procurar: Procura, pronta: Arc<AtomicBool>, acordador: Acordador) {
    let _ = thread::Builder::new()
        .name("noclip-versao".into())
        .spawn(move || {
            let c = Cancelamento::novo();
            c.esperar(PRIMEIRA_PROCURA);
            while !procurar(&c) {
                c.esperar(ENTRE_PROCURAS);
            }
            pronta.store(true, Ordering::Release);
            acordador.acordar();
        });
}

/// O que a casca recebe pronto. Os testes entregam conexão, corpo e microfone de mentira.
struct Montagem {
    config: Arc<Config>,
    estado: Estado,
    pasta_dados: Option<PathBuf>,
    msg_mostrar: u32,
    conexao: Box<dyn Conexao>,
    corpo: Box<dyn FnOnce(Ligacoes) -> FabricaCorpo>,
    router: Option<Arc<Router>>,
    agentes: OpcoesAgentes,
    gravador: VoiceRecorder,
    /// `false` só em testes, que não podem tirar o teclado da pessoa.
    pedir_foco: bool,
    inicia_com_windows: bool,
    fora: Fora,
    parado_para_atualizar: Duration,
}

struct Casca {
    _atalho: Option<AtalhoGlobal>,
    fila: Rc<Fila<App, Aviso>>,
    capsula: Capsula,
    leitura_presa: Arc<AtomicBool>,
}

impl Casca {
    fn montar(m: Montagem) -> Result<Self, &'static str> {
        let system_reduced = !animacoes_ativadas();
        let visivel_debug = std::env::var_os("NOCLIP_VISIVEL_NA_CAPTURA").is_some_and(|v| v == "1");
        let mut controller =
            Controller::new(&m.config, &m.estado, system_reduced, visivel_debug, true);
        controller.machine.startup = m.inicia_com_windows;
        let excluir_captura = !controller.machine.visible;

        let capsula = Capsula::criar_com_opcoes(OpcoesCapsula {
            msg_mostrar: m.msg_mostrar,
            id_atalho: ID_ATALHO_PADRAO,
            excluir_captura,
            posicao_inicial: m.estado.x.zip(m.estado.y),
            foco_no_clique_campo: m.pedir_foco,
            maquina: controller.machine.clone(),
            ..Default::default()
        })
        .map_err(|_| "Não foi possível criar a janela do Noclip.")?;
        let realces = capsula
            .criar_realces(OpcoesRealces {
                excluir_captura,
                // Sem escolha da pessoa, os realces acompanham a opção do Windows.
                movimento_reduzido: controller.machine.reduced.then_some(true),
                ..Default::default()
            })
            .map_err(|_| "Não foi possível preparar os destaques na tela.")?;
        let diagnostico = JanelaDiagnostico::nova(excluir_captura)
            .map_err(|_| "Não foi possível preparar a janela de diagnóstico.")?;

        let janelas = JanelasNoclip {
            capsula: capsula.janelas(),
            diagnostico: Arc::default(),
        };
        let leitura_presa = Arc::<AtomicBool>::default();
        let medidas = Arc::new(Medidas::new());
        let eventos = Arc::<Mutex<VecDeque<Event>>>::default();
        let agentes = Central::nova(
            m.agentes,
            emissor(Arc::clone(&eventos), capsula.acordador()),
        );
        let corpo = (m.corpo)(Ligacoes {
            realces: realces.controle(),
            janelas: janelas.clone(),
            leitura_presa: Arc::clone(&leitura_presa),
            agentes: agentes.clone(),
        });
        let trabalhador = Trabalhador::iniciar(Pecas {
            config: Arc::clone(&m.config),
            metrics: Arc::clone(&medidas),
            emit: emissor(Arc::clone(&eventos), capsula.acordador()),
            conexao: m.conexao,
            corpo,
        })
        .map_err(|_| "Não foi possível iniciar o Noclip.")?;

        let fila = Rc::new(Fila::nova(App {
            config: m.config,
            estado: m.estado,
            pasta_dados: m.pasta_dados,
            controller,
            medidas,
            trabalhador: Some(trabalhador),
            agentes,
            eventos,
            router: m.router,
            gravador: m.gravador,
            proximo_nivel: None,
            realces,
            diagnostico,
            janelas,
            pedir_foco: m.pedir_foco,
            atalho_texto: String::new(),
            origem: Instant::now(),
            fechando: false,
            fora: m.fora,
            saida: Saida::Fim,
            versao_pronta: Arc::default(),
            parado_para_atualizar: m.parado_para_atualizar,
            ultimo_uso: Duration::ZERO,
        }));

        let avisar = |fila: &Rc<Fila<App, Aviso>>| {
            let fila = Rc::clone(fila);
            move |est: &EstadoCapsula, aviso: Aviso| {
                fila.entregar(aviso, |app, aviso| app.tratar(est, aviso));
            }
        };
        let f = avisar(&fila);
        capsula.ao_ponteiro(move |est, evento| f(est, Aviso::Ponteiro(evento)));
        let f = avisar(&fila);
        capsula.ao_campo(move |est, evento| f(est, Aviso::Campo(evento)));
        let f = avisar(&fila);
        capsula.ao_soltar_arrasto(move |est, ancora| f(est, Aviso::SoltouArrasto(ancora)));
        let f = avisar(&fila);
        capsula.ao_atalho(move |est| f(est, Aviso::Atalho));
        let f = avisar(&fila);
        capsula.ao_timer(move |est| f(est, Aviso::Timer));
        let f = avisar(&fila);
        capsula.ao_acordar(move |est| f(est, Aviso::Motor));
        let f = avisar(&fila);
        capsula.ao_fechar(move |est| f(est, Aviso::Fechar));

        Ok(Self {
            _atalho: None,
            fila,
            capsula,
            leitura_presa,
        })
    }

    fn registrar_atalho(&mut self) {
        let app = &mut *self.fila.dono.borrow_mut();
        for combo in [&app.config.hotkey, ATALHO_RESERVA] {
            self._atalho = resolver_atalho(combo).and_then(|(mods, tecla)| {
                AtalhoGlobal::registrar(self.capsula.hwnd_entrada(), mods, tecla)
            });
            if self._atalho.is_some() {
                app.atalho_texto = hotkey_label(combo);
                app.controller.machine.hint = app.atalho_texto.clone();
                self.capsula.atualizar(&app.controller.machine);
                return;
            }
        }
    }

    fn comecar(&self, comeco: Comeco) {
        let app = &mut *self.fila.dono.borrow_mut();
        match comeco {
            Comeco::Sozinho => app.controller.auto_connect(app.estado.logged_in),
            Comeco::Perguntar => app.controller.perguntar_ia(),
            Comeco::Entrar => app.controller.login(),
        }
        // Os efeitos saem no próximo aviso, que este `acordar` provoca.
        self.capsula.acordador().acordar();
    }

    /// Para o motor. `false` se ele, ou uma leitura presa em outro programa, não terminou.
    ///
    /// O motor pode estar justamente esperando esta thread (esconder os destaques, abrir passagem
    /// na cápsula): quem espera por ele é outra, e esta segue atendendo as mensagens.
    fn encerrar(&self, prazo: Duration) -> bool {
        const LIMPO: u8 = 1;
        const PRESO: u8 = 2;

        self.capsula.esconder();
        let (trabalhador, agentes) = {
            let app = &mut *self.fila.dono.borrow_mut();
            // O laço pode ter terminado sem `WM_CLOSE`.
            if !app.fechando {
                app.fechar(self.capsula.ancora());
            }
            (app.trabalhador.take(), app.agentes.clone())
        };
        let Some(trabalhador) = trabalhador else {
            return true;
        };
        let fim = Arc::<AtomicU8>::default();
        let espera = thread::Builder::new().name("noclip-saida".into()).spawn({
            let (fim, acordador) = (Arc::clone(&fim), self.capsula.acordador());
            move || {
                let inicio = Instant::now();
                let limpo = trabalhador.encerrar(prazo);
                let limpo = agentes.encerrar(prazo.saturating_sub(inicio.elapsed())) && limpo;
                fim.store(if limpo { LIMPO } else { PRESO }, Ordering::Release);
                acordador.acordar();
            }
        });
        if espera.is_err() {
            return false;
        }
        self.capsula
            .atender_ate(prazo + PASSO_VOZ, || fim.load(Ordering::Acquire) != 0);
        fim.load(Ordering::Acquire) == LIMPO && !self.leitura_presa.load(Ordering::Acquire)
    }
}

/// Abre a cápsula ligada ao motor de verdade e atende até a pessoa fechar.
///
/// Devolve o que falta fazer e se tudo parou; se não parou, quem chama encerra o processo na marra.
pub fn executar(
    pasta_dados: Option<PathBuf>,
    msg_mostrar: u32,
    conectar: bool,
    procurar: Option<Procura>,
    ao_abrir: impl FnOnce(),
) -> Result<(Saida, bool), &'static str> {
    let caminho_config = pasta_dados.as_ref().map(|p| p.join("config.json"));
    let mut config = caminho_config
        .as_deref()
        .map(Config::carregar)
        .unwrap_or_default();
    let mut comeco = if conectar {
        Comeco::Entrar
    } else {
        Comeco::Sozinho
    };
    // Quem nunca escolheu usa a IA que já tem no PC.
    if !caminho_config.as_deref().is_some_and(Config::ia_escolhida) {
        match ia::encontrar_ia() {
            Some(achada) => config.agent_provider = achada.nome().to_owned(),
            None => comeco = Comeco::Perguntar,
        }
    }
    let config = Arc::new(config);
    let estado = pasta_dados
        .as_ref()
        .map(|p| Estado::carregar(&p.join("estado.json")))
        .unwrap_or_default();
    let dados = pasta_dados
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("Noclip"));
    let trabalho = dados.join("trabalho");
    // Sem a pasta, a conexão com a IA falha e avisa; a cápsula abre do mesmo jeito.
    let _ = std::fs::create_dir_all(&trabalho);

    let router = config
        .enable_decisions
        .then(|| Arc::new(Router::novo(&config.decisions_provider, dados.clone())));
    let agentes = OpcoesAgentes::reais(dados.clone(), Agente::de_nome(&config.agent_provider));
    let mut casca = Casca::montar(Montagem {
        agentes,
        conexao: Box::new(ConexaoReal::nova(
            Arc::clone(&config),
            dados.join("ia"),
            trabalho,
        )),
        corpo: {
            let (config, router) = (Arc::clone(&config), router.clone());
            Box::new(move |l| {
                Box::new(move || {
                    let janelas = l.janelas.clone();
                    corpo::criar(OpcoesCorpo {
                        config: Arc::clone(&config),
                        pasta_dados: dados.clone(),
                        realces: l.realces.clone(),
                        janelas_noclip: Box::new(move || janelas.lista()),
                        router: router.clone(),
                        agentes: l.agentes.clone(),
                        leitura_presa: Arc::clone(&l.leitura_presa),
                    })
                })
            })
        },
        config,
        estado,
        pasta_dados,
        msg_mostrar,
        router,
        gravador: VoiceRecorder::new(),
        pedir_foco: true,
        inicia_com_windows: inicio::ligado(),
        fora: Fora {
            iniciar_com_windows: inicio::definir,
            abrir_pagina: ia::abrir_pagina,
            abrir_login: ia::abrir_login,
        },
        parado_para_atualizar: PARADO_PARA_ATUALIZAR,
    })?;
    casca.registrar_atalho();
    casca.capsula.mostrar();
    ao_abrir();
    casca.comecar(comeco);
    if let Some(procurar) = procurar {
        let pronta = Arc::clone(&casca.fila.dono.borrow().versao_pronta);
        vigiar_versao(procurar, pronta, casca.capsula.acordador());
    }
    casca.capsula.executar_laco();
    let limpo = casca.encerrar(PRAZO_ENCERRAR);
    let saida = casca.fila.dono.borrow().saida;
    Ok((saida, limpo))
}

#[cfg(test)]
mod provas;

#[cfg(test)]
mod tests {
    use super::{Fila, resolver_atalho};

    #[test]
    fn aviso_que_nasce_no_meio_de_outro_espera_a_vez() {
        let fila: Fila<Vec<u32>, u32> = Fila::nova(Vec::new());
        fn tratar(fila: &Fila<Vec<u32>, u32>, visto: &mut Vec<u32>, aviso: u32) {
            visto.push(aviso);
            if aviso < 3 {
                // Como o campo, que avisa a mudança enquanto o programa o limpa.
                fila.entregar(aviso + 1, |v, a| tratar(fila, v, a));
            }
            visto.push(aviso + 100);
        }
        fila.entregar(1, |v, a| tratar(&fila, v, a));
        fila.entregar(9, |v, a| tratar(&fila, v, a));
        assert_eq!(*fila.dono.borrow(), [1, 101, 2, 102, 3, 103, 9, 109]);
        assert!(fila.avisos.borrow().is_empty());
    }

    #[test]
    fn converte_atalhos_e_usa_padrao_em_combinacao_invalida() {
        assert_eq!(
            resolver_atalho("ctrl+alt+m"),
            Some((0x4000 | 0x0002 | 0x0001, b'M' as u32))
        );
        assert_eq!(
            resolver_atalho("ctrl+shift+f9"),
            Some((0x4000 | 0x0002 | 0x0004, 0x78))
        );
        assert_eq!(
            resolver_atalho("tecla-invalida"),
            Some((0x4000 | 0x0002 | 0x0001, b'M' as u32))
        );
    }
}
