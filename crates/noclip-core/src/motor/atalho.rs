//! Atalhos que resolvem o pedido sem a IA principal e escolha rápida pelo [`Decider`].
//!
//! Os quatro caminhos (sequência local, pesquisa que continua, menu em dois cliques e escolha pelo
//! Decider) são separados e devolvem [`ShortcutOutcome`], evitando campos soltos no motor.

use std::cell::RefCell;
use std::sync::LazyLock;

use regex::Regex;

use super::julgar::browser;
use super::*;
use crate::{
    atalhos::{self, TargetRequest},
    texto,
    visao_decider::{self as vd, Intent},
};

/// O que a tentativa de atalho devolve para `Motor::run`.
pub(super) enum ShortcutOutcome {
    /// Resolveu (ou encerrou com aviso) sem precisar abrir conversa com a IA.
    Solved(DoneKind, String),
    /// Segue para a IA levando o motivo técnico e o que já foi adiantado.
    Fallback(FallbackInfo),
}

/// Estado deixado pelo atalho para o primeiro turno da IA.
pub(super) struct FallbackInfo {
    pub reason: &'static str,
    pub prefix_done: String,
    pub recent_controls: Option<RecentControls>,
}

impl FallbackInfo {
    fn plain(reason: &'static str) -> Self {
        Self {
            reason,
            prefix_done: String::new(),
            recent_controls: None,
        }
    }
}

/// Controles lidos há pouco que podem ser reaproveitados se a tela não mudou.
pub(super) struct RecentControls {
    pub at: Duration,
    pub revision: u64,
    pub obs: Box<Observation>,
}

enum VisualAnswer {
    Check(bool),
    Action(Action),
}

enum StepFlow {
    Continue(String),
    Stop(ShortcutOutcome),
}

fn max_limit(value: i64) -> usize {
    if value <= 0 {
        usize::MAX
    } else {
        usize::try_from(value).unwrap_or(usize::MAX)
    }
}

fn is_point_action(what: &Do) -> bool {
    matches!(
        what,
        Do::Click(_)
            | Do::DoubleClick(_)
            | Do::RightClick(_)
            | Do::Hover(_)
            | Do::Scroll { .. }
            | Do::Drag { .. }
    )
}

fn is_nav_action(what: &Do) -> bool {
    matches!(
        what,
        Do::OpenApp(_) | Do::OpenUrl(_) | Do::FocusWindow(_) | Do::SwitchTab(_)
    )
}

fn has_element_id(what: &Do) -> bool {
    matches!(
        what,
        Do::Click(Place::Element(_))
            | Do::DoubleClick(Place::Element(_))
            | Do::RightClick(Place::Element(_))
            | Do::Hover(Place::Element(_))
    )
}

fn element_id_of(what: &Do) -> Option<u32> {
    match what {
        Do::Click(Place::Element(id))
        | Do::DoubleClick(Place::Element(id))
        | Do::RightClick(Place::Element(id))
        | Do::Hover(Place::Element(id)) => Some(*id),
        _ => None,
    }
}

fn tab_hotkey_app(app: &str) -> bool {
    browser(app) || matches!(app, "windowsterminal.exe" | "notepad++.exe" | "notepad.exe")
}

/// Confere se o atalho de teclado faz sentido para a janela ativa.
pub(super) fn hotkey_allowed_for(
    step: &Action,
    fg: Option<&WindowInfo>,
    strict_tabs: bool,
) -> bool {
    let Do::Hotkey(keys) = &step.what else {
        return true;
    };
    let browser_only = matches!(
        keys.as_str(),
        "ctrl+f" | "alt+right" | "ctrl+home" | "ctrl+end"
    ) || keys
        .strip_prefix("ctrl+")
        .is_some_and(|k| k.len() == 1 && matches!(k.as_bytes()[0], b'1'..=b'9'));
    if browser_only {
        return fg.is_some_and(|w| browser(&w.app));
    }
    let tab_key = matches!(
        keys.as_str(),
        "ctrl+t" | "ctrl+w" | "ctrl+shift+t" | "ctrl+tab" | "ctrl+shift+tab"
    );
    if strict_tabs && tab_key {
        return fg.is_some_and(|w| tab_hotkey_app(&w.app));
    }
    true
}

#[allow(clippy::expect_used)]
static SHOW_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\A(?:onde (?:fica|esta|ta)|mostre|mostra|aponte|aponta) (?:o |a )?")
        .expect("prefixo de show_target")
});

impl Motor<'_> {
    fn visual_enabled(&self) -> bool {
        self.config.enable_decisions
            && self.config.enable_decisions_vision
            && self.config.decisions_provider == "openrouter"
            && self.config.enable_uia
    }

    fn decider_available(&self) -> bool {
        self.decider.as_deref().is_some_and(Decider::available)
    }

    fn same_request(&mut self, fg: &WindowInfo, rev: u64) -> Res<bool> {
        self.controle.check()?;
        if self.controle.needs_reobserve()
            || self.controle.paused()
            || self.controle.revision() != rev
        {
            return Ok(false);
        }
        let now = self.screen.foreground();
        Ok(now.is_some_and(|w| w.hwnd == fg.hwnd && w.title == fg.title))
    }

    /// Espera curta com cortes de até 25 ms. Devolve `false` se pausou, pediu reobservação ou
    /// chegou correção (`steer`); cancelamento sobe como `NOCLIP-E01`.
    fn sleep_shortcut(&mut self, d: Duration, rev: u64) -> Res<bool> {
        let end = self.clock.now().saturating_add(d);
        loop {
            self.controle.check()?;
            if self.controle.paused() {
                self.wait_if_paused()?;
            }
            if self.controle.needs_reobserve() || self.controle.revision() != rev {
                return Ok(false);
            }
            let left = end.saturating_sub(self.clock.now());
            if left.is_zero() {
                return Ok(true);
            }
            self.sleep(left.min(ms(25)))?;
        }
    }

    fn resolve_local(&mut self, query: &str) -> Option<Vec<Action>> {
        let screen = RefCell::new(&mut *self.screen);
        atalhos::resolve(
            query,
            || screen.borrow_mut().app_names(ms(150)),
            || {
                screen
                    .borrow_mut()
                    .windows()
                    .into_iter()
                    .map(|w| (w.id, w.title))
                    .collect()
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn pick(
        &mut self,
        task: &str,
        choices: &[(String, String)],
        instructions: &str,
        fg: &WindowInfo,
        picture: Option<&Picture>,
        rev: u64,
        fallback: &mut &'static str,
    ) -> Res<Option<String>> {
        if choices.is_empty() || !self.same_request(fg, rev)? {
            return Ok(None);
        }
        self.activity(
            if picture.is_some() {
                "Conferindo a tela…"
            } else {
                "Escolhendo o destino…"
            },
            Icon::Olho,
            Phase::Pensando,
        );
        let stage = if picture.is_some() {
            "decider_vision"
        } else {
            "decider_target"
        };
        let timeout_ms = if picture.is_some() {
            self.config.decisions_vision_timeout_ms
        } else {
            self.config.decisions_timeout_ms
        };
        let timeout = ms(timeout_ms.max(0) as u64);
        let start = self.clock.now();
        let end = start.saturating_add(timeout);
        let pending = self.decider.as_deref_mut().and_then(|d| {
            d.choose(Question {
                task,
                choices,
                instructions,
                picture,
                timeout,
            })
        });
        let Some(mut pending) = pending else {
            self.record(stage, start);
            *fallback = "unavailable";
            return Ok(None);
        };
        let answer = loop {
            self.controle.check()?;
            if self.controle.needs_reobserve()
                || self.controle.paused()
                || self.controle.revision() != rev
            {
                drop(pending);
                self.record(stage, start);
                *fallback = "changed";
                return Ok(None);
            }
            if let Some(res) = pending() {
                break Some(res);
            }
            let now = self.clock.now();
            if now >= end {
                break None;
            }
            self.sleep(end.saturating_sub(now).min(ms(10)))?;
        };
        self.record(stage, start);
        let Some(choice) = answer else {
            drop(pending);
            self.metrics.inc("decisions_expired", 1);
            *fallback = "timeout";
            return Ok(None);
        };
        if self.clock.now() > end {
            self.metrics.inc("decisions_expired", 1);
            *fallback = "timeout";
            return Ok(None);
        }
        if !self.same_request(fg, rev)? {
            *fallback = "changed";
            return Ok(None);
        }
        match choice {
            Some(key) if choices.iter().any(|(k, _)| k == &key) => Ok(Some(key)),
            _ => {
                *fallback = "uncertain";
                Ok(None)
            }
        }
    }

    fn destination(
        &mut self,
        task: &str,
        request: &Intent,
        tabs: Option<Vec<TabInfo>>,
        rev: u64,
        fallback: &mut &'static str,
    ) -> Res<Option<Action>> {
        let Some(fg) = self.screen.foreground() else {
            return Ok(None);
        };
        let tabs = tabs.unwrap_or_else(|| self.screen.tabs(true));
        let mut options: Vec<(String, String)> = Vec::new();
        let mut actions: Vec<Action> = Vec::new();

        let mut add = |name: &str, description: &str, step: Action| {
            let key_name = texto::key_atalhos(name);
            if name.is_empty() || vd::is_private(&key_name) || vd::is_danger(&key_name) {
                return;
            }
            let key = format!("destino_{}", options.len() + 1);
            let short: String = name.chars().take(80).collect();
            options.push((key, format!("{description} · {short}")));
            actions.push(step);
        };

        let open_words: Vec<&str> = match request {
            Intent::Open(label) => atalhos::split_python_whitespace(label)
                .filter(|w| w.chars().count() >= 3)
                .collect(),
            _ => Vec::new(),
        };

        for tab in &tabs {
            if matches!(request, Intent::Open(_))
                && !open_words
                    .iter()
                    .any(|w| texto::key_atalhos(&tab.title).contains(w))
            {
                continue;
            }
            add(
                &tab.title,
                "Aba",
                Action::new(Do::SwitchTab(tab.id), "Indo para a aba solicitada"),
            );
        }
        if matches!(request, Intent::Open(_)) {
            for win in self.screen.windows() {
                if !win.active
                    && open_words
                        .iter()
                        .any(|w| texto::key_atalhos(&win.title).contains(w))
                {
                    add(
                        &win.title,
                        "Janela",
                        Action::new(Do::FocusWindow(win.id), "Indo para a janela solicitada"),
                    );
                }
            }
            for app in self.screen.app_names(ms(50)) {
                if open_words
                    .iter()
                    .any(|w| texto::key_atalhos(&app).contains(w))
                {
                    let reason = format!("Abrindo {app}");
                    let step = Action::new(Do::OpenApp(app.clone()), reason);
                    add(&app, "Aplicativo", step);
                }
            }
        }
        if options.is_empty() || options.len() > 64 {
            return Ok(None);
        }
        let Some(key) = self.pick(task, &options, vd::PICK, &fg, None, rev, fallback)? else {
            return Ok(None);
        };
        let Some(pos) = options.iter().position(|(k, _)| k == &key) else {
            *fallback = "uncertain";
            return Ok(None);
        };
        let chosen_desc = &options[pos].1;
        if options.iter().filter(|(_, d)| d == chosen_desc).count() != 1 {
            *fallback = "uncertain";
            return Ok(None);
        }
        let step = actions.swap_remove(pos);
        if let Do::SwitchTab(tab_id) = step.what {
            let fresh = self.screen.tabs(true);
            let unchanged = fresh.iter().any(|t| {
                t.id == tab_id
                    && tabs.iter().any(|old| {
                        old.id == t.id && old.title == t.title && old.window_id == t.window_id
                    })
            });
            if !unchanged {
                *fallback = "changed";
                return Ok(None);
            }
        }
        Ok(Some(step))
    }

    fn visual(
        &mut self,
        task: &str,
        request: &Intent,
        obs: &Observation,
        rev: u64,
        fallback: &mut &'static str,
    ) -> Res<Option<VisualAnswer>> {
        *fallback = "no_target";
        let Some(fg) = obs.fg.as_ref() else {
            *fallback = "privacy";
            return Ok(None);
        };
        if self.config.capture_scope != "window"
            || !vd::safe_screen(Some(fg), obs.region, &obs.elements)
            || self.screen.password_seen()
            || self.screen.focused(Some(fg.hwnd)).is_password
        {
            *fallback = "privacy";
            return Ok(None);
        }
        let (targets, choices, instructions, q_task) = match request {
            Intent::Check(question) => (
                Vec::new(),
                vec![
                    ("yes".to_owned(), "Sim, evidência visível".to_owned()),
                    ("no".to_owned(), "Não, evidência do contrário".to_owned()),
                ],
                vd::CHECK,
                *question,
            ),
            _ => {
                let targets = vd::controls(&obs.elements, request);
                if targets.is_empty() {
                    return Ok(None);
                }
                let choices = vd::descriptions(&targets);
                (targets, choices, vd::PICK, task)
            }
        };
        if !self.same_request(fg, rev)? {
            *fallback = "changed";
            return Ok(None);
        }
        let som_elements: Vec<UIElement> = targets.iter().map(|(_, e)| e.clone()).collect();
        let Ok(picture) = self
            .screen
            .small_picture(&obs.img, &som_elements, obs.region)
        else {
            return Ok(None);
        };
        let Some(key) = self.pick(
            q_task,
            &choices,
            instructions,
            fg,
            Some(&picture),
            rev,
            fallback,
        )?
        else {
            return Ok(None);
        };
        if matches!(request, Intent::Check(_)) {
            self.metrics.inc("visual_checks", 1);
            return Ok(Some(VisualAnswer::Check(key == "yes")));
        }
        let Some((_, el)) = targets.into_iter().find(|(k, _)| k == &key) else {
            return Ok(None);
        };
        Ok(Some(VisualAnswer::Action(Action::new(
            Do::Click(Place::Element(el.element_id)),
            format!("Clicando em {}", el.name),
        ))))
    }

    /// Modo Mostrar: devolve uma ação de destaque sem enviar clique nem tecla.
    pub(super) fn show_target(&mut self, task: &str, obs: &Observation) -> Res<Option<Action>> {
        if !self.config.enable_local_shortcuts || obs.elements.is_empty() {
            return Ok(None);
        }
        let rev = self.controle.revision();
        let Some(obs_fg) = obs.fg.as_ref() else {
            return Ok(None);
        };
        let fg = self.screen.foreground();
        let Some(fg) = fg.filter(|w| w.hwnd == obs_fg.hwnd) else {
            return Ok(None);
        };
        let (_, folded) = atalhos::phrase(task);
        let rewritten = SHOW_PREFIX.replace(&folded, "clique em ");
        let mut chosen_id = None;
        if let Some(req @ TargetRequest::Click { .. }) = atalhos::target(&rewritten)
            && let Some(local) = atalhos::control_steps(&req, &obs.elements)
            && let Some(first) = local.first()
            && let Some(id) = element_id_of(&first.what)
        {
            chosen_id = Some(id);
            self.metrics.inc("local_hit", 1);
        }
        if chosen_id.is_none()
            && self.visual_enabled()
            && self.decider_available()
            && let Some(request) = vd::intent(&rewritten)
            && matches!(
                request,
                Intent::Click { .. } | Intent::Result(_) | Intent::Open(_)
            )
        {
            let mut fallback = "no_target";
            if let Some(VisualAnswer::Action(a)) =
                self.visual(&rewritten, &request, obs, rev, &mut fallback)?
                && let Some(id) = element_id_of(&a.what)
            {
                chosen_id = Some(id);
                self.metrics.inc("decisions_hit", 1);
            }
        }
        if let Some(id) = chosen_id
            && self.same_request(&fg, rev)?
        {
            return Ok(Some(Action::new(
                Do::HighlightPlace(Place::Element(id)),
                "Veja o destaque na tela.",
            )));
        }
        Ok(None)
    }

    fn playback_check(&mut self, obs: &Observation, rev: u64) -> Res<Option<bool>> {
        if !self.sleep_shortcut(ms(250), rev)? || !self.decider_available() {
            return Ok(None);
        }
        let fresh = self.observe(false, true)?;
        if hwnd(fresh.fg.as_ref()) != hwnd(obs.fg.as_ref()) {
            return Ok(None);
        }
        let mut fallback = "no_target";
        let intent = Intent::Check(vd::PLAYING);
        match self.visual("", &intent, &fresh, rev, &mut fallback)? {
            Some(VisualAnswer::Check(yes)) => Ok(Some(yes)),
            _ => Ok(None),
        }
    }

    /// Navegação simples pelo Decider: pergunta primeiro, lê a tela, depois recolhe a resposta.
    fn decision(
        &mut self,
        task: &str,
        rev: u64,
        fallback: &mut &'static str,
    ) -> Res<Option<(Action, Observation)>> {
        let Some(fg) = self.screen.foreground().filter(|w| browser(&w.app)) else {
            return Ok(None);
        };
        let started = self.clock.now();
        let pending = self.decider.as_deref_mut().and_then(|d| d.submit(task));
        let Some(mut pending) = pending else {
            return Ok(None);
        };
        let timeout = ms(self.config.decisions_timeout_ms.max(0) as u64);
        let end = started.saturating_add(timeout);
        self.activity("Identificando o comando…", Icon::Globo, Phase::Pensando);
        let stage_start = self.clock.now();
        let obs = self.observe(false, true)?;
        let answer = loop {
            self.controle.check()?;
            if self.controle.needs_reobserve()
                || self.controle.paused()
                || self.controle.revision() != rev
            {
                drop(pending);
                self.record("decisions", stage_start);
                *fallback = "changed";
                return Ok(None);
            }
            if let Some(res) = pending() {
                break Some(res);
            }
            let now = self.clock.now();
            if now >= end {
                break None;
            }
            self.sleep(end.saturating_sub(now).min(ms(15)))?;
        };
        self.record("decisions", stage_start);
        let Some(choice) = answer else {
            drop(pending);
            self.metrics.inc("decisions_expired", 1);
            *fallback = "timeout";
            return Ok(None);
        };
        let same_obs = obs
            .fg
            .as_ref()
            .is_some_and(|w| w.hwnd == fg.hwnd && w.title == fg.title);
        if self.clock.now() > end || !same_obs || !self.same_request(&fg, rev)? {
            self.metrics.inc("decisions_expired", 1);
            *fallback = if same_obs { "timeout" } else { "changed" };
            return Ok(None);
        }
        match choice {
            Some(action) => Ok(Some((action, obs))),
            None => {
                *fallback = "uncertain";
                Ok(None)
            }
        }
    }

    /// Executa um único passo de atalho com conferência de pausa, correção e foco do campo.
    fn execute_shortcut_step(
        &mut self,
        step: &Action,
        obs: &mut Observation,
        rev: u64,
        via_api: bool,
        prefix_done: &str,
    ) -> Res<StepFlow> {
        self.controle.check()?;
        self.wait_if_paused()?;
        if self.controle.revision() != rev {
            return Ok(StepFlow::Stop(ShortcutOutcome::Fallback(FallbackInfo {
                reason: "changed",
                prefix_done: prefix_done.to_owned(),
                recent_controls: None,
            })));
        }
        if self.controle.needs_reobserve() {
            return Ok(StepFlow::Stop(if self.task.actions_used == 0 {
                ShortcutOutcome::Fallback(FallbackInfo::plain("changed"))
            } else {
                ShortcutOutcome::Solved(
                    DoneKind::Limit,
                    "Interrompi a sequência após a mudança.".into(),
                )
            }));
        }
        if matches!(step.what, Do::Type { .. }) {
            let end = self.clock.now().saturating_add(ms(180));
            while !self.field_focused(obs) {
                self.controle.check()?;
                if self.controle.paused() {
                    self.wait_if_paused()?;
                }
                if self.controle.revision() != rev {
                    return Ok(StepFlow::Stop(ShortcutOutcome::Fallback(FallbackInfo {
                        reason: "changed",
                        prefix_done: prefix_done.to_owned(),
                        recent_controls: None,
                    })));
                }
                if self.controle.needs_reobserve() {
                    return Ok(StepFlow::Stop(ShortcutOutcome::Solved(
                        DoneKind::Limit,
                        "Interrompi a sequência após a mudança.".into(),
                    )));
                }
                let now = self.clock.now();
                if now >= end {
                    return Ok(StepFlow::Stop(ShortcutOutcome::Solved(
                        DoneKind::Limit,
                        "Não consegui confirmar o campo de busca. Parei antes de digitar.".into(),
                    )));
                }
                self.sleep(end.saturating_sub(now).min(ms(15)))?;
            }
        }
        match self.run_step(step, obs, None, true)? {
            StepResult::Done(k, msg) => Ok(StepFlow::Stop(ShortcutOutcome::Solved(k, msg))),
            StepResult::Limit(msg) => Ok(StepFlow::Stop(ShortcutOutcome::Solved(
                DoneKind::Limit,
                msg,
            ))),
            StepResult::Reobserve(note) => {
                if self.controle.revision() != rev {
                    return Ok(StepFlow::Stop(ShortcutOutcome::Fallback(FallbackInfo {
                        reason: "changed",
                        prefix_done: prefix_done.to_owned(),
                        recent_controls: None,
                    })));
                }
                if self.task.actions_used > 0
                    || has_element_id(&step.what)
                    || via_api
                    || matches!(step.what, Do::SwitchTab(_))
                {
                    let msg = if note.is_empty() {
                        "O alvo mudou. Interrompi a ação.".into()
                    } else {
                        note
                    };
                    Ok(StepFlow::Stop(ShortcutOutcome::Solved(
                        DoneKind::Limit,
                        msg,
                    )))
                } else {
                    Ok(StepFlow::Stop(ShortcutOutcome::Fallback(
                        FallbackInfo::plain("changed"),
                    )))
                }
            }
            StepResult::Ok(_) => {
                let reason = if step.reason.is_empty() {
                    plano::describe(step)
                } else {
                    step.reason.clone()
                };
                Ok(StepFlow::Continue(reason))
            }
        }
    }

    fn finish_solved(&self, reason: String, rev: u64, prefix_done: &str) -> Res<ShortcutOutcome> {
        self.controle.check()?;
        if self.controle.revision() != rev {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo {
                reason: "changed",
                prefix_done: prefix_done.to_owned(),
                recent_controls: None,
            }));
        }
        Ok(ShortcutOutcome::Solved(
            DoneKind::Done,
            if reason.is_empty() {
                "Pronto.".into()
            } else {
                reason
            },
        ))
    }

    /// Caminho 1: sequência local (ou ação única vinda de `_decision`).
    fn run_local_sequence(
        &mut self,
        steps: Vec<Action>,
        obs: Option<Observation>,
        max_actions: usize,
        rev: u64,
        via_api: bool,
    ) -> Res<ShortcutOutcome> {
        if steps.is_empty() || steps.len() > max_actions {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let mut obs = match obs {
            Some(o) => o,
            None => self.observe(false, is_point_action(&steps[0].what))?,
        };
        let multi_step = steps.len() > 1;
        if !hotkey_allowed_for(&steps[0], obs.fg.as_ref(), multi_step) {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        self.task.continuing_search = multi_step;
        let mut last_reason = String::new();

        for i in 0..steps.len() {
            let step = &steps[i];
            match self.execute_shortcut_step(step, &mut obs, rev, via_api, "")? {
                StepFlow::Continue(r) => last_reason = r,
                StepFlow::Stop(outcome) => return Ok(outcome),
            }
            if i + 1 < steps.len() {
                let next = &steps[i + 1];
                if is_nav_action(&step.what) {
                    if let Do::FocusWindow(win_id) = step.what {
                        let end = self
                            .task
                            .deadline
                            .min(self.clock.now().saturating_add(ms(350)));
                        while self.clock.now() < end {
                            self.controle.check()?;
                            if self.controle.revision() != rev {
                                return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain(
                                    "changed",
                                )));
                            }
                            if self.controle.needs_reobserve() {
                                break;
                            }
                            if self.screen.foreground().is_some_and(|w| w.id == win_id) {
                                break;
                            }
                            if !self.sleep_shortcut(ms(25), rev)? {
                                break;
                            }
                        }
                    } else if matches!(step.what, Do::OpenApp(_)) {
                        let _ = self.sleep_shortcut(ms(250), rev)?;
                    }
                    if self.controle.revision() != rev {
                        return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("changed")));
                    }
                    if self.controle.needs_reobserve() {
                        return Ok(ShortcutOutcome::Solved(
                            DoneKind::Limit,
                            "Interrompi a sequência após a mudança.".into(),
                        ));
                    }
                    obs = self.observe(false, is_point_action(&next.what))?;
                    if !hotkey_allowed_for(next, obs.fg.as_ref(), true) {
                        return Ok(ShortcutOutcome::Solved(
                            DoneKind::Limit,
                            "Abri a janela, mas ela não aceita esse atalho de abas.".into(),
                        ));
                    }
                } else if matches!(step.what, Do::Hotkey(_))
                    && matches!(next.what, Do::Hotkey(_))
                    && !self.sleep_shortcut(ms(25), rev)?
                {
                    return Ok(if self.controle.revision() != rev {
                        ShortcutOutcome::Fallback(FallbackInfo::plain("changed"))
                    } else {
                        ShortcutOutcome::Solved(
                            DoneKind::Limit,
                            "Interrompi a sequência após a mudança.".into(),
                        )
                    });
                }
            }
        }
        self.metrics.inc(
            if via_api {
                "decisions_hit"
            } else {
                "local_hit"
            },
            1,
        );
        self.finish_solved(last_reason, rev, "")
    }

    /// Caminho 2: pesquisa no navegador que continua tentando clicar no resultado.
    fn run_search_prefix(
        &mut self,
        task: &str,
        prefix: &str,
        max_actions: usize,
        rev: u64,
    ) -> Res<ShortcutOutcome> {
        let Some(steps) = self.resolve_local(prefix) else {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        };
        if steps.is_empty() || steps.len() > max_actions {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let step = &steps[0];
        let Do::OpenUrl(ref url) = step.what else {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        };
        let mut obs = self.observe(false, false)?;
        self.task.continuing_search = true;
        let prefix_done = match self.execute_shortcut_step(step, &mut obs, rev, false, "")? {
            StepFlow::Continue(r) => r,
            StepFlow::Stop(outcome) => return Ok(outcome),
        };
        self.metrics.inc("local_hit", 1);

        let fallback_with_prefix = |reason: &'static str| {
            ShortcutOutcome::Fallback(FallbackInfo {
                reason,
                prefix_done: prefix_done.clone(),
                recent_controls: None,
            })
        };

        if self.controle.revision() != rev {
            return Ok(fallback_with_prefix("changed"));
        }
        let continuation = if self.visual_enabled() {
            vd::followup(task, prefix)
        } else {
            None
        };
        let (Some(continuation), true) = (continuation, self.decider_available()) else {
            return Ok(fallback_with_prefix("complex"));
        };
        if !self.sleep_shortcut(ms(120), rev)? {
            return Ok(if self.controle.revision() != rev {
                fallback_with_prefix("changed")
            } else {
                ShortcutOutcome::Solved(
                    DoneKind::Limit,
                    "Interrompi a sequência após a mudança.".into(),
                )
            });
        }
        let end = self
            .task
            .deadline
            .min(self.clock.now().saturating_add(ms(2500)));
        while self.clock.now() < end {
            self.controle.check()?;
            if self.controle.revision() != rev {
                return Ok(fallback_with_prefix("changed"));
            }
            if self.controle.needs_reobserve() {
                break;
            }
            if self
                .screen
                .foreground()
                .is_some_and(|w| vd::search_loaded(url, &w.title))
            {
                break;
            }
            if !self.sleep_shortcut(ms(80), rev)? {
                break;
            }
        }
        if self.controle.revision() != rev {
            return Ok(fallback_with_prefix("changed"));
        }
        let mut obs = self.observe(false, true)?;
        let loaded = obs
            .fg
            .as_ref()
            .is_some_and(|w| browser(&w.app) && vd::search_loaded(url, &w.title));
        if !loaded {
            return Ok(fallback_with_prefix("loading"));
        }
        let Some(visual_intent) = vd::intent(&continuation) else {
            return Ok(fallback_with_prefix("complex"));
        };
        if vd::controls(&obs.elements, &visual_intent).is_empty() {
            if self.sleep_shortcut(ms(350), rev)? && !self.controle.needs_reobserve() {
                obs = self.observe(false, true)?;
            } else if self.controle.revision() != rev {
                return Ok(fallback_with_prefix("changed"));
            }
        }
        let mut fallback = "no_target";
        let choice = match self.visual(&continuation, &visual_intent, &obs, rev, &mut fallback)? {
            Some(VisualAnswer::Action(a)) => a,
            _ => return Ok(fallback_with_prefix(fallback)),
        };
        let last_reason =
            match self.execute_shortcut_step(&choice, &mut obs, rev, true, &prefix_done)? {
                StepFlow::Continue(r) => r,
                StepFlow::Stop(outcome) => return Ok(outcome),
            };
        self.finish_visual_click(
            task,
            &visual_intent,
            &choice,
            &obs,
            last_reason,
            rev,
            &prefix_done,
        )
    }

    /// Caminho 3: dois cliques expressos começando em um menu.
    fn run_menu_pair(&mut self, first: &str, second: &str, rev: u64) -> Res<ShortcutOutcome> {
        if self.resolve_local(first).is_some() {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let mut fallback = "complex";
        let visual1 = vd::intent(first);
        let decider_ok = self.decider_available();
        if visual1.is_some() && !decider_ok {
            fallback = "unavailable";
        }
        let request = self
            .config
            .enable_uia
            .then(|| atalhos::target(first))
            .flatten();
        let mut obs = None;
        let mut first_step = None;
        let mut via_api = false;

        if let Some(ref req) = request
            && !matches!(req, TargetRequest::Tab { .. })
        {
            self.activity("Localizando o controle…", Icon::Olho, Phase::Pensando);
            let start = self.clock.now();
            let o = self.observe(false, true)?;
            self.record("vision", start);
            if let Some(mut steps) = atalhos::control_steps(req, &o.elements)
                && steps.len() == 1
            {
                first_step = Some(steps.remove(0));
            }
            obs = Some(o);
        }
        if first_step.is_none()
            && decider_ok
            && let Some(ref intent1) = visual1
        {
            let o = match obs {
                Some(o) => o,
                None => {
                    let start = self.clock.now();
                    let o = self.observe(false, true)?;
                    self.record("vision", start);
                    o
                }
            };
            if let Some(VisualAnswer::Action(a)) =
                self.visual(first, intent1, &o, rev, &mut fallback)?
            {
                first_step = Some(a);
                via_api = true;
            }
            obs = Some(o);
        }
        let Some(step1) = first_step else {
            let recent_controls = obs
                .filter(|o| !o.elements.is_empty())
                .map(|o| RecentControls {
                    at: self.clock.now(),
                    revision: rev,
                    obs: Box::new(o),
                });
            return Ok(ShortcutOutcome::Fallback(FallbackInfo {
                reason: fallback,
                prefix_done: String::new(),
                recent_controls,
            }));
        };
        let Some(mut obs1) = obs else {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain(fallback)));
        };

        self.task.continuing_search = true;
        match self.execute_shortcut_step(&step1, &mut obs1, rev, via_api, "")? {
            StepFlow::Continue(_) => {}
            StepFlow::Stop(outcome) => return Ok(outcome),
        }
        self.metrics.inc(
            if via_api {
                "decisions_hit"
            } else {
                "local_hit"
            },
            1,
        );

        if !self.sleep_shortcut(ms(120), rev)? {
            return Ok(if self.controle.revision() != rev {
                ShortcutOutcome::Fallback(FallbackInfo::plain("changed"))
            } else {
                ShortcutOutcome::Solved(
                    DoneKind::Limit,
                    "Interrompi a sequência após a mudança.".into(),
                )
            });
        }
        let mut obs2 = self.observe(false, true)?;
        if self.controle.revision() != rev {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("changed")));
        }
        if obs2.fg.is_none()
            || obs1.fg.is_none()
            || hwnd(obs2.fg.as_ref()) != hwnd(obs1.fg.as_ref())
            || self.controle.needs_reobserve()
            || obs2.img == obs1.img
        {
            return Ok(ShortcutOutcome::Solved(
                DoneKind::Limit,
                "Cliquei no menu, mas não confirmei a mudança. Parei antes do segundo clique."
                    .into(),
            ));
        }
        let intent2 = vd::intent(second);
        let exact = intent2.as_ref().and_then(|i| match i {
            Intent::Click { label, kind } => atalhos::control_steps(
                &TargetRequest::Click {
                    label: label.clone(),
                    kind: *kind,
                },
                &obs2.elements,
            ),
            _ => None,
        });
        let (step2, via_api2) = if let Some(mut v) = exact
            && !v.is_empty()
        {
            (Some(v.remove(0)), false)
        } else if let Some(ref i2) = intent2 {
            let mut fb2 = "no_target";
            let chosen = match self.visual(second, i2, &obs2, rev, &mut fb2)? {
                Some(VisualAnswer::Action(a)) => Some(a),
                _ => None,
            };
            (chosen, true)
        } else {
            (None, false)
        };
        if self.controle.revision() != rev {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("changed")));
        }
        let Some(step2) = step2 else {
            return Ok(ShortcutOutcome::Solved(
                DoneKind::Limit,
                "Abri o menu, mas não identifiquei a opção com segurança.".into(),
            ));
        };
        let last_reason = match self.execute_shortcut_step(&step2, &mut obs2, rev, via_api2, "")? {
            StepFlow::Continue(r) => r,
            StepFlow::Stop(outcome) => return Ok(outcome),
        };
        self.metrics.inc(
            if via_api2 {
                "decisions_hit"
            } else {
                "local_hit"
            },
            1,
        );
        if via_api2 && matches!(step2.what, Do::Click(_)) {
            self.metrics.inc("visual_clicks", 1);
        }
        self.finish_solved(last_reason, rev, "")
    }

    /// Caminho 4: escolha de destino ou clique visual pelo Decider.
    fn run_decider_choice(
        &mut self,
        task: &str,
        intent: &Intent,
        tabs: Option<Vec<TabInfo>>,
        mut obs: Option<Observation>,
        max_actions: usize,
        rev: u64,
    ) -> Res<ShortcutOutcome> {
        let mut fallback = "complex";
        let mut choice: Option<Action> = None;

        if matches!(intent, Intent::Tab(_)) {
            choice = self.destination(task, intent, tabs, rev, &mut fallback)?;
        } else {
            let o = match obs.take() {
                Some(o) => o,
                None => {
                    let start = self.clock.now();
                    let o = self.observe(false, true)?;
                    self.record("vision", start);
                    o
                }
            };
            if let Intent::Open(label) = intent {
                let visible = o.elements.iter().any(|e| {
                    matches!(e.role.as_str(), "Button" | "Hyperlink" | "MenuItem")
                        && texto::key_atalhos(&e.name).contains(label.as_str())
                });
                if !visible {
                    choice = self.destination(task, intent, tabs, rev, &mut fallback)?;
                }
            }
            if choice.is_none() && !matches!(fallback, "timeout" | "changed" | "unavailable") {
                match self.visual(task, intent, &o, rev, &mut fallback)? {
                    Some(VisualAnswer::Check(yes)) => {
                        self.controle.check()?;
                        if self.controle.revision() != rev {
                            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("changed")));
                        }
                        self.metrics.inc("decisions_hit", 1);
                        let msg = if matches!(intent, Intent::Check(q) if *q == vd::PLAYING) {
                            if yes {
                                "O vídeo está tocando."
                            } else {
                                "O vídeo não está tocando."
                            }
                        } else if yes {
                            "A página carregou."
                        } else {
                            "A página ainda não carregou."
                        };
                        return Ok(ShortcutOutcome::Solved(DoneKind::Done, msg.into()));
                    }
                    Some(VisualAnswer::Action(a)) => choice = Some(a),
                    None => {}
                }
            }
            obs = Some(o);
        }

        let Some(step) = choice else {
            let recent_controls = obs
                .filter(|o| !o.elements.is_empty())
                .map(|o| RecentControls {
                    at: self.clock.now(),
                    revision: rev,
                    obs: Box::new(o),
                });
            return Ok(ShortcutOutcome::Fallback(FallbackInfo {
                reason: fallback,
                prefix_done: String::new(),
                recent_controls,
            }));
        };
        if 1 > max_actions {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let mut obs = match obs {
            Some(o) => o,
            None => self.observe(false, is_point_action(&step.what))?,
        };
        if !hotkey_allowed_for(&step, obs.fg.as_ref(), false) {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let last_reason = match self.execute_shortcut_step(&step, &mut obs, rev, true, "")? {
            StepFlow::Continue(r) => r,
            StepFlow::Stop(outcome) => return Ok(outcome),
        };
        self.finish_visual_click(task, intent, &step, &obs, last_reason, rev, "")
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_visual_click(
        &mut self,
        task: &str,
        intent: &Intent,
        step: &Action,
        obs: &Observation,
        last_reason: String,
        rev: u64,
        prefix_done: &str,
    ) -> Res<ShortcutOutcome> {
        self.metrics.inc("decisions_hit", 1);
        if matches!(step.what, Do::Click(_)) {
            self.metrics.inc("visual_clicks", 1);
            let wants_playback = matches!(intent, Intent::Result(label) if {
                label.contains("video")
                    || texto::key_atalhos(task).contains("youtube")
                    || label.starts_with("toca")
                    || label.starts_with("toque")
                    || label.starts_with("reprodu")
                    || label.starts_with("da play")
                    || label.starts_with("de play")
            });
            if wants_playback {
                let playing = self.playback_check(obs, rev)?;
                if self.controle.revision() != rev {
                    return Ok(ShortcutOutcome::Fallback(FallbackInfo {
                        reason: "changed",
                        prefix_done: prefix_done.to_owned(),
                        recent_controls: None,
                    }));
                }
                let msg = if playing == Some(true) {
                    "O vídeo está tocando."
                } else {
                    "Cliquei no resultado, mas não consegui confirmar a reprodução."
                };
                return Ok(ShortcutOutcome::Solved(DoneKind::Done, msg.into()));
            }
        }
        self.finish_solved(last_reason, rev, prefix_done)
    }

    /// Tenta resolver `task` sem abrir conversa com a IA.
    pub(super) fn try_shortcut(&mut self, task: &str) -> Res<ShortcutOutcome> {
        if !self.config.enable_local_shortcuts {
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
        }
        let rev = self.controle.revision();
        if self.controle.needs_reobserve() {
            // Uma correção que chegou antes de começar ainda está na fila.
            return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("changed")));
        }
        if atalhos::asks_active_title(task)
            && let Some(fg) = self.screen.foreground()
            && !fg.title.is_empty()
        {
            self.metrics.inc("local_hit", 1);
            return self.finish_solved(fg.title, rev, "");
        }

        let max_actions = max_limit(self.config.max_actions);
        if max_actions > 1
            && let Some(prefix) = atalhos::search_prefix(task)
        {
            return self.run_search_prefix(task, &prefix, max_actions, rev);
        }

        let max_batch = usize::try_from(self.config.max_batch_steps).unwrap_or(0);
        if self.visual_enabled()
            && self.config.enable_batch_steps
            && max_actions.min(max_batch) >= 2
            && let Some((first, second)) = vd::menu_pair(task)
        {
            return self.run_menu_pair(&first, &second, rev);
        }

        if let Some(steps) = self.resolve_local(task) {
            return self.run_local_sequence(steps, None, max_actions, rev, false);
        }

        let mut fallback = "complex";
        let mut visual = if self.visual_enabled() {
            vd::intent(task)
        } else {
            None
        };
        if visual.is_some() && !self.decider_available() {
            fallback = "unavailable";
            visual = None;
        }

        let request = self
            .config
            .enable_uia
            .then(|| atalhos::target(task))
            .flatten();
        let mut tabs = None;
        let mut obs = None;

        if let Some(TargetRequest::Tab { ref title }) = request {
            let start = self.clock.now();
            let listed = self.screen.tabs(true);
            self.record("tabs", start);
            if let Some(step) = atalhos::tab_step(title, &listed) {
                return self.run_local_sequence(vec![step], None, max_actions, rev, false);
            }
            tabs = Some(listed);
        } else if let Some(ref req) = request {
            self.activity("Localizando o controle…", Icon::Olho, Phase::Pensando);
            let start = self.clock.now();
            let o = self.observe(false, true)?;
            self.record("vision", start);
            if let Some(steps) = atalhos::control_steps(req, &o.elements) {
                if matches!(req, TargetRequest::Search { .. }) {
                    if !self.config.enable_batch_steps || steps.len() > max_batch {
                        return Ok(ShortcutOutcome::Fallback(FallbackInfo::plain("complex")));
                    }
                    self.task.search_field = element_id_of(&steps[0].what)
                        .and_then(|id| o.elements.iter().find(|e| e.element_id == id).cloned());
                }
                return self.run_local_sequence(steps, Some(o), max_actions, rev, false);
            }
            obs = Some(o);
        }

        if let Some(ref intent) = visual {
            return self.run_decider_choice(task, intent, tabs, obs, max_actions, rev);
        }

        if request.is_none()
            && self.config.enable_decisions
            && let Some((action, d_obs)) = self.decision(task, rev, &mut fallback)?
        {
            return self.run_local_sequence(vec![action], Some(d_obs), max_actions, rev, true);
        }

        let recent_controls = obs
            .filter(|o| !o.elements.is_empty())
            .map(|o| RecentControls {
                at: self.clock.now(),
                revision: rev,
                obs: Box::new(o),
            });
        Ok(ShortcutOutcome::Fallback(FallbackInfo {
            reason: fallback,
            prefix_done: String::new(),
            recent_controls,
        }))
    }
}
