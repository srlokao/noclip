//! Estado puro da cápsula flutuante: `Machine`, `Controller`, efeitos e prazos.
//! Sem janela, sem thread e sem relógio próprio.

use std::collections::VecDeque;
use std::mem;
use std::time::Duration;

use crate::agente::AvisoAgente;
use crate::config::{Config, py_strip};
use crate::contrato::{Command, Connection, DoneKind, Event, Icon, Mode, Phase, Provedor, View};
use crate::estado::Estado;
use crate::voz::Wav;

pub const AUDIO_TASK: &str = "Siga a instrução do áudio anexo.";
pub const AUDIO_STEER: &str = "Aplique a correção do áudio anexo.";
pub const THINKING: &str = "Pensando…";

pub const MAX_TASK_CHARS: usize = 3000;
pub const MAX_LEVELS: usize = 28;

pub const MAX_VOICE_DURATION: Duration = Duration::from_secs(15);
pub const HOLD_DURATION: Duration = Duration::from_millis(350);
pub const RESULT_DURATION: Duration = Duration::from_secs(6);
pub const MIN_COLLAPSE_DURATION: Duration = Duration::from_millis(1500);
pub const HIGHLIGHT_DURATION: Duration = Duration::from_secs(30);
pub const CARD_GUARD_DURATION: Duration = Duration::from_millis(400);
pub const ESC_SUPPRESS_DURATION: Duration = Duration::from_millis(150);
/// O menu some sozinho depois que o ponteiro sai dele.
pub const MENU_DURATION: Duration = Duration::from_millis(900);
/// O mesmo quando a página abriu fora do ponteiro e ele ainda não entrou nela.
pub const MENU_FORA_DURATION: Duration = Duration::from_secs(8);

pub const TEXT_FADE_MS: u32 = 200;

/// Tempo de entrada do conteúdo da cápsula, em milissegundos, conforme a vista.
pub const fn appear_ms(view: View) -> u32 {
    match view {
        View::Erro => 450,
        View::Pronto => 550,
        _ => 220,
    }
}

pub const fn is_entry_view(view: View) -> bool {
    matches!(view, View::Entrada | View::Pergunta)
}

/// O menu e as páginas dele.
pub const fn is_menu_view(view: View) -> bool {
    matches!(view, View::Menu | View::Dados | View::Escolher)
}

/// Áreas clicáveis da cápsula.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Area {
    Login,
    Bar,
    Send,
    Cancel,
    Confirm,
    Continue,
    Stop,
    StopAgent,
    Pause,
    More,
    Close,
    /// Tentar de novo o que deu erro.
    Retry,
    /// Abre a página "Diagnóstico e dados".
    Dados,
    /// Abre a página "Qual IA você usa?".
    Escolher,
    /// De uma página do menu para ele.
    Voltar,
    Mode(Mode),
    Motion,
    Capture,
    Startup,
    Diag,
    Ia(Provedor),
    Erase,
    Disconnect,
    Quit,
    Entry,
    Mic,
}

/// Estado do campo de texto consultado na tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Field<'a> {
    pub text: &'a str,
    pub focused: bool,
}

/// Preferência alterada que deve ser salva no disco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    Mode(Mode),
    ReducedMotion(bool),
    VisibleInCapture(bool),
    LoggedIn(bool),
    /// Iniciar com o Windows.
    Startup(bool),
    /// A escolha vale na próxima abertura: a casca grava e reabre o Noclip.
    Ia(Provedor),
}

/// Efeitos produzidos pelo `Controller` para a casca executar.
#[derive(Debug, PartialEq, Eq)]
pub enum Out {
    Send(Command),
    WantFocus,
    ReleaseFocus,
    ClearEntry,
    StartRecording,
    StopRecording,
    CancelRecording,
    ClearHighlights,
    HideCursor,
    Remember(Preference),
    Rebuild,
    ShowDiagnostics,
    /// Abrir a página oficial de instalação da IA.
    OpenInstallPage(Provedor),
    /// Abrir o login do próprio programa da IA.
    OpenLogin(Provedor),
    /// Fechar o Noclip e apagar os dados da pessoa.
    Erase,
    /// Parar o agente de programação.
    StopAgent,
    Quit,
}

/// O passo do agente que trabalha em segundo plano.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgenteVisto {
    pub texto: String,
    pub icone: Icon,
}

/// O que a cápsula mostra.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub view: View,
    pub mode: Mode,
    pub hint: String,
    pub audio: bool,
    pub reduced: bool,
    pub visible: bool,
    pub startup: bool,
    pub ia: Provedor,
    /// Ninguém escolheu a IA e nenhuma foi achada no PC.
    pub primeira_vez: bool,
    /// O erro na tela pode ser tentado de novo.
    pub retry: bool,
    /// "Apagar meus dados" já foi clicado uma vez: o próximo clique apaga.
    pub erase_armed: bool,
    pub login: Option<String>,
    pub agente: Option<AgenteVisto>,
    pub connected: bool,
    pub model: String,
    pub busy: bool,
    pub paused: bool,
    pub text: String,
    pub prev_text: String,
    pub icon: Option<Icon>,
    pub phase: Phase,
    pub result: String,
    pub question: String,
    pub detail: String,
    pub ok_label: String,
    pub card_icon: Icon,
    pub card_text: String,
    pub levels: VecDeque<f32>,
    pub elapsed: f32,
    pub hover: Option<Area>,
    pub press: Option<Area>,
    pub lines: usize,
    pub draft: bool,
    pub view_serial: u64,
    pub text_serial: u64,
    before_listening: View,
}

impl Default for Machine {
    fn default() -> Self {
        Self {
            view: View::Desconectado,
            mode: Mode::Fazer,
            hint: String::new(),
            audio: false,
            reduced: false,
            visible: false,
            startup: false,
            ia: Provedor::Claude,
            primeira_vez: false,
            retry: false,
            erase_armed: false,
            login: None,
            agente: None,
            connected: false,
            model: String::new(),
            busy: false,
            paused: false,
            text: String::new(),
            prev_text: String::new(),
            icon: None,
            phase: Phase::Pensando,
            result: String::new(),
            question: String::new(),
            detail: String::new(),
            ok_label: "Continuar".to_owned(),
            card_icon: Icon::Alerta,
            card_text: String::new(),
            levels: VecDeque::with_capacity(MAX_LEVELS),
            elapsed: 0.0,
            hover: None,
            press: None,
            lines: 1,
            draft: false,
            view_serial: 0,
            text_serial: 0,
            before_listening: View::Entrada,
        }
    }
}

impl Machine {
    pub fn show(&mut self, view: View) {
        if view == self.view {
            return;
        }
        self.view_serial += 1;
        self.view = view;
        self.press = None;
        self.erase_armed = false;
    }

    pub fn idle(&mut self) {
        self.show(if self.agente.is_some() {
            View::Agente
        } else if self.connected {
            View::Parado
        } else {
            View::Desconectado
        });
    }

    pub fn working(&mut self, text: impl Into<String>, icon: Option<Icon>, phase: Phase) {
        self.text = text.into();
        self.prev_text.clear();
        self.icon = icon;
        self.phase = phase;
        self.paused = false;
        self.show(View::Trabalhando);
    }

    pub fn start_task(&mut self) {
        self.busy = true;
        self.working(THINKING, None, Phase::Pensando);
    }

    pub fn activity(&mut self, text: &str, icon: Option<Icon>, phase: Option<Phase>) {
        if !text.is_empty() && text != self.text {
            self.prev_text = mem::replace(&mut self.text, text.to_owned());
            self.text_serial += 1;
        }
        if let Some(ic) = icon {
            self.icon = Some(ic);
        }
        if let Some(ph) = phase {
            self.phase = ph;
            self.paused = ph == Phase::Pausado;
        }
    }

    pub fn stop(&mut self) {
        self.busy = false;
        self.paused = false;
    }

    /// Encerra: `Done` vira pronto, `Ask` vira pergunta, `Limit` e `Error` viram erro.
    pub fn finish(&mut self, kind: DoneKind, text: impl Into<String>) {
        self.stop();
        let text = text.into();
        if kind == DoneKind::Ask {
            self.question = text;
            if self.view == View::Pergunta {
                self.view_serial += 1;
            }
            self.show(View::Pergunta);
            return;
        }
        self.result = text;
        let view = if kind == DoneKind::Done {
            View::Pronto
        } else {
            View::Erro
        };
        if view == self.view {
            self.view_serial += 1;
        }
        self.show(view);
    }

    pub fn confirm(
        &mut self,
        question: impl Into<String>,
        detail: impl Into<String>,
        ok_label: &str,
        icon: Icon,
    ) {
        self.question = question.into();
        self.detail = detail.into();
        self.ok_label = if ok_label.is_empty() {
            "Continuar".to_owned()
        } else {
            ok_label.to_owned()
        };
        self.card_icon = icon;
        if self.view == View::Confirmar {
            self.view_serial += 1;
        }
        self.show(View::Confirmar);
    }

    pub fn handoff(&mut self, text: impl Into<String>) {
        self.card_text = text.into();
        self.detail.clear();
        self.ok_label = "Continuar".to_owned();
        if self.view == View::Assumir {
            self.view_serial += 1;
        }
        self.show(View::Assumir);
    }

    pub fn back_to_work(&mut self) {
        if self.busy {
            self.show(View::Trabalhando);
        } else {
            self.idle();
        }
    }

    pub fn open_entry(&mut self) {
        self.show(View::Entrada);
    }

    pub fn listen(&mut self) {
        self.before_listening = self.view;
        self.levels.clear();
        self.elapsed = 0.0;
        self.show(View::Ouvindo);
    }

    pub fn stop_listening(&mut self) {
        self.show(self.before_listening);
    }

    pub fn push_level(&mut self, level: f32) {
        if self.levels.len() >= MAX_LEVELS {
            self.levels.pop_front();
        }
        self.levels.push_back(level);
    }

    /// Texto exibido na vista atual (resultado em pronto/erro, `card_text` em assumir, senão `text`).
    pub fn view_text(&self) -> &str {
        match self.view {
            View::Pronto | View::Erro => &self.result,
            View::Assumir => &self.card_text,
            View::Agente => self.agente.as_ref().map_or("", |a| &a.texto),
            _ => &self.text,
        }
    }

    /// Texto anterior para crossfade (só em trabalhando).
    pub fn view_prev_text(&self) -> &str {
        if self.view == View::Trabalhando {
            &self.prev_text
        } else {
            ""
        }
    }

    /// Ícone exibido na vista atual (`card_icon` em confirmar).
    pub fn view_icon(&self) -> Option<Icon> {
        if self.view == View::Confirmar {
            Some(self.card_icon)
        } else if self.view == View::Agente {
            self.agente.as_ref().map(|a| a.icone)
        } else {
            self.icon
        }
    }

    /// Fase exibida na vista atual (`Pausado` quando pausado).
    pub fn view_phase(&self) -> Phase {
        if self.view == View::Agente {
            Phase::Pensando
        } else if self.paused {
            Phase::Pausado
        } else {
            self.phase
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Engine { id: u64 },
    Download { attempt: u64 },
    Instalar,
    Entrar,
}

fn provider_name(provider: &str) -> &'static str {
    match provider {
        "claude" => "Claude",
        "codex" => "Codex",
        _ => "Gemini",
    }
}

/// Reage ao usuário e ao motor, acumulando efeitos em vez de fazer E/S.
#[derive(Debug)]
pub struct Controller {
    pub machine: Machine,
    enable_audio: bool,
    has_mic: bool,
    model_audio: bool,
    provider_name: &'static str,
    system_reduced: bool,
    user_reduced: bool,
    task_seq: u64,
    attempt_seq: u64,
    connecting: bool,
    auto_connecting: bool,
    recording: bool,
    awaiting_audio: bool,
    closing: bool,
    last_step: String,
    card: Option<Card>,
    card_since: Duration,
    erase_since: Duration,
    steer_paused: bool,
    running_mode: Option<Mode>,
    mic_down_at: Duration,
    voice_started: Duration,
    voice_due: Option<Duration>,
    collapse_due: Option<Duration>,
    collapse_left: Option<Duration>,
    highlight_due: Option<Duration>,
    esc_suppress_until: Option<Duration>,
    /// Como o agente acabou, à espera de a cápsula ficar livre para mostrar.
    fim_do_agente: Option<(bool, String)>,
    /// O último pedido escrito, para "Tentar de novo". Só na memória.
    ultimo_pedido: Option<(String, Mode)>,
    /// O ponteiro já esteve na página do menu que está aberta.
    menu_visitado: bool,
    effects: Vec<Out>,
}

impl Controller {
    pub fn new(
        config: &Config,
        estado: &Estado,
        system_reduced: bool,
        visible: bool,
        has_mic: bool,
    ) -> Self {
        let user_reduced = estado.movimento_reduzido(config);
        let mode = Mode::de_nome(estado.modo(config)).unwrap_or(Mode::Fazer);
        let pname = provider_name(&config.agent_provider);
        let login = if config.agent_provider == "gemini" {
            None
        } else {
            Some(format!("Conectar ao {pname}"))
        };
        let machine = Machine {
            mode,
            audio: has_mic && config.enable_audio,
            reduced: user_reduced || system_reduced,
            visible: visible || estado.visible_in_capture,
            ia: Provedor::de_nome(&config.agent_provider).unwrap_or(Provedor::Claude),
            login,
            ..Machine::default()
        };
        Self {
            machine,
            enable_audio: config.enable_audio,
            has_mic,
            model_audio: false,
            provider_name: pname,
            system_reduced,
            user_reduced,
            task_seq: 0,
            attempt_seq: 0,
            connecting: false,
            auto_connecting: false,
            recording: false,
            awaiting_audio: false,
            closing: false,
            last_step: String::new(),
            card: None,
            card_since: Duration::ZERO,
            erase_since: Duration::ZERO,
            steer_paused: false,
            running_mode: None,
            mic_down_at: Duration::ZERO,
            voice_started: Duration::ZERO,
            voice_due: None,
            collapse_due: None,
            collapse_left: None,
            highlight_due: None,
            esc_suppress_until: None,
            fim_do_agente: None,
            ultimo_pedido: None,
            menu_visitado: false,
            effects: Vec::new(),
        }
    }

    fn audio_ready(&self) -> bool {
        self.has_mic && self.enable_audio
    }

    fn emit(&mut self, effect: Out) {
        self.effects.push(effect);
    }

    pub fn take_effects(&mut self) -> Vec<Out> {
        self.entregar_agente();
        mem::take(&mut self.effects)
    }

    /// O fim do agente aparece quando não há nada mais na cápsula, e fica até a pessoa ver.
    fn entregar_agente(&mut self) {
        let livre = matches!(
            self.machine.view,
            View::Agente | View::Parado | View::Desconectado
        );
        if !livre || self.closing {
            return;
        }
        if let Some((ok, texto)) = self.fim_do_agente.take() {
            self.drop_collapse();
            self.machine
                .finish(if ok { DoneKind::Done } else { DoneKind::Error }, texto);
        }
    }

    fn on_agente(&mut self, aviso: AvisoAgente) {
        let m = &mut self.machine;
        match aviso {
            AvisoAgente::Andando { quem, texto, icone } => {
                let texto = format!("{}: {texto}", quem.titulo());
                m.agente = Some(AgenteVisto { texto, icone });
                if m.view == View::Agente {
                    m.text_serial += 1;
                }
                // Um resultado antigo, ainda não visto, já não importa.
                self.fim_do_agente = None;
            }
            AvisoAgente::Terminou { ok, texto } => {
                m.agente = None;
                self.fim_do_agente = Some((ok, texto));
            }
            AvisoAgente::Parou => m.agente = None,
        }
        if matches!(
            self.machine.view,
            View::Agente | View::Parado | View::Desconectado
        ) && !self.connecting
        {
            self.machine.idle();
        }
    }

    pub fn connecting(&self) -> bool {
        self.connecting
    }

    pub fn recording(&self) -> bool {
        self.recording
    }

    pub fn has_card(&self) -> bool {
        self.card.is_some()
    }

    pub fn busy_hint(&self) -> bool {
        self.machine.busy || self.connecting || self.recording
    }

    pub fn last_step(&self) -> &str {
        &self.last_step
    }

    pub fn current_task(&self) -> u64 {
        self.task_seq
    }

    pub fn current_attempt(&self) -> u64 {
        self.attempt_seq
    }

    pub fn collapse_due(&self) -> Option<Duration> {
        self.collapse_due
    }

    pub fn highlight_due(&self) -> Option<Duration> {
        self.highlight_due
    }

    /// Próximo prazo pendente (recolher resultado, limpar destaques ou limite da gravação).
    pub fn next_deadline(&self) -> Option<Duration> {
        [self.collapse_due, self.highlight_due, self.voice_due]
            .into_iter()
            .flatten()
            .min()
    }

    /// Executa os prazos vencidos em `now` e atualiza o tempo da gravação.
    pub fn tick(&mut self, now: Duration) {
        if self.recording {
            self.machine.elapsed = now.saturating_sub(self.voice_started).as_secs_f32();
            if self.voice_due.is_some_and(|due| now >= due) {
                self.finish_voice();
            }
        }
        if self.collapse_due.is_some_and(|due| now >= due) {
            // Limpa antes: `collapse` ignora as outras vistas, e um prazo vencido não pode ficar.
            self.collapse_due = None;
            self.collapse();
        }
        if self.highlight_due.is_some_and(|due| now >= due) {
            self.highlight_due = None;
            self.emit(Out::ClearHighlights);
        }
    }

    // ------------------------------------------------------------------ eventos do usuário

    pub fn click(&mut self, area: Area, field: Field<'_>, now: Duration) {
        let view = self.machine.view;
        if area != Area::Erase {
            self.machine.erase_armed = false;
        }
        match area {
            Area::Login => self.entrar(),
            Area::Bar
                if view == View::Desconectado
                    || view == View::Agente && !self.machine.connected =>
            {
                self.entrar()
            }
            Area::Bar => self.click_bar(),
            Area::Send => {
                if view == View::Ouvindo {
                    self.finish_voice();
                } else {
                    self.send(field.text, now);
                }
            }
            Area::Cancel => {
                if view == View::Ouvindo {
                    self.cancel_voice();
                } else {
                    self.answer(false);
                }
            }
            Area::Confirm | Area::Continue => {
                if now.saturating_sub(self.card_since) >= CARD_GUARD_DURATION {
                    self.answer(true);
                }
            }
            Area::Stop => {
                if self.connecting {
                    self.cancel_connect();
                } else {
                    self.cancel_task();
                }
            }
            Area::StopAgent => self.emit(Out::StopAgent),
            Area::Pause => self.toggle_pause(),
            Area::More => self.toggle_menu(),
            Area::Close => self.collapse(),
            Area::Retry => self.retry(),
            Area::Dados => self.pagina(View::Dados),
            Area::Escolher => self.pagina(View::Escolher),
            Area::Voltar => self.pagina(View::Menu),
            Area::Mode(mode) => self.set_mode(mode),
            Area::Motion => self.toggle_motion(),
            Area::Capture => self.toggle_capture(),
            Area::Startup => {
                self.machine.startup = !self.machine.startup;
                self.emit(Out::Remember(Preference::Startup(self.machine.startup)));
            }
            Area::Diag => self.emit(Out::ShowDiagnostics),
            Area::Ia(ia) => self.escolher_ia(ia),
            Area::Erase => self.erase(now),
            Area::Disconnect => self.disconnect(),
            Area::Quit => self.emit(Out::Quit),
            Area::Entry => self.emit(Out::WantFocus),
            Area::Mic => {}
        }
    }

    /// Abre uma página do menu.
    fn pagina(&mut self, view: View) {
        self.drop_collapse();
        self.menu_visitado = false;
        self.machine.show(view);
    }

    /// Na primeira abertura: pergunta qual IA a pessoa usa.
    pub fn perguntar_ia(&mut self) {
        self.machine.primeira_vez = true;
        self.pagina(View::Escolher);
    }

    fn entrar(&mut self) {
        if self.machine.primeira_vez {
            self.pagina(View::Escolher);
        } else {
            self.login();
        }
    }

    fn escolher_ia(&mut self, ia: Provedor) {
        if self.machine.primeira_vez || ia != self.machine.ia {
            self.machine.ia = ia;
            self.machine.primeira_vez = false;
            self.drop_collapse();
            // A casca grava e reabre o Noclip, que já volta conectando.
            self.machine.working(
                format!("Abrindo o {}…", provider_name(ia.nome())),
                Some(Icon::Globo),
                Phase::Pensando,
            );
            self.emit(Out::Remember(Preference::Ia(ia)));
        } else if self.machine.connected {
            self.pagina(View::Menu);
        } else {
            self.login();
        }
    }

    fn retry(&mut self) {
        if self.machine.view != View::Erro || !self.machine.retry {
            return;
        }
        if !self.machine.connected {
            self.login();
        } else if let Some((texto, modo)) = self.ultimo_pedido.clone() {
            self.start_task(texto, modo, None);
        }
    }

    /// O primeiro clique avisa, o segundo apaga. Clique duplo sem querer não conta.
    fn erase(&mut self, now: Duration) {
        if !self.machine.erase_armed {
            self.machine.erase_armed = true;
            self.erase_since = now;
        } else if now.saturating_sub(self.erase_since) >= CARD_GUARD_DURATION {
            self.emit(Out::Erase);
        }
    }

    /// Uma escolha do menu não pôde ser gravada.
    pub fn preference_failed(&mut self, text: &str, now: Duration) {
        self.notice(text, now);
    }

    fn click_bar(&mut self) {
        let view = self.machine.view;
        if matches!(
            view,
            View::Parado | View::Agente | View::Pronto | View::Trabalhando
        ) && !self.connecting
        {
            self.open_entry();
        } else if is_entry_view(view) {
            self.emit(Out::WantFocus);
        }
    }

    pub fn right_click(&mut self) {
        let view = self.machine.view;
        if self.recording {
            self.cancel_voice();
        } else if is_menu_view(view) {
            self.collapse();
        } else if matches!(
            view,
            View::Desconectado
                | View::Parado
                | View::Agente
                | View::Entrada
                | View::Pronto
                | View::Erro
        ) {
            self.toggle_menu();
        }
    }

    pub fn hotkey(&mut self, field: Field<'_>, now: Duration) {
        let view = self.machine.view;
        if is_entry_view(view) {
            if field.focused {
                self.close_entry(false, now);
            } else {
                self.emit(Out::WantFocus);
            }
        } else if matches!(
            view,
            View::Parado
                | View::Agente
                | View::Pronto
                | View::Erro
                | View::Trabalhando
                | View::Menu
                | View::Dados
                | View::Escolher
        ) && !self.connecting
        {
            self.open_entry();
        }
    }

    pub fn escape(&mut self, field: Field<'_>, now: Duration) {
        if self.esc_suppress_until.is_some_and(|until| now < until) {
            return;
        }
        if self.recording {
            self.cancel_voice();
        } else if is_entry_view(self.machine.view) && field.focused {
            self.close_entry(true, now);
        } else if self.card.is_some() && self.machine.view == View::Confirmar {
            self.answer(false);
        } else if self.machine.busy {
            self.cancel_task();
        } else if self.connecting {
            self.cancel_connect();
        } else {
            self.highlight_due = None;
            self.emit(Out::ClearHighlights);
        }
    }

    pub fn open_entry(&mut self) {
        if !self.machine.connected || self.card.is_some() || self.recording {
            return;
        }
        self.drop_collapse();
        if self.machine.busy && !self.machine.paused {
            self.emit(Out::Send(Command::Pause));
            self.machine
                .activity("Ajustando o pedido…", Some(Icon::Mao), Some(Phase::Pausado));
            self.steer_paused = true;
        }
        self.machine.open_entry();
        self.emit(Out::WantFocus);
    }

    pub fn close_entry(&mut self, from_escape: bool, now: Duration) {
        if !is_entry_view(self.machine.view) {
            return;
        }
        if from_escape {
            self.esc_suppress_until = Some(now + ESC_SUPPRESS_DURATION);
        }
        self.emit(Out::ReleaseFocus);
        if self.machine.view == View::Pergunta {
            self.machine.idle();
        } else {
            self.machine.back_to_work();
        }
        self.resume_after_steer();
    }

    fn resume_after_steer(&mut self) {
        if self.steer_paused {
            self.steer_paused = false;
            self.emit(Out::Send(Command::Resume));
            self.machine
                .activity("Retomando…", None, Some(Phase::Pensando));
        }
    }

    pub fn toggle_menu(&mut self) {
        if is_menu_view(self.machine.view) {
            self.collapse();
        } else if self.card.is_none() && !self.recording && !self.machine.busy {
            self.emit(Out::ReleaseFocus);
            self.pagina(View::Menu);
        }
    }

    pub fn toggle_pause(&mut self) {
        if !self.machine.busy {
            return;
        }
        self.steer_paused = false;
        if self.machine.paused {
            self.emit(Out::Send(Command::Resume));
            self.machine
                .activity("Retomando…", None, Some(Phase::Pensando));
        } else {
            self.emit(Out::Send(Command::Pause));
            self.machine
                .activity("Pausado", Some(Icon::Mao), Some(Phase::Pausado));
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.machine.mode = mode;
        self.emit(Out::Remember(Preference::Mode(mode)));
    }

    pub fn toggle_motion(&mut self) {
        self.user_reduced = !self.user_reduced;
        self.machine.reduced = self.user_reduced || self.system_reduced;
        self.emit(Out::Remember(Preference::ReducedMotion(self.user_reduced)));
    }

    pub fn toggle_capture(&mut self) {
        self.machine.visible = !self.machine.visible;
        self.emit(Out::Remember(Preference::VisibleInCapture(
            self.machine.visible,
        )));
        self.emit(Out::Rebuild);
    }

    pub fn collapse(&mut self) {
        if !matches!(
            self.machine.view,
            View::Pronto | View::Erro | View::Pergunta | View::Menu | View::Dados | View::Escolher
        ) {
            return;
        }
        self.drop_collapse();
        self.emit(Out::ReleaseFocus);
        if self.running_mode != Some(Mode::Mostrar) {
            self.highlight_due = None;
            self.emit(Out::ClearHighlights);
        }
        self.machine.idle();
    }

    pub fn hover(&mut self, area: Option<Area>, now: Duration) {
        if area == self.machine.hover {
            return;
        }
        let was = self.machine.hover;
        self.machine.hover = area;
        if is_menu_view(self.machine.view) {
            if area.is_some() {
                self.menu_visitado = true;
                self.drop_collapse();
            } else if !self.machine.primeira_vez {
                self.collapse_due = Some(
                    now + if self.menu_visitado {
                        MENU_DURATION
                    } else {
                        MENU_FORA_DURATION
                    },
                );
            }
        } else if was.is_none() != area.is_none() {
            if self.machine.view == View::Parado {
                self.machine.view_serial += 1;
            } else if self.machine.view == View::Pronto {
                if area.is_none() {
                    let left = self.collapse_left.unwrap_or(RESULT_DURATION);
                    self.schedule_collapse(left, now);
                } else {
                    self.pause_collapse(now);
                }
            }
        }
    }

    pub fn field_changed(&mut self, draft: bool, lines: usize) {
        self.machine.draft = draft;
        self.machine.lines = lines;
    }

    // ------------------------------------------------------------------ tarefas

    pub fn send(&mut self, text: &str, now: Duration) -> bool {
        self.send_with_audio(text, None, now)
    }

    fn send_with_audio(&mut self, text: &str, audio: Option<Wav>, now: Duration) -> bool {
        let text = py_strip(text);
        if !self.machine.connected || (text.is_empty() && audio.is_none()) {
            return false;
        }
        if text.chars().count() > MAX_TASK_CHARS {
            self.notice("Pedido muito longo: no máximo 3.000 caracteres.", now);
            return false;
        }
        if self.machine.busy {
            let steer_text = if text.is_empty() {
                AUDIO_STEER.to_owned()
            } else {
                text.to_owned()
            };
            self.steer(steer_text, audio);
        } else {
            let task_text = if text.is_empty() {
                AUDIO_TASK.to_owned()
            } else {
                text.to_owned()
            };
            self.start_task(task_text, self.machine.mode, audio);
        }
        true
    }

    fn start_task(&mut self, text: String, mode: Mode, audio: Option<Wav>) {
        self.task_seq += 1;
        let task = self.task_seq;
        self.ultimo_pedido = audio.is_none().then(|| (text.clone(), mode));
        self.drop_collapse();
        self.highlight_due = None;
        self.emit(Out::ClearHighlights);
        self.emit(Out::ReleaseFocus);
        self.emit(Out::ClearEntry);
        self.machine.start_task();
        self.running_mode = Some(mode);
        self.emit(Out::Send(Command::Run {
            task,
            text,
            mode,
            audio,
        }));
    }

    fn steer(&mut self, text: String, audio: Option<Wav>) {
        self.emit(Out::ReleaseFocus);
        self.emit(Out::ClearEntry);
        self.machine.back_to_work();
        self.steer_paused = false;
        self.emit(Out::Send(Command::Steer { text, audio }));
        self.machine
            .activity("Ajustando o pedido…", None, Some(Phase::Pensando));
    }

    pub fn cancel_task(&mut self) {
        if !self.machine.busy {
            return;
        }
        self.task_seq += 1;
        self.emit(Out::ReleaseFocus);
        self.emit(Out::Send(Command::Cancel));
        self.card = None;
        self.steer_paused = false;
        self.machine.stop();
        self.machine.idle();
        self.highlight_due = None;
        self.emit(Out::ClearHighlights);
    }

    fn end_task(&mut self, now: Duration) {
        self.card = None;
        self.steer_paused = false;
        self.emit(Out::ReleaseFocus);
        self.emit(Out::HideCursor);
        if self.running_mode == Some(Mode::Mostrar) {
            self.highlight_due = Some(now + HIGHLIGHT_DURATION);
        } else {
            self.highlight_due = None;
            self.emit(Out::ClearHighlights);
        }
    }

    fn show_result(&mut self, kind: DoneKind, text: &str, now: Duration) {
        self.machine.finish(kind, text);
        self.machine.retry = false;
        if kind == DoneKind::Done {
            if self.machine.hover.is_none() {
                self.schedule_collapse(RESULT_DURATION, now);
            } else {
                self.collapse_left = Some(RESULT_DURATION);
            }
        }
    }

    fn notice(&mut self, text: &str, now: Duration) {
        if self.machine.busy {
            self.emit(Out::ReleaseFocus);
            self.machine.back_to_work();
            self.resume_after_steer();
            self.machine.activity(text, None, None);
        } else {
            self.emit(Out::ReleaseFocus);
            self.show_result(DoneKind::Error, text, now);
        }
    }

    // ------------------------------------------------------------------ recolher o resultado

    fn schedule_collapse(&mut self, duration: Duration, now: Duration) {
        let dur = duration.max(MIN_COLLAPSE_DURATION);
        self.collapse_left = Some(dur);
        self.collapse_due = Some(now + dur);
    }

    fn pause_collapse(&mut self, now: Duration) {
        if let Some(due) = self.collapse_due.take() {
            self.collapse_left = Some(due.saturating_sub(now));
        }
    }

    fn drop_collapse(&mut self) {
        self.collapse_due = None;
        self.collapse_left = None;
    }

    // ------------------------------------------------------------------ cartões e eventos do motor

    pub fn answer(&mut self, accepted: bool) {
        let Some(card) = self.card.take() else {
            return;
        };
        match card {
            Card::Download { attempt } => {
                if !accepted {
                    self.cancel_connect();
                    return;
                }
                if !self.connecting || attempt != self.attempt_seq {
                    return;
                }
                self.machine.working(
                    "Baixando o agente do Google…",
                    Some(Icon::Baixar),
                    Phase::Pensando,
                );
                self.emit(Out::Send(Command::Connect {
                    attempt,
                    download: true,
                }));
            }
            Card::Engine { id } => {
                self.emit(Out::Send(Command::Answer { id, ok: accepted }));
                self.machine.back_to_work();
                self.resume_after_steer();
            }
            Card::Instalar | Card::Entrar => {
                if accepted {
                    let ia = self.machine.ia;
                    self.emit(if card == Card::Instalar {
                        Out::OpenInstallPage(ia)
                    } else {
                        Out::OpenLogin(ia)
                    });
                }
                self.machine.idle();
            }
        }
    }

    pub fn on_event(&mut self, event: Event, now: Duration) {
        if self.closing {
            return;
        }
        match event {
            Event::Activity {
                task,
                text,
                icon,
                phase,
            } => {
                if task != self.task_seq || !self.machine.busy {
                    return;
                }
                if !text.is_empty() {
                    self.last_step = text.chars().take(160).collect();
                }
                self.machine.activity(&text, icon, Some(phase));
            }
            Event::Confirm { task, id, decision } => {
                if task != self.task_seq || !self.machine.busy {
                    return;
                }
                self.cancel_recording_for_card();
                self.emit(Out::ReleaseFocus);
                self.card = Some(Card::Engine { id });
                self.card_since = now;
                let question = if decision.question.is_empty() {
                    "Posso continuar?"
                } else {
                    &decision.question
                };
                self.machine
                    .confirm(question, decision.detail, &decision.ok_label, decision.icon);
            }
            Event::Handoff { task, id, text } => {
                if task != self.task_seq || !self.machine.busy {
                    return;
                }
                self.cancel_recording_for_card();
                self.emit(Out::ReleaseFocus);
                self.card = Some(Card::Engine { id });
                self.card_since = now;
                self.machine.handoff(text);
            }
            Event::Dismiss { id } => {
                if !matches!(self.card, Some(Card::Engine { id: open_id }) if open_id == id) {
                    return;
                }
                self.card = None;
                self.machine.back_to_work();
                self.resume_after_steer();
            }
            Event::Done { task, kind, text } => {
                if task != self.task_seq || !self.machine.busy {
                    return;
                }
                self.end_task(now);
                // Um erro sem texto não pode aparecer como "Pronto.": a vista tem texto próprio.
                let text = if text.is_empty() && kind != DoneKind::Error {
                    "Pronto.".to_owned()
                } else {
                    text
                };
                self.last_step = text.chars().take(160).collect();
                if !self.machine.connected && kind == DoneKind::Ask {
                    self.show_result(
                        DoneKind::Error,
                        "A conexão com o agente foi encerrada.",
                        now,
                    );
                    return;
                }
                self.show_result(kind, &text, now);
                // Sem a IA, o botão reconecta; o pedido a pessoa refaz.
                self.machine.retry = self.ultimo_pedido.is_some() || !self.machine.connected;
            }
            Event::Connection { attempt, state } => {
                if attempt != self.attempt_seq {
                    return;
                }
                self.on_connection(attempt, state, now);
            }
            Event::Agente(aviso) => self.on_agente(aviso),
        }
    }

    fn cancel_recording_for_card(&mut self) {
        if self.recording || self.awaiting_audio {
            let was_recording = self.recording;
            self.recording = false;
            self.awaiting_audio = false;
            self.voice_due = None;
            self.emit(Out::CancelRecording);
            if was_recording {
                self.machine.stop_listening();
            }
        }
    }

    fn on_connection(&mut self, attempt: u64, state: Connection, now: Duration) {
        match state {
            Connection::Progress { text } => {
                if !self.connecting {
                    return;
                }
                self.machine.text = text;
            }
            Connection::Missing { text, can_download } => {
                if !self.connecting {
                    return;
                }
                if self.auto_connecting {
                    self.connecting = false;
                    self.auto_connecting = false;
                    self.card = None;
                    self.machine.idle();
                } else if can_download {
                    self.card = Some(Card::Download { attempt });
                    self.card_since = now;
                    self.machine.confirm(
                        "Baixar o agente do Google?",
                        "São 333 MB do Google. O login e a cota ficam com o Google.",
                        "Baixar",
                        Icon::Baixar,
                    );
                } else {
                    self.drop_connection_state();
                    self.show_result(DoneKind::Error, &text, now);
                    self.machine.retry = true;
                }
            }
            Connection::Connected { model, audio } => {
                if !self.connecting {
                    return;
                }
                self.connecting = false;
                self.auto_connecting = false;
                self.card = None;
                self.machine.connected = true;
                self.machine.model = if model.is_empty() {
                    self.provider_name.to_owned()
                } else {
                    model
                };
                self.model_audio = audio;
                self.machine.audio = self.audio_ready() && audio;
                self.machine.idle();
                self.emit(Out::Remember(Preference::LoggedIn(true)));
            }
            Connection::Failed { text } => {
                if !self.connecting {
                    return;
                }
                self.drop_connection_state();
                self.show_result(DoneKind::Error, &text, now);
                self.machine.retry = true;
            }
            Connection::PrecisaInstalar | Connection::PrecisaEntrar => {
                if !self.connecting {
                    return;
                }
                let sozinho = self.auto_connecting;
                self.drop_connection_state();
                let nome = self.provider_name;
                let (card, pergunta, detalhe, ok) = if state == Connection::PrecisaInstalar {
                    if sozinho {
                        // Ninguém pediu nada ainda: fica só o botão de conectar.
                        self.machine.idle();
                        return;
                    }
                    (
                        Card::Instalar,
                        format!("O {nome} não está neste PC"),
                        "Instale pela página oficial e depois clique em Conectar.",
                        "Abrir página",
                    )
                } else {
                    (
                        Card::Entrar,
                        format!("Entre na sua conta do {nome}"),
                        "Uma janela vai abrir para você entrar. Depois clique em Conectar.",
                        "Entrar",
                    )
                };
                self.card = Some(card);
                self.card_since = now;
                self.machine.confirm(pergunta, detalhe, ok, Icon::Globo);
            }
            Connection::Disconnected => {
                if !self.machine.connected && !self.connecting {
                    return;
                }
                self.connecting = false;
                self.auto_connecting = false;
                self.machine.connected = false;
                self.machine.model.clear();
                self.model_audio = false;
                if self.machine.busy {
                    // Mantém a tarefa aberta; o Event::Done que chega em seguida mostra o desfecho.
                    return;
                }
                self.card = None;
                match self.machine.view {
                    View::Pergunta => {
                        self.emit(Out::ReleaseFocus);
                        self.show_result(
                            DoneKind::Error,
                            "A conexão com o agente foi encerrada.",
                            now,
                        );
                        self.machine.retry = true;
                    }
                    View::Pronto | View::Erro => {}
                    _ => {
                        if self.recording || self.awaiting_audio {
                            self.recording = false;
                            self.awaiting_audio = false;
                            self.voice_due = None;
                            self.emit(Out::CancelRecording);
                        }
                        self.emit(Out::ReleaseFocus);
                        self.drop_collapse();
                        self.machine.idle();
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------ voz

    pub fn mic_down(&mut self, now: Duration) {
        self.mic_down_at = now;
        if !self.recording {
            self.start_voice(now);
        }
    }

    pub fn mic_up(&mut self, now: Duration) {
        if self.recording && now.saturating_sub(self.mic_down_at) >= HOLD_DURATION {
            self.finish_voice();
        }
    }

    pub fn start_voice(&mut self, now: Duration) {
        if self.recording
            || self.awaiting_audio
            || self.card.is_some()
            || !(self.has_mic && self.machine.audio && self.machine.connected)
        {
            return;
        }
        self.recording = true;
        self.voice_started = now;
        self.voice_due = Some(now + MAX_VOICE_DURATION);
        self.drop_collapse();
        self.machine.listen();
        self.emit(Out::StartRecording);
    }

    pub fn level(&mut self, level: f32, now: Duration) {
        if !self.recording {
            return;
        }
        self.machine.elapsed = now.saturating_sub(self.voice_started).as_secs_f32();
        self.machine.push_level(level);
    }

    pub fn cancel_voice(&mut self) {
        if !self.recording && !self.awaiting_audio {
            return;
        }
        let was_recording = self.recording;
        self.recording = false;
        self.awaiting_audio = false;
        self.voice_due = None;
        self.emit(Out::CancelRecording);
        if was_recording {
            self.machine.stop_listening();
            if is_entry_view(self.machine.view) {
                self.emit(Out::WantFocus);
            }
        }
    }

    pub fn finish_voice(&mut self) {
        if !self.recording {
            return;
        }
        self.recording = false;
        self.awaiting_audio = true;
        self.voice_due = None;
        self.machine.stop_listening();
        self.emit(Out::StopRecording);
    }

    pub fn recorded(&mut self, wav: Option<Wav>, field: Field<'_>, now: Duration) {
        if !self.awaiting_audio {
            return;
        }
        self.awaiting_audio = false;
        match wav {
            None => {
                self.notice("Áudio curto demais. Segure o microfone para falar.", now);
            }
            Some(bytes) if bytes.is_empty() => {
                self.notice("Áudio curto demais. Segure o microfone para falar.", now);
            }
            Some(bytes) => {
                if !self.model_audio {
                    self.notice("Este modelo não aceita áudio.", now);
                } else {
                    self.send_with_audio(field.text, Some(bytes), now);
                }
            }
        }
    }

    pub fn recording_failed(&mut self, now: Duration) {
        if !self.recording && !self.awaiting_audio {
            return;
        }
        let was_recording = self.recording;
        self.recording = false;
        self.awaiting_audio = false;
        self.voice_due = None;
        if was_recording {
            self.machine.stop_listening();
        }
        self.notice("Não foi possível abrir o microfone.", now);
    }

    // ------------------------------------------------------------------ conexão

    pub fn auto_connect(&mut self, logged_in: bool) {
        if !logged_in || self.machine.connected || self.connecting || self.closing {
            return;
        }
        self.attempt_seq += 1;
        self.connecting = true;
        self.auto_connecting = true;
        self.drop_collapse();
        self.machine
            .working("Conectando…", Some(Icon::Globo), Phase::Pensando);
        self.emit(Out::Send(Command::Connect {
            attempt: self.attempt_seq,
            download: false,
        }));
    }

    pub fn login(&mut self) {
        if self.machine.connected || self.connecting || self.closing {
            return;
        }
        self.attempt_seq += 1;
        self.connecting = true;
        self.auto_connecting = false;
        self.drop_collapse();
        self.machine
            .working("Conectando…", Some(Icon::Globo), Phase::Pensando);
        self.emit(Out::Send(Command::Connect {
            attempt: self.attempt_seq,
            download: false,
        }));
    }

    pub fn cancel_connect(&mut self) {
        if !self.connecting {
            return;
        }
        self.drop_connection_state();
        self.emit(Out::Send(Command::Disconnect));
        self.machine.idle();
    }

    pub fn disconnect(&mut self) {
        if !self.machine.connected && !self.connecting {
            return;
        }
        self.cancel_voice();
        self.emit(Out::ReleaseFocus);
        self.highlight_due = None;
        self.emit(Out::ClearHighlights);
        self.drop_collapse();
        self.drop_connection_state();
        self.emit(Out::Send(Command::Disconnect));
        self.emit(Out::Remember(Preference::LoggedIn(false)));
        self.machine.idle();
    }

    pub fn close(&mut self) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.card = None;
        self.task_seq += 1;
        self.attempt_seq += 1;
        if self.recording || self.awaiting_audio {
            self.recording = false;
            self.awaiting_audio = false;
            self.voice_due = None;
            self.emit(Out::CancelRecording);
        }
        self.drop_collapse();
        self.highlight_due = None;
        self.connecting = false;
        self.auto_connecting = false;
        self.steer_paused = false;
        self.machine.stop();
        self.machine.connected = false;
        self.machine.model.clear();
        self.model_audio = false;
        self.emit(Out::Send(Command::Quit));
    }

    fn drop_connection_state(&mut self) {
        self.connecting = false;
        self.auto_connecting = false;
        self.card = None;
        self.task_seq += 1;
        self.attempt_seq += 1;
        self.steer_paused = false;
        self.machine.stop();
        self.machine.connected = false;
        self.machine.model.clear();
        self.model_audio = false;
    }
}
