use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

pub const R: Rect = Rect {
    left: 0,
    top: 0,
    right: 64,
    bottom: 64,
};

pub fn win() -> WindowInfo {
    WindowInfo {
        id: 1,
        hwnd: 1,
        pid: 1,
        title: String::new(),
        app: "notepad.exe".into(),
        minimized: false,
        active: true,
        rect: Some(R),
        elevated: false,
    }
}

pub fn node() -> UIElement {
    UIElement {
        element_id: 1,
        role: "Button".into(),
        name: "Avançar".into(),
        rect: R,
        rel_rect: R,
        clickable: None,
        patterns: vec![],
        password: false,
        runtime_id: vec![1],
    }
}

pub fn frame(v: u8) -> Frame {
    Frame {
        width: 64,
        height: 64,
        bgrx: vec![v; 64 * 64 * 4],
    }
}

type Highlight = (Rect, Option<Rect>, Option<(i32, i32)>, String);
type Hook = Box<dyn FnOnce(&Controle)>;
#[derive(Default)]
pub struct Trace {
    pub highlights: RefCell<Vec<Highlight>>,
    pub c: Controle,
    pub time: Cell<u64>,
    pub count: Cell<usize>,
    pub at: Cell<usize>,
    pub hook: RefCell<Option<Hook>>,
    pub timer: RefCell<Option<(u64, Hook)>>,
    pub inputs: RefCell<Vec<(usize, Do)>>,
    pub events: RefCell<Vec<Event>>,
    pub reply: Cell<Option<bool>>,
    pub calls: RefCell<Vec<&'static str>>,
}

impl Trace {
    pub fn tick(&self, s: &'static str) {
        self.calls.borrow_mut().push(s);
        self.count.set(self.count.get() + 1);
        if self.count.get() == self.at.get()
            && let Some(f) = self.hook.borrow_mut().take()
        {
            f(&self.c)
        }
    }

    pub fn input(&self, d: Do) {
        self.inputs.borrow_mut().push((self.count.get(), d))
    }

    pub fn schedule(&self, t: u64, f: impl FnOnce(&Controle) + 'static) {
        *self.timer.borrow_mut() = Some((t, Box::new(f)))
    }

    pub fn emit(&self, e: Event) {
        if let Event::Confirm { id, .. } | Event::Handoff { id, .. } = e
            && let Some(ok) = self.reply.get()
        {
            self.c.answer(id, ok)
        }
        self.events.borrow_mut().push(e)
    }

    pub fn reset(&self) {
        self.count.set(0);
        self.calls.borrow_mut().clear()
    }
}

impl Clock for Trace {
    fn now(&self) -> Duration {
        self.tick("now");
        Duration::from_millis(self.time.get())
    }

    fn sleep(&self, d: Duration, c: &Cancelamento) -> bool {
        self.tick("sleep");
        self.time.set(self.time.get() + d.as_millis() as u64);
        let mut timer = self.timer.borrow_mut();
        if timer.as_ref().is_some_and(|(t, _)| *t <= self.time.get())
            && let Some((_, f)) = timer.take()
        {
            f(&self.c)
        }
        !c.cancelado()
    }
}

type OpenUrlHook = Box<dyn FnMut(&mut WindowInfo, &str) -> bool>;
type OpenAppHook = Box<dyn FnMut(&mut WindowInfo, &mut Vec<WindowInfo>, &str) -> Option<String>>;
type FocusHook = Box<dyn FnMut(&mut WindowInfo, isize) -> bool>;
type AtPointHook = Box<dyn FnMut(i32, i32) -> PointInfo>;

pub struct Tela {
    pub t: Rc<Trace>,
    pub w: WindowInfo,
    pub mon: Rect,
    pub owner: Option<isize>,
    pub pops: Vec<isize>,
    pub rects: Vec<Rect>,
    pub frames: VecDeque<u8>,
    pub nodes: Vec<UIElement>,
    pub nodes_seq: VecDeque<Vec<UIElement>>,
    pub last_elements: Vec<UIElement>,
    pub marks: usize,
    pub small_marks: Vec<usize>,
    pub f: FocusInfo,
    pub hits: VecDeque<PointInfo>,
    pub own: bool,
    pub canonical: Option<String>,
    pub focuses: VecDeque<FocusInfo>,
    pub changed: Option<bool>,
    pub new_window: bool,
    pub fg_seq: VecDeque<WindowInfo>,
    pub tabs_list: Vec<TabInfo>,
    pub tabs_seq: VecDeque<Vec<TabInfo>>,
    pub tabs_refreshes: Vec<bool>,
    pub apps: Vec<String>,
    pub wins: Vec<WindowInfo>,
    pub tab_ok: bool,
    pub sem_verify: bool,
    pub verify_by_id: bool,
    pub password_seen_flag: bool,
    pub on_open_url: Option<OpenUrlHook>,
    pub on_open_app: Option<OpenAppHook>,
    pub on_focus: Option<FocusHook>,
    pub on_at_point: Option<AtPointHook>,
}

pub struct Maos {
    pub t: Rc<Trace>,
    pub fail: bool,
    pub mid: Option<Hook>,
    pub depois: Option<Hook>,
}

pub struct Banco {
    pub t: Rc<Trace>,
    pub s: Tela,
    pub h: Maos,
    pub cfg: Config,
    pub metrics: Medidas,
    pub cancel: Cancelamento,
    pub emit: Box<dyn FnMut(Event)>,
}

impl Banco {
    pub fn new() -> Self {
        let t = Rc::new(Trace::default());
        let cancel = t.c.begin_task();
        let mut cfg = Config::default();
        cfg.capture_scope = "window".into();
        cfg.enable_uia = true;
        cfg.som_enabled = true;
        cfg.enable_local_shortcuts = false;
        cfg.auto_resume_ms = 80;
        cfg.settle_max_ms = 100;
        let e = t.clone();
        Self {
            t: t.clone(),
            s: Tela {
                t: t.clone(),
                w: win(),
                mon: R,
                owner: None,
                pops: vec![],
                rects: vec![],
                frames: VecDeque::new(),
                nodes: vec![],
                nodes_seq: VecDeque::new(),
                last_elements: vec![],
                marks: 0,
                small_marks: vec![],
                f: FocusInfo::default(),
                hits: VecDeque::new(),
                own: false,
                canonical: None,
                focuses: VecDeque::new(),
                changed: None,
                new_window: false,
                fg_seq: VecDeque::new(),
                tabs_list: vec![],
                tabs_seq: VecDeque::new(),
                tabs_refreshes: vec![],
                apps: vec![],
                wins: vec![],
                tab_ok: true,
                sem_verify: false,
                verify_by_id: false,
                password_seen_flag: false,
                on_open_url: None,
                on_open_app: None,
                on_focus: None,
                on_at_point: None,
            },
            h: Maos {
                t,
                fail: false,
                mid: None,
                depois: None,
            },
            cfg,
            metrics: Medidas::new(),
            cancel,
            emit: Box::new(move |ev| e.emit(ev)),
        }
    }

    pub fn motor(&mut self) -> Motor<'_> {
        Motor {
            screen: &mut self.s,
            hands: &mut self.h,
            clock: &*self.t,
            decider: None,
            agentes: None,
            controle: self.t.c.clone(),
            cancel: self.cancel.clone(),
            config: &self.cfg,
            metrics: &self.metrics,
            emit: &mut self.emit,
            task: Tarefa::default(),
        }
    }

    #[allow(dead_code)]
    pub fn motor_com_decider<'a>(&'a mut self, decider: &'a mut dyn Decider) -> Motor<'a> {
        Motor {
            screen: &mut self.s,
            hands: &mut self.h,
            clock: &*self.t,
            decider: Some(decider),
            agentes: None,
            controle: self.t.c.clone(),
            cancel: self.cancel.clone(),
            config: &self.cfg,
            metrics: &self.metrics,
            emit: &mut self.emit,
            task: Tarefa::default(),
        }
    }
}

impl Screen for Tela {
    fn monitor_rect(&mut self, _: Option<isize>) -> Result<Rect, DiagError> {
        self.t.tick("monitor_rect");
        Ok(self.mon)
    }

    fn frame_rect(&mut self, h: isize) -> Option<Rect> {
        self.t.tick("frame_rect");
        self.rects.get(h as usize).copied()
    }

    fn owner(&mut self, _: isize) -> Option<isize> {
        self.t.tick("owner");
        self.owner
    }

    fn popups(&mut self, _: isize) -> Vec<isize> {
        self.t.tick("popups");
        self.pops.clone()
    }

    fn over_own_ui(&mut self, _: i32, _: i32) -> bool {
        self.t.tick("over_own_ui");
        self.own
    }

    fn grab(&mut self, _: Rect) -> Result<Frame, DiagError> {
        self.t.tick("grab");
        Ok(frame(self.frames.pop_front().unwrap_or(0)))
    }

    fn mark(&mut self) -> u64 {
        self.t.tick("mark");
        self.t.count.get() as u64
    }

    fn changed_since(&mut self, _: u64, _: Rect) -> Option<bool> {
        self.t.tick("changed_since");
        self.changed
    }

    fn picture(&mut self, f: &Frame, e: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        self.t.tick("picture");
        self.marks = e.len();
        Ok(Picture {
            mime: "image/png",
            bytes: vec![f.bgrx[0]],
        })
    }

    fn small_picture(&mut self, f: &Frame, e: &[UIElement], _: Rect) -> Result<Picture, DiagError> {
        self.t.tick("small_picture");
        self.small_marks.push(e.len());
        Ok(Picture {
            mime: "image/jpeg",
            bytes: vec![f.bgrx[0]],
        })
    }

    fn zoom(&mut self, f: &Frame, _: Area) -> Result<(Picture, Rect), DiagError> {
        self.t.tick("zoom");
        Ok((
            Picture {
                mime: "image/png",
                bytes: vec![f.bgrx[0]],
            },
            Rect {
                left: 8,
                top: 12,
                right: 40,
                bottom: 44,
            },
        ))
    }

    fn foreground(&mut self) -> Option<WindowInfo> {
        self.t.tick("foreground");
        Some(self.fg_seq.pop_front().unwrap_or_else(|| self.w.clone()))
    }

    fn windows(&mut self) -> Vec<WindowInfo> {
        self.t.tick("windows");
        if !self.wins.is_empty() {
            return self.wins.clone();
        }
        let mut v = vec![self.w.clone()];
        if self.new_window && !self.t.inputs.borrow().is_empty() {
            v.push(WindowInfo { hwnd: 2, ..win() })
        }
        v
    }

    fn window(&mut self, id: u32) -> Option<WindowInfo> {
        self.t.tick("window");
        if !self.wins.is_empty() {
            return self.wins.iter().find(|w| w.id == id).cloned();
        }
        (id == 1).then(|| self.w.clone())
    }

    fn window_at(&mut self, _: i32, _: i32) -> Option<WindowInfo> {
        self.t.tick("window_at");
        Some(self.w.clone())
    }

    fn focus(&mut self, h: isize) -> bool {
        self.t.input(Do::FocusWindow(h as u32));
        self.t.tick("focus");
        if let Some(f) = &mut self.on_focus {
            return f(&mut self.w, h);
        }
        true
    }

    fn tabs(&mut self, refresh: bool) -> Vec<TabInfo> {
        self.t.tick("tabs");
        self.tabs_refreshes.push(refresh);
        self.tabs_seq
            .pop_front()
            .unwrap_or_else(|| self.tabs_list.clone())
    }

    fn select_tab(&mut self, id: u32) -> bool {
        self.t.input(Do::SwitchTab(id));
        self.t.tick("select_tab");
        self.tab_ok
    }

    fn tab_point(&mut self, _: u32) -> Option<(i32, i32)> {
        self.t.tick("tab_point");
        Some((1, 1))
    }

    fn app_names(&mut self, _: Duration) -> Vec<String> {
        self.t.tick("app_names");
        self.apps.clone()
    }

    fn find_app(&mut self, _: &str) -> Option<String> {
        self.t.tick("find_app");
        self.canonical.clone()
    }

    fn open_app(&mut self, n: &str) -> Option<String> {
        self.t.input(Do::OpenApp(n.into()));
        self.t.tick("open_app");
        if let Some(f) = &mut self.on_open_app {
            return f(&mut self.w, &mut self.wins, n);
        }
        Some(n.into())
    }

    fn open_url(&mut self, n: &str) -> bool {
        self.t.input(Do::OpenUrl(n.into()));
        self.t.tick("open_url");
        if let Some(f) = &mut self.on_open_url {
            return f(&mut self.w, n);
        }
        true
    }

    fn elements(&mut self, _: isize, _: Rect, _: &[isize]) -> Vec<UIElement> {
        self.t.tick("elements");
        let list = self
            .nodes_seq
            .pop_front()
            .unwrap_or_else(|| self.nodes.clone());
        self.last_elements = list.clone();
        list
    }

    fn verify(&mut self, id: u32, _: isize, _: Rect) -> Option<UIElement> {
        self.t.tick("verify");
        if self.sem_verify {
            return None;
        }
        if self.verify_by_id {
            return self
                .last_elements
                .iter()
                .chain(self.nodes.iter())
                .find(|e| e.element_id == id)
                .cloned();
        }
        self.nodes.first().cloned()
    }

    fn at_point(&mut self, x: i32, y: i32) -> PointInfo {
        self.t.tick("at_point");
        if let Some(f) = &mut self.on_at_point {
            return f(x, y);
        }
        self.hits.pop_front().unwrap_or_default()
    }

    fn focused(&mut self, _: Option<isize>) -> FocusInfo {
        self.t.tick("focused");
        self.focuses.pop_front().unwrap_or_else(|| self.f.clone())
    }

    fn password_seen(&mut self) -> bool {
        self.t.tick("password_seen");
        self.password_seen_flag
    }
}

impl Maos {
    fn send(
        &mut self,
        a: Do,
        check: Check<'_>,
        before: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        check()?;
        if let Some(f) = self.mid.take() {
            f(&self.t.c)
        }
        if let Some(f) = before {
            f()?
        }
        check()?;
        if self.fail {
            self.fail = false;
            return Err(DiagError::new(
                "NOCLIP-E05",
                "override",
                "O cursor se moveu.",
            ));
        }
        self.t.input(a);
        if let Some(f) = self.depois.take() {
            f(&self.t.c)
        }
        Ok(())
    }
}

fn point(at: (i32, i32)) -> Point {
    Point {
        x: at.0 as u16,
        y: at.1 as u16,
    }
}

impl Hands for Maos {
    fn click(
        &mut self,
        at: (i32, i32),
        k: Click,
        _: u32,
        c: Check<'_>,
        b: Option<Check<'_>>,
    ) -> Result<(), DiagError> {
        self.t.tick("click");
        let p = Place::Point(point(at));
        self.send(
            match k {
                Click::Left => Do::Click(p),
                Click::Double => Do::DoubleClick(p),
                Click::Right => Do::RightClick(p),
                Click::Hover => Do::Hover(p),
            },
            c,
            b,
        )
    }

    fn drag(
        &mut self,
        a: (i32, i32),
        b: (i32, i32),
        _: u32,
        c: Check<'_>,
    ) -> Result<(), DiagError> {
        self.t.tick("drag");
        self.send(
            Do::Drag {
                from: point(a),
                to: point(b),
            },
            c,
            None,
        )
    }

    fn scroll(
        &mut self,
        a: (i32, i32),
        n: i32,
        axis: Axis,
        _: u32,
        c: Check<'_>,
    ) -> Result<(), DiagError> {
        self.t.tick("scroll");
        self.send(
            Do::Scroll {
                at: point(a),
                amount: n as i8,
                axis,
            },
            c,
            None,
        )
    }

    fn type_text(
        &mut self,
        s: &str,
        clear: bool,
        submit: bool,
        c: Check<'_>,
    ) -> Result<(), DiagError> {
        self.t.tick("type");
        self.send(
            Do::Type {
                text: s.into(),
                clear,
                submit,
            },
            c,
            None,
        )
    }

    fn press_key(&mut self, s: &str, c: Check<'_>) -> Result<(), DiagError> {
        self.t.tick("key");
        self.send(Do::Key(s.into()), c, None)
    }

    fn press_hotkey(&mut self, s: &str, c: Check<'_>) -> Result<(), DiagError> {
        self.t.tick("hotkey");
        self.send(Do::Hotkey(s.into()), c, None)
    }

    fn watch(&mut self, on: bool) {
        self.t.tick(if on { "watch_on" } else { "watch_off" })
    }

    fn arm(&mut self, on: bool) {
        self.t.tick(if on { "arm" } else { "disarm" })
    }

    fn idle_for(&mut self) -> Option<Duration> {
        self.t.tick("idle");
        Some(Duration::from_millis(self.t.time.get()))
    }

    fn point_out(&mut self, scope: Rect, target: Option<Rect>, at: Option<(i32, i32)>, text: &str) {
        self.t.tick("point_out");
        self.t
            .highlights
            .borrow_mut()
            .push((scope, target, at, text.into()))
    }

    fn hide_cursor(&mut self) {
        self.t.tick("hide_cursor")
    }

    fn clear(&mut self) {
        self.t.tick("clear")
    }
}

/// IA de roteiro. Cada resposta usa o identificador que veio no próprio turno.
#[derive(Default)]
#[allow(dead_code)] // O outro teste que inclui apoio só executa passos.
pub struct Ia {
    pub tick: Option<fn(&'static str)>,
    pub roteiro: VecDeque<Result<String, ModelError>>,
    pub prompts: Vec<String>,
    pub ids: Vec<String>,
    pub images: Vec<u8>,
    pub audios: Vec<bool>,
    pub sessions: VecDeque<Result<(), ModelError>>,
    pub starts: usize,
    pub warms: usize,
    pub turns: u32,
    pub rotate: bool,
    pub hook: Option<Box<dyn FnOnce() + Send>>,
}
impl Model for Ia {
    fn label(&self) -> &str {
        if let Some(tick) = self.tick {
            tick("label")
        }
        "Modelo de teste"
    }
    fn accepts_audio(&self) -> bool {
        true
    }
    fn alive(&self) -> bool {
        true
    }
    fn warm(&mut self) {
        if let Some(tick) = self.tick {
            tick("warm")
        }
        self.warms += 1
    }
    fn begin_task(&mut self, _: &Cancelamento) -> Result<(), ModelError> {
        if let Some(tick) = self.tick {
            tick("begin_task")
        }
        self.starts += 1;
        if let Some(result) = self.sessions.pop_front() {
            result?
        }
        if self.rotate {
            self.turns = 0
        }
        Ok(())
    }
    fn turns(&self) -> u32 {
        if let Some(tick) = self.tick {
            tick("turns")
        }
        self.turns
    }
    fn ask(&mut self, t: Turn<'_>, _: &Cancelamento) -> Result<String, ModelError> {
        if let Some(tick) = self.tick {
            tick("ask")
        }
        let id = t
            .prompt
            .rsplit("\"frame_id\":\"") // Os primeiros são os exemplos do modo Mostrar.
            .next()
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert_eq!(id.len(), 16);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!self.ids.iter().any(|s| s == id));
        self.ids.push(id.into());
        self.prompts.push(t.prompt.into());
        self.images.push(t.image.unwrap().bytes[0]);
        self.audios.push(t.audio.is_some());
        self.turns += 1;
        if let Some(f) = self.hook.take() {
            f()
        }
        let body = self.roteiro.pop_front().expect("acabou o roteiro");
        if body.is_err() {
            self.turns = 0 // As IAs de verdade abrem outra conversa depois de uma falha.
        }
        let body = body?;
        Ok(format!(r#"{{"frame_id":"{id}",{body}}}"#))
    }
    fn last_usage(&self) -> &[(&'static str, u64)] {
        &[]
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct RecordedQuestion {
    pub task: String,
    pub choices: Vec<(String, String)>,
    pub instructions: String,
    pub has_picture: bool,
    pub timeout: Duration,
}

#[allow(dead_code)]
pub enum DeciderReply<T> {
    Ready(Option<T>),
    AfterMs { delay_ms: u64, value: Option<T> },
    Never,
    WithHook { value: Option<T>, hook: Hook },
}

#[allow(dead_code)]
struct DropCounter(Rc<Cell<usize>>);
impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.set(self.0.get() + 1);
    }
}

#[allow(dead_code)]
pub struct DeciderFalso {
    pub available_flag: bool,
    pub t: Rc<Trace>,
    pub submits: VecDeque<Option<DeciderReply<Action>>>,
    pub chooses: VecDeque<Option<DeciderReply<String>>>,
    pub seen_submits: Vec<String>,
    pub seen_chooses: Vec<RecordedQuestion>,
    pub dropped: Rc<Cell<usize>>,
}

#[allow(dead_code)]
impl DeciderFalso {
    pub fn new(t: Rc<Trace>) -> Self {
        Self {
            available_flag: true,
            t,
            submits: VecDeque::new(),
            chooses: VecDeque::new(),
            seen_submits: Vec::new(),
            seen_chooses: Vec::new(),
            dropped: Rc::new(Cell::new(0)),
        }
    }

    pub fn push_choose(&mut self, key: impl Into<String>) {
        self.chooses
            .push_back(Some(DeciderReply::Ready(Some(key.into()))));
    }

    pub fn push_choose_none(&mut self) {
        self.chooses.push_back(Some(DeciderReply::Ready(None)));
    }

    pub fn push_submit(&mut self, action: Action) {
        self.submits
            .push_back(Some(DeciderReply::Ready(Some(action))));
    }

    fn make_pending<T: 'static>(&self, reply: DeciderReply<T>) -> Pending<Option<T>> {
        let trace = self.t.clone();
        let start = trace.time.get();
        let counter = DropCounter(self.dropped.clone());
        let mut state = Some(reply);
        Box::new(move || {
            let _keep = &counter;
            trace.tick("decider_poll");
            match state.take()? {
                DeciderReply::Ready(v) => Some(v),
                DeciderReply::AfterMs { delay_ms, value } => {
                    if trace.time.get() >= start.saturating_add(delay_ms) {
                        Some(value)
                    } else {
                        state = Some(DeciderReply::AfterMs { delay_ms, value });
                        None
                    }
                }
                DeciderReply::Never => {
                    state = Some(DeciderReply::Never);
                    None
                }
                DeciderReply::WithHook { value, hook } => {
                    hook(&trace.c);
                    Some(value)
                }
            }
        })
    }
}

impl Decider for DeciderFalso {
    fn available(&self) -> bool {
        self.t.tick("decider_available");
        self.available_flag
    }

    fn submit(&mut self, task: &str) -> Option<Pending<Option<Action>>> {
        self.t.tick("decider_submit");
        self.seen_submits.push(task.to_owned());
        let reply = self.submits.pop_front()??;
        Some(self.make_pending(reply))
    }

    fn choose(&mut self, question: Question<'_>) -> Option<Pending<Option<String>>> {
        self.t.tick("decider_choose");
        self.seen_chooses.push(RecordedQuestion {
            task: question.task.to_owned(),
            choices: question.choices.to_vec(),
            instructions: question.instructions.to_owned(),
            has_picture: question.picture.is_some(),
            timeout: question.timeout,
        });
        let reply = self.chooses.pop_front()??;
        Some(self.make_pending(reply))
    }
}
