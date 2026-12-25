//! Coordena uma tarefa e só executa propostas da observação ainda válida.
use super::*;
use crate::{
    expressao::Expressao,
    memoria::{Memoria, PendingAsk},
    prompt,
    voz::Wav,
};
use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};

pub fn continues(s: &str) -> bool {
    static RE: LazyLock<Option<Expressao>> = LazyLock::new(|| {
        Expressao::nova(r"(?i)\A\W*(?:noclip\W+)?(?:pode |vai |ent[aã]o )?(?:continu(?:a|e|ar)|prossiga|segue)(?: de onde parou| a[ií]| jogando| por favor| pfv?)?\W*\z").ok()
    });
    RE.as_ref().is_some_and(|r| r.is_match(s))
}
pub fn refers_back(s: &str) -> bool {
    static RE: LazyLock<Option<Expressao>> = LazyLock::new(|| {
        Expressao::nova(r"(?i)\b(?:de novo|outra vez|novamente|mais uma vez|n?el[ea]s?|del[ea]s?|o mesmo|a mesma|igual antes|como antes)\b").ok()
    });
    RE.as_ref().is_some_and(|r| r.is_match(s))
}
pub fn endless(s: &str) -> bool {
    static RE: LazyLock<Option<Expressao>> = LazyLock::new(|| {
        Expressao::nova(r"(?i)\bsem parar\b|\bat[eé] eu\b|\binfinit|\b(?:pra|para) sempre\b").ok()
    });
    RE.as_ref().is_some_and(|r| r.is_match(s))
}

/// Conta turnos sem avanço e distingue espera de tela parada.
#[derive(Default)]
pub struct Patience {
    pub endless: bool,
    stuck: usize,
    slow: usize,
    pub waiting: bool,
}
impl Patience {
    pub fn new(endless: bool) -> Self {
        Self {
            endless,
            ..Default::default()
        }
    }
    pub fn turn(&mut self, outcome: &str) -> &'static str {
        self.waiting = outcome == "waited";
        if matches!(outcome, "moved" | "again") {
            self.stuck = 0
        }
        match outcome {
            "moved" => self.slow = 0,
            "" => self.stuck += 1,
            _ => self.slow += 1,
        }
        if self.stuck >= 15 {
            "Tentei várias vezes e nada mudou na tela. Parei por aqui."
        } else if self.slow >= 60 && !self.endless {
            "Faz tempo que nada avança. Diga “continua” para eu seguir."
        } else {
            ""
        }
    }
}

/// Recorte pedido para o próximo quadro da mesma janela.
pub(super) struct Zoom {
    pub hwnd: Option<isize>,
    pub region: Rect,
    pub area: Area,
}

pub(super) fn uid() -> String {
    format!("{:016x}", RandomState::new().hash_one(()))
}

impl Motor<'_> {
    /// Uma falha recuperável ao preparar a sessão também conta para o limite.
    pub(super) fn ensure_session(
        &mut self,
        model: &mut dyn Model,
        note: &mut String,
    ) -> Res<Option<String>> {
        loop {
            self.controle.check()?;
            let start = self.clock.now();
            let result = model.begin_task(&self.cancel);
            self.record("session", start);
            self.controle.check()?;
            match result {
                Ok(()) => return Ok(None),
                Err(ModelError::Retry(e)) => {
                    if let Some(limit) = self.plan_retry(&e, note) {
                        return Ok(Some(limit));
                    }
                }
                Err(e) => return Err(self.model_error(e)),
            }
        }
    }
    pub(super) fn plan_retry(&mut self, e: &str, note: &mut String) -> Option<String> {
        self.lost(&format!("proposta inválida: {e}"));
        *note = format!(
            "Sua resposta anterior foi recusada ({e}). Envie só um JSON válido com o frame_id."
        );
        let n = self.task.consecutive_failures;
        (n >= self.config.max_failures.max(1) as usize)
            .then(|| format!("Não consegui entender o próximo passo após {n} tentativas."))
    }
    pub(super) fn model_error(&self, e: ModelError) -> DiagError {
        match e {
            ModelError::Cancelled => self.cancel_error(),
            ModelError::Gone(s) | ModelError::Login(s) => DiagError::new("NOCLIP-E10", "model", s),
            ModelError::Retry(_) => {
                DiagError::new("NOCLIP-E10", "model", "Não consegui iniciar a conversa.")
            }
        }
    }
    pub(super) fn ask(
        &mut self,
        model: &mut dyn Model,
        turn: Turn<'_>,
        uid: &str,
        options: plano::PlanOptions,
    ) -> Result<Plan, ModelError> {
        self.activity(
            &format!("Aguardando o {}…", model.label()),
            Icon::Globo,
            Phase::Pensando,
        );
        if self.controle.reason().is_some() {
            return Err(ModelError::Cancelled);
        }
        self.metrics.inc("gemini_calls", 1);
        let start = self.clock.now();
        let raw = model.ask(turn, &self.cancel);
        self.record("acp", start);
        plano::parse_plan(&raw?, uid, options).map_err(ModelError::Retry)
    }
    fn time_over(&self) -> String {
        let minutes = ((self.config.max_seconds as f64 / 60.).round_ties_even() as i64).max(1);
        let spent = if minutes % 60 == 0 {
            format!("{} h", minutes / 60)
        } else {
            format!("{minutes} min")
        };
        format!("O tempo desta tarefa ({spent}) acabou. Diga “continua” para eu seguir.")
    }
    fn limit(&self) -> Option<String> {
        if self.clock.now() >= self.task.deadline {
            return Some(self.time_over());
        }
        let n = self.config.max_actions;
        (n > 0 && self.task.actions_used >= n as usize)
            .then(|| format!("Limite de {n} ações atingido."))
    }
    pub(super) fn finish(
        &self,
        mem: &mut Memoria,
        task: &str,
        voice: bool,
        result: Res<(DoneKind, String)>,
    ) -> Res<(DoneKind, String)> {
        let now = self.clock.now();
        self.metrics
            .record("task", (now - self.task.started).as_secs_f64() * 1000.);
        let result = self.controle.check().and(result);
        if result.is_err() {
            // A pessoa não chegou a ver a pergunta.
            mem.pending_ask = None
        }
        mem.remember_turn(
            now,
            task,
            result.as_ref().map_or("(não terminou)", |(_, s)| s),
            voice,
        );
        result
    }
    /// Executa Fazer ou Manual. O chamador inicia o Controle e conserva a memória da conexão.
    pub fn run(
        &mut self,
        model: &mut dyn Model,
        mem: &mut Memoria,
        task: &str,
        audio: Option<&Wav>,
        confirm_all: bool,
    ) -> Res<(DoneKind, String)> {
        let started = self.clock.now();
        let deadline = if self.config.max_seconds > 0 {
            started.saturating_add(Duration::from_secs(self.config.max_seconds as u64))
        } else {
            Duration::MAX
        };
        self.task = Tarefa {
            id: self.task.id,
            started,
            deadline,
            confirm_all,
            pedido: task.trim().into(),
            ..Default::default()
        };
        self.hands.watch(true);
        let result = self.run_loop(model, mem, task, audio);
        self.hands.watch(false);
        self.hands.hide_cursor();
        self.hands.clear();
        self.finish(mem, task, audio.is_some(), result)
    }
    /// A política recebe só palavras da pessoa. A pergunta da IA fica no contexto.
    fn prepare_task(&mut self, mem: &mut Memoria, task: &str) -> (String, Vec<String>, bool) {
        let mut effective = self.task.pedido.clone();
        let mut conversation = vec![];
        let followup;
        if let Some(a) = mem.take_ask(self.task.started) {
            followup = true;
            let q = a.question.trim();
            self.task.history = a.history;
            self.task.history.push(format!("Noclip perguntou: {q}"));
            self.task.history.push("usuário respondeu ao pedido".into());
            effective = format!(
                "{}\nResposta do usuário à pergunta '{q}': {effective}",
                a.task.trim()
            );
            self.task.pedido = format!("{} {}", a.task.trim(), self.task.pedido)
                .trim()
                .into();
        } else {
            conversation = mem.conversation(self.task.started);
            let continuing = !conversation.is_empty() && continues(task);
            followup = continuing || !conversation.is_empty() && refers_back(task);
            if continuing && let Some(prev) = mem.last_request(self.task.started) {
                self.task.pedido = format!("{prev} {}", self.task.pedido);
                effective = format!("{prev}\nO usuário pediu para continuar de onde parou.");
            }
        }
        (effective, conversation, followup)
    }
    fn run_loop(
        &mut self,
        model: &mut dyn Model,
        mem: &mut Memoria,
        task: &str,
        audio: Option<&Wav>,
    ) -> Res<(DoneKind, String)> {
        let (mut effective, conversation, followup) = self.prepare_task(mem, task);
        let mut patience = Patience::new(endless(&self.task.pedido));
        let mut note = String::new();
        let fallback_reason = if audio.is_none() && !followup {
            match self.try_shortcut(&effective)? {
                atalho::ShortcutOutcome::Solved(kind, text) => return Ok((kind, text)),
                atalho::ShortcutOutcome::Fallback(info) => {
                    self.task.recent_controls = info.recent_controls;
                    if !info.prefix_done.is_empty() {
                        self.task.history.push(format!(
                            "Busca já solicitada no navegador: {}",
                            info.prefix_done
                        ));
                        note = "Confira a busca já iniciada e continue o restante do pedido sem repeti-la.".into();
                    }
                    info.reason
                }
            }
        } else if audio.is_some() {
            "voice"
        } else {
            "followup"
        };
        self.metrics.inc("gemini_tasks", 1);
        self.metrics.motivo_ia(fallback_reason);
        if let Some(limit) = self.ensure_session(model, &mut note)? {
            return Ok((DoneKind::Limit, limit));
        }
        let cfg = self.config;
        let batch = cfg.enable_batch_steps && !self.task.confirm_all;
        let options = plano::PlanOptions {
            training: false,
            mode: Mode::Fazer,
            allow_batch: batch,
            max_batch: if batch {
                cfg.max_batch_steps.max(1) as usize
            } else {
                1
            },
        };
        let mut internal = 0;
        let mut zoom = None;
        loop {
            self.wait_if_paused()?;
            if let Some(s) = self.limit() {
                return Ok((DoneKind::Limit, s));
            }
            if cfg.max_internal_steps > 0 && internal >= cfg.max_internal_steps {
                return Ok((
                    DoneKind::Limit,
                    "Limite de turnos da tarefa atingido.".into(),
                ));
            }
            if internal > 0 {
                let reason = patience.turn(self.task.outcome);
                if !reason.is_empty() {
                    return Ok((DoneKind::Limit, reason.into()));
                }
            }
            self.task.waiting = patience.waiting;
            self.task.outcome = "";
            internal += 1;
            let turns = i64::from(model.turns());
            if cfg.max_turns_per_session > 0 && turns >= cfg.max_turns_per_session {
                if let Some(limit) = self.ensure_session(model, &mut note)? {
                    return Ok((DoneKind::Limit, limit));
                }
            } else if turns + 1 == cfg.max_turns_per_session {
                model.warm()
            }
            let mut notes = vec![];
            if internal == 1 && model.turns() > 0 {
                notes.push("Este é um pedido novo do usuário. Cumpra só ele; a conversa recente serve apenas para entender referências.".into())
            }
            // Limpa antes de consumir a fila: uma correção posterior ainda invalida o quadro.
            self.controle.take_reobserve();
            let (steer, voice) = self.controle.consume_steering();
            if !steer.is_empty() || voice.is_some() {
                zoom = None
            }
            if !steer.is_empty() {
                self.task.pedido = format!("{} {steer}", self.task.pedido).trim().into();
                effective.push_str(&format!("\nCorreção do usuário: {steer}"));
                notes.push(format!("O usuário corrigiu o pedido: {steer}"));
            }
            if !note.is_empty() {
                notes.push(std::mem::take(&mut note))
            }
            self.activity("Observando a tela…", Icon::Olho, Phase::Pensando);
            let start = self.clock.now();
            let observed = self.observe_zoom(true, true, zoom.take());
            self.record("vision", start);
            let (mut o, subbox) = observed?;
            let id = uid();
            let agents = self.agentes_texto();
            let history = &self.task.history;
            let prompt = prompt::build_fazer(&prompt::FazerInput {
                task: &effective,
                uid: &id,
                active: &o.active_text,
                windows: &o.windows_text,
                tabs: &o.tabs_text,
                elements: &o.elements_text,
                agents: &agents,
                history: &history[history.len().saturating_sub(15)..],
                conversation: &conversation,
                note: &notes.join(" "),
                include_system: false,
                zoomed: subbox.is_some(),
                max_batch: options.max_batch,
            });
            // Uma conversa nova ainda não ouviu o pedido falado.
            let unheard = internal == 1 || model.turns() == 0;
            let answer = self.ask(
                model,
                Turn {
                    prompt: &prompt,
                    image: o.image_block.as_ref(),
                    audio: voice.as_ref().or(audio.filter(|_| unheard)),
                },
                &id,
                options,
            );
            if let Err(e @ (ModelError::Gone(_) | ModelError::Login(_))) = answer {
                return Err(self.model_error(e));
            }
            if self.controle.guard(o.revision).is_err()
                || matches!(answer, Err(ModelError::Cancelled))
            {
                self.metrics.inc("discarded_stale_proposals", 1);
                self.controle.check()?;
                if matches!(answer, Err(ModelError::Cancelled)) {
                    return Err(self.cancel_error());
                }
                continue;
            }
            let steps = match answer {
                Err(ModelError::Retry(e)) => {
                    if let Some(limit) = self.plan_retry(&e, &mut note) {
                        return Ok((DoneKind::Limit, limit));
                    }
                    continue;
                }
                Err(e) => return Err(self.model_error(e)),
                Ok(Plan::One(a)) => vec![a],
                Ok(Plan::Steps { steps, .. }) => steps,
            };
            for (i, a) in steps.iter().enumerate() {
                self.wait_if_paused()?;
                if self.controle.guard(o.revision).is_err() {
                    break;
                }
                if self.clock.now() >= self.task.deadline {
                    return Ok((DoneKind::Limit, self.time_over()));
                }
                match a.what {
                    Do::Done => {
                        return Ok((
                            DoneKind::Done,
                            if a.reason.is_empty() {
                                "Pronto.".into()
                            } else {
                                a.reason.clone()
                            },
                        ));
                    }
                    Do::Ask => {
                        let question = if a.reason.is_empty() {
                            "Preciso de uma informação para continuar.".into()
                        } else {
                            a.reason.clone()
                        };
                        let h = &self.task.history;
                        mem.pending_ask = Some(PendingAsk {
                            task: self.task.pedido.clone(),
                            history: h[h.len().saturating_sub(12)..].to_vec(),
                            question: question.clone(),
                            ts: self.clock.now(),
                        });
                        return Ok((DoneKind::Ask, question));
                    }
                    Do::Zoom(area) => {
                        zoom = Some(Zoom {
                            hwnd: hwnd(o.fg.as_ref()),
                            region: o.region,
                            area,
                        });
                        self.metrics.inc("zoom_steps", 1);
                        break;
                    }
                    _ => {}
                }
                if let Some(s) = self.limit() {
                    return Ok((DoneKind::Limit, s));
                }
                let result = match &a.what {
                    Do::Agent {
                        quem,
                        folder,
                        text,
                        resume,
                    } => self.passar_agente(*quem, folder, text, *resume)?,
                    Do::StopAgent => self.parar_agente(),
                    _ => self.run_step(a, &mut o, subbox, false)?,
                };
                let stop = matches!(result, StepResult::Reobserve(_));
                match result {
                    StepResult::Done(k, s) => return Ok((k, s)),
                    StepResult::Limit(s) => return Ok((DoneKind::Limit, s)),
                    StepResult::Ok(s) | StepResult::Reobserve(s) => {
                        if !s.is_empty() {
                            note = s
                        }
                    }
                }
                let n = self.task.consecutive_failures;
                if n > 0 && n >= cfg.max_failures as usize {
                    return Ok((
                        DoneKind::Limit,
                        format!("Parei após {n} falhas seguidas. {note}")
                            .trim()
                            .into(),
                    ));
                }
                if stop {
                    break;
                }
                if i + 1 < steps.len()
                    && let (Some(before), Some(after)) =
                        (hwnd(o.fg.as_ref()), hwnd(self.screen.foreground().as_ref()))
                    && before != after
                {
                    self.task
                        .history
                        .push("a janela ativa mudou durante o lote; reobservando".into());
                    break;
                }
            }
        }
    }
}
