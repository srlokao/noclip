//! O motor, um passo por vez. Não chama o Windows nem cria thread: enxerga por `Screen`, age por
//! `Hands` e espera por `Clock`. O que a pessoa faz no meio chega por `Controle`.

use crate::{
    agente::Agentes,
    cancelamento::Cancelamento,
    config::Config,
    contrato::*,
    controle::{Controle, Input},
    descrever, elementos,
    medidas::Medidas,
    plano,
    politica::{self, Pergunta},
    quadro,
};

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    time::Duration,
};

mod agir;
mod atalho;
mod julgar;
mod laco;
mod mostrar;
mod observar;
mod passar;
use julgar::Context;
pub use julgar::Endereco;
pub use laco::{Patience, continues, endless, refers_back};
type Res<T> = Result<T, DiagError>;
type XY = (i32, i32);
type Key = (
    String,
    String,
    [u8; 256],
    std::mem::Discriminant<Do>,
    String,
);
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn hwnd(w: Option<&WindowInfo>) -> Option<isize> {
    w.map(|w| w.hwnd).filter(|h| *h != 0)
}

fn valid(r: &Rect) -> bool {
    r.right > r.left && r.bottom > r.top
}

/// O que foi visto num instante. Sem `Debug`: tem a tela e os títulos da pessoa.
pub struct Observation {
    pub fg: Option<WindowInfo>,
    pub region: Rect,
    pub img: Frame,
    pub elements: Vec<UIElement>,
    pub popups: Vec<isize>,
    pub windows: Vec<WindowInfo>,
    pub tabs: Vec<TabInfo>,
    pub windows_text: String,
    pub tabs_text: String,
    pub active_text: String,
    pub elements_text: String,
    pub image_block: Option<Picture>,
    pub revision: u64,
}

/// O texto de `Ok` e `Reobserve` é um recado para a IA; o dos outros, a resposta à pessoa.
pub enum StepResult {
    /// Pode seguir com o próximo passo do lote.
    Ok(String),
    /// Larga o lote e olha a tela de novo.
    Reobserve(String),
    Done(DoneKind, String),
    Limit(String),
}

fn again(text: impl Into<String>) -> StepResult {
    StepResult::Reobserve(text.into())
}

/// Tudo que nasce e morre com um pedido.
#[derive(Default)]
pub struct Tarefa {
    pub id: u64,
    pub pedido: String,
    pub confirm_all: bool,
    pub history: Vec<String>,
    pub actions_used: usize,
    pub consecutive_blocks: usize,
    pub consecutive_failures: usize,
    pub deadline: Duration,
    pub started: Duration,
    /// O que o turno conseguiu: `""` nada, `"waited"` só esperou, `"again"` repetiu com efeito,
    /// `"moved"` avançou.
    pub outcome: &'static str,
    /// O turno anterior só esperou: a próxima espera vigia a tela.
    pub waiting: bool,
    pub search_field: Option<UIElement>,
    pub continuing_search: bool,
    recent_controls: Option<atalho::RecentControls>,
    first: bool,
    /// Digitado e ainda não enviado: a política compara com o que a pessoa ditou.
    typed: String,
    addr: Endereco,
    /// Janelas em que a IA já foi avisada de que nenhum campo estava com o foco.
    sem_foco: HashSet<isize>,
    repeat_counts: HashMap<Key, usize>,
    seen: HashSet<Key>,
}

/// Executa um passo de cada vez: olhar, julgar, perguntar se preciso, agir e conferir.
pub struct Motor<'a> {
    pub screen: &'a mut dyn Screen,
    pub hands: &'a mut dyn Hands,
    pub clock: &'a dyn Clock,
    /// `None` com as decisões desligadas.
    pub decider: Option<&'a mut dyn Decider>,
    /// `None` onde não há agentes de programação.
    pub agentes: Option<&'a mut dyn Agentes>,
    pub controle: Controle,
    pub cancel: Cancelamento,
    pub config: &'a Config,
    pub metrics: &'a Medidas,
    pub emit: &'a mut dyn FnMut(Event),
    pub task: Tarefa,
}

impl Motor<'_> {
    fn activity(&mut self, text: &str, icon: Icon, phase: Phase) {
        (self.emit)(Event::Activity {
            task: self.task.id,
            text: text.into(),
            icon: Some(icon),
            phase,
        })
    }

    fn record(&self, name: &'static str, start: Duration) {
        self.metrics
            .record(name, (self.clock.now() - start).as_secs_f64() * 1000.)
    }

    fn sleep(&self, d: Duration) -> Res<()> {
        self.controle.check()?;
        if !self.clock.sleep(d, &self.cancel) {
            return Err(self.cancel_error());
        }
        self.controle.check()
    }

    fn cancel_error(&self) -> DiagError {
        DiagError::new(
            "NOCLIP-E01",
            "cancel",
            self.controle
                .reason()
                .unwrap_or_else(|| "Cancelado pelo usuário.".into()),
        )
    }

    pub fn wait_if_paused(&mut self) -> Res<bool> {
        let mut paused = false;
        while self.controle.paused() {
            self.controle.check()?;
            paused = true;
            if let Some(kind) = self.controle.aviso() {
                self.activity(
                    if kind == Input::Mouse {
                        "Você assumiu. Volto quando parar"
                    } else {
                        "Você assumiu. Pausado."
                    },
                    Icon::Mao,
                    Phase::Pausado,
                )
            }
            let start = self.clock.now();
            if self
                .hands
                .idle_for()
                .is_some_and(|d| d >= ms(self.config.auto_resume_ms as u64))
                && self.controle.auto_resume()
            {
                self.activity("Retomando…", Icon::Olho, Phase::Pensando);
                break;
            }
            self.sleep(ms(40))?;
            self.task.deadline = self.task.deadline.saturating_add(self.clock.now() - start);
        }
        if paused {
            self.task.outcome = "moved"
        }
        self.controle.check()?;
        if paused || self.controle.needs_reobserve() {
            // A vigia avisa uma vez só: sem religar, a próxima vez que a pessoa assumir passa batida.
            self.hands.arm(true)
        }
        Ok(paused)
    }

    fn sleep_checked(&self, d: Duration, rev: u64) -> Res<()> {
        let end = self.clock.now() + d;
        loop {
            self.controle.guard(rev)?;
            let left = end.saturating_sub(self.clock.now());
            if left.is_zero() {
                return Ok(());
            }
            self.sleep(left.min(ms(40)))?
        }
    }

    fn left_sensitive(&mut self) -> bool {
        let f = self.screen.focused(None);
        if !f.available || f.is_password {
            return false;
        }
        let Some(w) = self.screen.foreground() else {
            return true;
        };
        let a = Action::new(
            Do::Type {
                text: "x".into(),
                clear: false,
                submit: false,
            },
            "",
        );
        politica::decide(&Pergunta {
            app: &w.app,
            title: &w.title,
            focused_role: &f.role,
            focused_name: &f.name,
            task: &self.task.pedido,
            ..Pergunta::nova(&a)
        })
        .level
            != Level::User
    }

    fn dialog(&mut self, decision: Decision) -> Res<bool> {
        let hand = decision.level == Level::User;
        let text = if decision.question.is_empty() {
            if hand {
                "Digite sua senha. Eu continuo depois."
            } else {
                "Aguardando sua confirmação…"
            }
            .into()
        } else {
            decision.question.clone()
        };
        self.activity(&text, decision.icon, Phase::Esperando);
        self.controle.arm(false);
        self.hands.arm(false);
        let start = self.clock.now();
        let task = self.task.id;
        let id = self.controle.card();
        (self.emit)(if hand {
            Event::Handoff { task, id, text }
        } else {
            Event::Confirm { task, id, decision }
        });
        let result = (|| {
            let end = start + Duration::from_secs(if hand { 300 } else { 120 });
            let mut next = start + ms(300);
            loop {
                self.controle.check()?;
                let now = self.clock.now();
                if now >= end {
                    return Ok(false);
                }
                if let Some(ok) = self.controle.response(id) {
                    return Ok(ok);
                }
                if hand && now >= next {
                    if self.left_sensitive() {
                        return Ok(true);
                    }
                    next += ms(300)
                }
                self.sleep(ms(20).min(end - now))?
            }
        })();
        self.controle.dismiss();
        (self.emit)(Event::Dismiss { id });
        self.task.deadline = self.task.deadline.saturating_add(self.clock.now() - start);
        self.controle.check()?;
        self.controle.arm(true);
        self.hands.arm(true);
        result
    }

    fn note_result(&mut self, key: Key, changed: bool) {
        if !changed {
            *self.task.repeat_counts.entry(key).or_default() += 1;
            return;
        }
        self.task.repeat_counts.clear();
        if self.task.seen.insert(key) {
            self.task.outcome = "moved"
        } else if self.task.outcome != "moved" {
            self.task.outcome = "again"
        }
    }

    /// O alvo não existe mais: conta como falha.
    fn lost(&mut self, what: &str) {
        self.task.consecutive_failures += 1;
        self.task.history.push(what.into())
    }

    /// Um passo inteiro. O cancelamento sobe como erro `NOCLIP-E01`; a pessoa assumir vira
    /// `Reobserve`, depois que ela devolve o controle. `subbox` é o pedaço ampliado, se a IA
    /// respondeu olhando um zoom.
    pub fn run_step(
        &mut self,
        a: &Action,
        o: &mut Observation,
        subbox: Option<Rect>,
        is_shortcut: bool,
    ) -> Res<StepResult> {
        let result = self.step(a, o, subbox, is_shortcut);
        self.controle.check()?;
        if let Err(e) = &result
            && e.code == "NOCLIP-E01"
        {
            return result;
        }
        if self.controle.paused()
            || self.controle.needs_reobserve()
            || o.revision != self.controle.revision()
        {
            self.wait_if_paused()?;
            self.task
                .history
                .push("pedido interrompido; reobservando".into());
            return Ok(again(""));
        }
        result
    }

    fn step(
        &mut self,
        a: &Action,
        o: &mut Observation,
        subbox: Option<Rect>,
        short: bool,
    ) -> Res<StepResult> {
        self.controle.guard(o.revision)?;
        let mut ctx = Context::default();
        let kb = matches!(a.what, Do::Type { .. } | Do::Key(_) | Do::Hotkey(_));
        if let Some(place) = match a.what {
            Do::Click(p) | Do::DoubleClick(p) | Do::RightClick(p) | Do::Hover(p) => Some(p),
            Do::Scroll { at, .. } | Do::Drag { from: at, .. } => Some(Place::Point(at)),
            _ => None,
        } {
            let Some((at, el)) = self.resolve_point(o, place, subbox) else {
                self.lost("o elemento pedido não foi encontrado");
                return Ok(again("O elemento pedido sumiu da tela. Escolha outro."));
            };
            let px = (at.0 - o.region.left, at.1 - o.region.top);
            if !short || el.is_some() {
                let fresh = self.grab(o.region)?;
                let moved = !same(&o.img, &fresh, px);
                o.img = fresh;
                if moved && !self.restless(o, px)? {
                    self.task
                        .history
                        .push("a área do alvo mudou antes da ação; reobservando".into());
                    return Ok(again("A tela mudou perto do alvo. Confira a nova imagem."));
                }
            }
            let p = self.inspect_point_context(o, at, el.as_ref());
            if short
                && let Place::Element(id) = place
                && !p.matches(o, id, el.as_ref())
            {
                return Ok(again("O controle mudou ou ficou coberto."));
            }
            ctx.points.push(p);
            if let Do::Drag { to, .. } = a.what {
                let dest = coords(o, to, subbox);
                ctx.points.push(self.inspect_point_context(o, dest, None))
            }
        } else if kb {
            ctx.win = self.screen.foreground();
            if hwnd(ctx.win.as_ref()) != hwnd(o.fg.as_ref()) {
                self.task
                    .history
                    .push("a janela em foco mudou antes da ação de teclado; reobservando".into());
                return Ok(again(
                    "A janela em foco mudou. Confira a nova tela antes de digitar.",
                ));
            }
            let janela = hwnd(ctx.win.as_ref());
            let mut focus = self.screen.focused(janela);
            // A tela tem campo de texto, mas o foco não está nele. Uma vez por janela: há programa
            // que aceita texto sem contar ao Windows.
            let sem_campo = |f: &FocusInfo| f.available && !f.is_editable && !f.is_password;
            if matches!(a.what, Do::Type { .. })
                && sem_campo(&focus)
                && janela.is_some_and(|h| !self.task.sem_foco.contains(&h))
                && o.elements
                    .iter()
                    .any(|e| elementos::is_editable_role(&e.role))
            {
                // O passo anterior pode ter acabado de abrir o campo.
                self.sleep(ms(120))?;
                focus = self.screen.focused(janela);
                if sem_campo(&focus) {
                    self.task.sem_foco.extend(janela);
                    self.task
                        .history
                        .push("não digitou: nenhum campo estava com o foco".into());
                    return Ok(again(
                        "Nada foi digitado: nenhum campo está com o foco. Clique no campo antes de digitar.",
                    ));
                }
            }
            ctx.focus = Some(focus);
        } else {
            match &a.what {
                Do::OpenApp(name) => ctx.canonical = self.screen.find_app(name),
                Do::FocusWindow(id) => {
                    ctx.win = self.screen.window(*id);
                    if ctx.win.is_none() {
                        self.lost("a janela pedida não existe mais");
                        return Ok(again("Essa janela fechou ou mudou. Veja a lista atual."));
                    }
                }
                _ => {}
            }
        }
        if !kb {
            self.task.addr = Endereco::default()
        }
        let mut note = String::new();
        let key = if short || matches!(a.what, Do::Wait(_)) {
            None
        } else {
            let k = ctx.key(a, o);
            let n = self.task.repeat_counts.get(&k).copied().unwrap_or_default();
            if n >= 3 {
                return Ok(StepResult::Limit(
                    "A mesma ação se repetiu sem resultado. Parei para evitar laço.".into(),
                ));
            }
            if n > 0 {
                note="Você já tentou essa mesma ação neste estado e não resolveu. Tente outro caminho.".into()
            }
            Some(k)
        };
        self.controle.guard(o.revision)?;
        let d = self.judge_step(a, o, &ctx);
        if d.level == Level::Block {
            self.task.consecutive_blocks += 1;
            let msg = if d.question.is_empty() {
                "Essa ação é bloqueada por segurança.".into()
            } else {
                d.question
            };
            self.task
                .history
                .push(format!("bloqueado por segurança: {msg}"));
            return Ok(if short || self.task.consecutive_blocks >= 2 {
                StepResult::Limit(msg)
            } else {
                again(format!("Ação bloqueada: {msg} Tente outro caminho."))
            });
        }
        self.task.consecutive_blocks = 0;
        if d.level == Level::User {
            if !self.dialog(d)? {
                return Ok(StepResult::Limit("Tempo de espera encerrado.".into()));
            }
            self.task
                .history
                .push("o usuário assumiu o passo sensível".into());
            return Ok(again(""));
        }
        if d.level == Level::Confirm {
            if !self.dialog(d)? {
                self.task.history.push("o usuário recusou a ação".into());
                return Ok(StepResult::Done(
                    DoneKind::Done,
                    "Tudo bem, não executei essa ação.".into(),
                ));
            }
            self.controle.guard(o.revision)?;
            if !self.verify_unchanged_after_confirm(a, o, &ctx)? {
                self.task
                    .history
                    .push("a tela mudou durante a confirmação; reobservando antes de agir".into());
                return Ok(again(
                    "A tela mudou enquanto o usuário confirmava. Confira o estado atual.",
                ));
            }
        }
        if (kb || short && !ctx.points.is_empty())
            && (short && o.fg.is_none()
                || hwnd(self.screen.foreground().as_ref()) != hwnd(o.fg.as_ref()))
        {
            self.task
                .history
                .push("a janela em foco mudou antes da ação; reobservando".into());
            return Ok(again(
                "A janela em foco mudou antes de digitar. Confira a nova tela.",
            ));
        }
        if short && matches!(a.what, Do::Type { .. }) && !self.field_focused(o) {
            return Ok(again("O campo de busca perdeu o foco."));
        }
        self.controle.guard(o.revision)?;
        let text = if a.reason.is_empty() {
            plano::describe(a)
        } else {
            a.reason.clone()
        };
        self.activity(&text, plano::icon_for(a), Phase::Agindo);
        let start = self.clock.now();
        let result = self.execute_physical(a, o, &ctx, short);
        self.record("act", start);
        if let Err(e) = result {
            if e.code == "NOCLIP-E01" || e.stage == "interrupted" {
                return Err(e);
            }
            if e.code == "NOCLIP-E05" && self.controle.paused() {
                self.task
                    .history
                    .push("o mouse se moveu; reobservando".into());
                return Ok(again(""));
            }
            self.task.consecutive_failures += 1;
            self.task
                .history
                .push(format!("falhou ({}); reobservando", e.message));
            return Ok(again(format!(
                "O passo falhou: {}. Tente de novo.",
                e.message
            )));
        }
        // Já aconteceu: anota tudo antes de olhar se a pessoa assumiu nesse meio-tempo.
        if !matches!(a.what, Do::Wait(_)) {
            self.mark_first_action()
        }
        self.task.actions_used += 1;
        self.task.consecutive_failures = 0;
        if let Some(f) = &ctx.focus {
            self.task
                .addr
                .update_addr_after_step(a, ctx.win.as_ref(), f)
        }
        match &a.what {
            Do::Type {
                text,
                submit,
                clear,
            } => {
                if *clear || *submit {
                    self.task.typed.clear()
                }
                if !submit {
                    self.task.typed.push_str(text)
                }
            }
            Do::Wait(_) | Do::Hover(_) | Do::Scroll { .. } => {}
            _ => self.task.typed.clear(),
        }
        let desc = ctx.feito(a);
        if let Err(e) = self.controle.guard(o.revision) {
            self.task.history.push(desc);
            return Err(e);
        }
        if short {
            self.task.history.push(desc);
            return Ok(StepResult::Ok(note));
        }
        if matches!(a.what, Do::Wait(_)) {
            self.task.history.push(desc);
            if self.task.waiting && matches!(self.task.outcome, "" | "waited") {
                self.watch(o)?
            }
            if self.task.outcome.is_empty() {
                self.task.outcome = "waited"
            }
            return Ok(StepResult::Ok(note));
        }
        let nav = matches!(
            a.what,
            Do::OpenApp(_) | Do::OpenUrl(_) | Do::FocusWindow(_) | Do::SwitchTab(_)
        );
        let (frame, changed) = match self.settle_step(a, o, nav) {
            Ok(pair) => pair,
            Err(e) if nav && e.code != "NOCLIP-E01" && e.stage != "interrupted" => {
                self.task.history.push(desc);
                if let Some(k) = key {
                    self.note_result(k, false)
                }
                return Ok(again(note));
            }
            Err(e) => {
                self.task.history.push(desc);
                return Err(e);
            }
        };
        if let Some(k) = key {
            self.note_result(k, changed)
        }
        if nav {
            self.task.history.push(desc);
            return Ok(again(note));
        }
        o.img = frame;
        self.task.history.push(format!(
            "{desc} → {}",
            if changed {
                "a tela mudou"
            } else {
                "nada mudou"
            }
        ));
        if !changed && matches!(a.what, Do::Click(_) | Do::DoubleClick(_)) {
            if note.is_empty() {
                note = "O clique não mudou a tela. Tente outro ponto ou caminho.".into()
            }
            return Ok(again(note));
        }
        Ok(StepResult::Ok(note))
    }
}

fn same(a: &Frame, b: &Frame, p: XY) -> bool {
    quadro::same_patch(a, b, p, quadro::SAME_PATCH_RADIUS)
}

fn coords(o: &Observation, p: Point, b: Option<Rect>) -> XY {
    let r = b.unwrap_or(Rect {
        left: 0,
        top: 0,
        right: o.img.width as i32,
        bottom: o.img.height as i32,
    });
    let (x, y) = plano::point(p, ((r.right - r.left).max(2), (r.bottom - r.top).max(2)));
    (o.region.left + r.left + x, o.region.top + r.top + y)
}
