#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../noclip-ui/tests/apoio/mod.rs"]
mod apoio;

use apoio::VigiaFoco;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use noclip_core::config::Config;
use noclip_core::contrato::{Pattern, Rect};
use noclip_core::elementos::CachedControl;
use noclip_win::uia::{
    Alvo, Leitura, SistemaPopups, UIInspector, UiaBackend, UiaError, popups_for_with,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::Com::{
    APTTYPE, APTTYPEQUALIFIER, APTTYPEQUALIFIER_IMPLICIT_MTA, CoGetApartmentType,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
use windows::Win32::UI::Controls::{
    ICC_LISTVIEW_CLASSES, ICC_TAB_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, LVCF_TEXT,
    LVCF_WIDTH, LVCOLUMNW, LVIF_TEXT, LVITEMW, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVS_REPORT,
    TCIF_TEXT, TCITEMW, TCM_INSERTITEMW, WC_LISTVIEWW, WC_TABCONTROLW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_PASSWORD, GA_ROOT, GetAncestor, GetForegroundWindow, GetMessageW,
    GetWindowRect, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SMTO_ABORTIFHUNG, SW_HIDE,
    SW_SHOWNOACTIVATE, SendMessageTimeoutW, SendMessageW, SetWindowTextW, ShowWindow,
    TranslateMessage, WM_APP, WM_CLOSE, WM_DESTROY, WM_NULL, WNDCLASSW, WS_BORDER, WS_CHILD,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
    WindowFromPoint,
};
use windows::core::{PCWSTR, PWSTR};

const BUTTON: i32 = 50000;
const EDIT: i32 = 50004;
const HYPERLINK: i32 = 50005;
const MENU: i32 = 50009;
const MENU_ITEM: i32 = 50011;
const TAB: i32 = 50018;
const TAB_ITEM: i32 = 50019;
const TEXT: i32 = 50020;
const GROUP: i32 = 50026;
const DOCUMENT: i32 = 50030;
const PANE: i32 = 50033;

const AREA: Rect = Rect {
    left: 0,
    top: 0,
    right: 1000,
    bottom: 800,
};

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
    Rect {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

// ---------------------------------------------------------------------------
// FakeUia (espelha FakeElement / FakeAutomation de test_windows.py)
// ---------------------------------------------------------------------------

struct FakeNode {
    control: i32,
    name: String,
    rect: Option<Rect>,
    children: Vec<Rc<RefCell<FakeNode>>>,
    cached_children: Vec<Rc<RefCell<FakeNode>>>,
    password: bool,
    offscreen: bool,
    enabled: bool,
    focusable: bool,
    patterns: Vec<Pattern>,
    point: Option<(f64, f64)>,
    runtime_id: Vec<i32>,
    native_hwnd: isize,
    selected: bool,
    select_works: bool,
    expanded: usize,
    name_reads: usize,
}

impl FakeNode {
    fn new(control: i32, name: &str, r: Rect) -> Rc<RefCell<Self>> {
        static NEXT_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);
        let id = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Rc::new(RefCell::new(Self {
            control,
            name: name.to_owned(),
            rect: Some(r),
            children: Vec::new(),
            cached_children: Vec::new(),
            password: false,
            offscreen: false,
            enabled: true,
            focusable: false,
            patterns: Vec::new(),
            point: None,
            runtime_id: vec![42, id],
            native_hwnd: 0,
            selected: false,
            select_works: true,
            expanded: 0,
            name_reads: 0,
        }))
    }
}

type RootHook = Box<dyn Fn(&FakeUia) -> Option<UiaError>>;

struct FakeUia {
    roots: RefCell<HashMap<isize, Rc<RefCell<FakeNode>>>>,
    pages: RefCell<HashMap<isize, Vec<isize>>>,
    asked: RefCell<Vec<isize>>,
    focused: RefCell<Vec<isize>>,
    timeouts_seen: RefCell<Vec<Option<u32>>>,
    transaction_timeout: Cell<Option<u32>>,
    errors: RefCell<HashMap<isize, UiaError>>,
    hooks: RefCell<HashMap<isize, RootHook>>,
    clock: Cell<Instant>,
    focused_el: RefCell<Result<Option<Rc<RefCell<FakeNode>>>, UiaError>>,
    point_el: RefCell<Result<Option<Rc<RefCell<FakeNode>>>, UiaError>>,
    same_proc: RefCell<HashMap<(isize, isize), bool>>,
    conferencias: Cell<usize>,
}

impl FakeUia {
    fn new(timeout: Option<u32>) -> Self {
        Self {
            roots: RefCell::new(HashMap::new()),
            pages: RefCell::new(HashMap::new()),
            asked: RefCell::new(Vec::new()),
            focused: RefCell::new(Vec::new()),
            timeouts_seen: RefCell::new(Vec::new()),
            transaction_timeout: Cell::new(timeout),
            errors: RefCell::new(HashMap::new()),
            hooks: RefCell::new(HashMap::new()),
            clock: Cell::new(Instant::now()),
            focused_el: RefCell::new(Ok(None)),
            point_el: RefCell::new(Ok(None)),
            same_proc: RefCell::new(HashMap::new()),
            conferencias: Cell::new(0),
        }
    }

    fn set_root(&self, hwnd: isize, node: Rc<RefCell<FakeNode>>) {
        self.roots.borrow_mut().insert(hwnd, node);
    }

    fn advance(&self, dur: Duration) {
        self.clock.set(self.clock.get() + dur);
    }

    /// Simula `TreeScope_Subtree` com `TreeFilter = ControlView E IsOffscreen=false`:
    /// filhos visíveis de pai filtrado são promovidos.
    fn build_cache(root: &Rc<RefCell<FakeNode>>) {
        fn collect(node: &Rc<RefCell<FakeNode>>) -> Vec<Rc<RefCell<FakeNode>>> {
            let children = node.borrow().children.clone();
            let mut kept = Vec::new();
            for child in children {
                let offscreen = child.borrow().offscreen;
                if !offscreen {
                    let sub = collect(&child);
                    child.borrow_mut().cached_children = sub;
                    kept.push(child);
                } else {
                    kept.extend(collect(&child));
                }
            }
            kept
        }
        let sub = collect(root);
        root.borrow_mut().cached_children = sub;
    }
}

impl UiaBackend for FakeUia {
    type Element = Rc<RefCell<FakeNode>>;

    fn available(&self) -> bool {
        true
    }

    fn now(&self) -> Instant {
        self.clock.get()
    }

    fn get_transaction_timeout(&self) -> Option<u32> {
        self.transaction_timeout.get()
    }

    fn set_transaction_timeout(&self, ms: u32) {
        if self.transaction_timeout.get().is_some() {
            self.transaction_timeout.set(Some(ms));
        }
    }

    fn area_root(&self, hwnd: isize, _prazo: Duration) -> Result<Option<Self::Element>, UiaError> {
        self.asked.borrow_mut().push(hwnd);
        self.timeouts_seen
            .borrow_mut()
            .push(self.transaction_timeout.get());
        if let Some(hook) = self.hooks.borrow().get(&hwnd)
            && let Some(err) = hook(self)
        {
            return Err(err);
        }
        if let Some(&err) = self.errors.borrow().get(&hwnd) {
            return Err(err);
        }
        let Some(root) = self.roots.borrow().get(&hwnd).cloned() else {
            return Ok(None);
        };
        Self::build_cache(&root);
        Ok(Some(root))
    }

    fn embedded_pages(&self, hwnd: isize) -> Vec<isize> {
        self.pages.borrow().get(&hwnd).cloned().unwrap_or_default()
    }

    fn cached_is_password(&self, el: &Self::Element) -> bool {
        el.borrow().password
    }

    fn cached_rect(&self, el: &Self::Element) -> Option<Rect> {
        el.borrow().rect
    }

    fn cached_children(&self, el: &Self::Element) -> Vec<Self::Element> {
        let mut b = el.borrow_mut();
        b.expanded += 1;
        b.cached_children.clone()
    }

    fn read_cached_control(&self, el: &Self::Element, r: Rect) -> Option<CachedControl> {
        let mut b = el.borrow_mut();
        b.name_reads += 1;
        Some(CachedControl {
            rect: r,
            control_type: b.control,
            name: b.name.clone(),
            runtime_id: b.runtime_id.clone(),
            enabled: b.enabled,
            offscreen: b.offscreen,
            password: b.password,
            focusable: b.focusable,
            patterns: b.patterns.clone(),
            clickable_point: b.point,
        })
    }

    fn tab_root(&self, hwnd: isize) -> Result<Option<Self::Element>, UiaError> {
        self.timeouts_seen
            .borrow_mut()
            .push(self.transaction_timeout.get());
        if let Some(&err) = self.errors.borrow().get(&hwnd) {
            return Err(err);
        }
        Ok(self.roots.borrow().get(&hwnd).cloned())
    }

    fn tab_children(&self, el: &Self::Element) -> Result<Vec<Self::Element>, UiaError> {
        let mut b = el.borrow_mut();
        b.expanded += 1;
        Ok(b.children.clone())
    }

    fn cached_tab_control_type(&self, el: &Self::Element) -> Option<i32> {
        Some(el.borrow().control)
    }

    fn cached_tab_info(&self, el: &Self::Element) -> (String, bool, Vec<i32>) {
        let b = el.borrow();
        (b.name.clone(), b.selected, b.runtime_id.clone())
    }

    fn select_element(&self, el: &Self::Element) -> bool {
        let mut b = el.borrow_mut();
        if b.select_works {
            b.selected = true;
        }
        true
    }

    fn element_selected(&self, el: &Self::Element) -> bool {
        el.borrow().selected
    }

    fn element_point(&self, el: &Self::Element) -> Option<(i32, i32)> {
        let b = el.borrow();
        if b.offscreen {
            return None;
        }
        let r = b.rect?;
        Some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }

    fn set_focus(&self, hwnd: isize) -> bool {
        self.focused.borrow_mut().push(hwnd);
        true
    }

    fn conferir(
        &self,
        alvo: Alvo<'_, Self::Element>,
        prazo: Duration,
    ) -> Result<Option<Leitura>, UiaError> {
        assert_eq!(prazo, Duration::from_millis(400));
        self.conferencias.set(self.conferencias.get() + 1);
        let el = match alvo {
            Alvo::Foco => self.focused_el.borrow().clone()?,
            Alvo::Ponto(..) => self.point_el.borrow().clone()?,
            Alvo::Controle(el, _) => Some(el.clone()),
        };
        // De propósito, devolve o nome até em senha: quem não pode mostrar é o inspetor.
        Ok(el.map(|el| {
            let b = el.borrow();
            Leitura {
                is_password: b.password,
                offscreen: b.offscreen,
                enabled: Some(b.enabled),
                control_type: Some(b.control),
                name: b.name.clone(),
                native_hwnd: b.native_hwnd,
                rect: b.rect,
                clickable: b.point.map(|(x, y)| (x as i32, y as i32)),
                runtime_id: b.runtime_id.clone(),
                patterns: b.patterns.clone(),
            }
        }))
    }

    fn same_window_or_process(&self, target_hwnd: isize, native_hwnd: isize) -> bool {
        if target_hwnd == native_hwnd {
            return true;
        }
        *self
            .same_proc
            .borrow()
            .get(&(target_hwnd, native_hwnd))
            .unwrap_or(&false)
    }
}

fn inspector_with(timeout: Option<u32>) -> UIInspector<FakeUia> {
    UIInspector::with_backend(Config::default(), FakeUia::new(timeout))
}

// ---------------------------------------------------------------------------
// Testes portados de test_windows.py::InspectArea
// ---------------------------------------------------------------------------

#[test]
fn reads_controls_from_the_cache() {
    let inside_pw = FakeNode::new(BUTTON, "segredo", rect(10, 10, 50, 50));
    let pw = FakeNode::new(EDIT, "Senha", rect(0, 0, 300, 40));
    pw.borrow_mut().password = true;
    pw.borrow_mut().children.push(inside_pw);

    let link = FakeNode::new(HYPERLINK, "Link em duas linhas", rect(100, 100, 300, 140));
    link.borrow_mut().patterns = vec![Pattern::Invoke];
    link.borrow_mut().point = Some((110.0, 108.0));
    let link_rt = link.borrow().runtime_id.clone();

    let button = FakeNode::new(BUTTON, "Enviar", rect(400, 100, 480, 140));
    button.borrow_mut().patterns = vec![Pattern::Invoke];
    button.borrow_mut().point = Some((5.0, 5.0));

    let off = FakeNode::new(BUTTON, "Fora", rect(10, 200, 60, 230));
    off.borrow_mut().offscreen = true;

    let outside = FakeNode::new(PANE, "", rect(2000, 0, 2100, 50));
    outside
        .borrow_mut()
        .children
        .push(FakeNode::new(BUTTON, "x", rect(2000, 0, 2050, 40)));

    let page = FakeNode::new(DOCUMENT, "Página", rect(0, 50, 1000, 800));
    page.borrow_mut().children = vec![link, button, off];

    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children = vec![pw.clone(), page, outside.clone()];

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(7, root);

    let found = insp.inspect_area(7, AREA, None, Some(2000), None, &[]);
    let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Link em duas linhas", "Enviar"]);
    assert_eq!(found[0].clickable, Some((110, 108)));
    assert_eq!(found[1].clickable, Some((440, 120)));
    assert_eq!(found[0].patterns, vec![Pattern::Invoke]);
    assert_eq!(found[0].runtime_id, link_rt);
    assert!(insp.password_seen());
    assert_eq!(pw.borrow().expanded, 0);
    assert_eq!(pw.borrow().name_reads, 0);
    assert_eq!(outside.borrow().expanded, 0);
}

#[test]
fn popups_are_scanned_first() {
    let item = FakeNode::new(MENU_ITEM, "Copiar", rect(10, 10, 100, 30));
    item.borrow_mut().patterns = vec![Pattern::Invoke];
    let button = FakeNode::new(BUTTON, "Salvar", rect(10, 100, 100, 130));
    button.borrow_mut().patterns = vec![Pattern::Invoke];

    let r1 = FakeNode::new(PANE, "", AREA);
    r1.borrow_mut().children = vec![button];
    let r2 = FakeNode::new(MENU, "", AREA);
    r2.borrow_mut().children = vec![item];

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, r1);
    insp.backend().set_root(2, r2);

    let found = insp.inspect_area(1, AREA, None, Some(2000), None, &[2, 1, 2]);
    assert_eq!(*insp.backend().asked.borrow(), vec![2, 1]);
    let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Copiar", "Salvar"]);
    let ids: Vec<u32> = found.iter().map(|e| e.element_id).collect();
    assert_eq!(ids, vec![1, 2]);
    assert!(!insp.password_seen());
}

#[test]
fn node_cap() {
    let root = FakeNode::new(PANE, "", AREA);
    for i in 0..9 {
        let b = FakeNode::new(BUTTON, &format!("b{i}"), rect(i * 10, 0, i * 10 + 8, 20));
        b.borrow_mut().patterns = vec![Pattern::Invoke];
        root.borrow_mut().children.push(b);
    }
    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, root);
    let found = insp.inspect_area(1, AREA, None, Some(2000), Some(4), &[]);
    assert_eq!(found.len(), 4);
}

#[test]
fn large_group_finds_visible_children_past_120() {
    let group = FakeNode::new(GROUP, "", AREA);
    for i in 0..1050 {
        let b = FakeNode::new(BUTTON, &format!("off{i}"), rect(10, 10, 80, 30));
        b.borrow_mut().offscreen = true;
        b.borrow_mut().patterns = vec![Pattern::Invoke];
        group.borrow_mut().children.push(b);
    }
    for i in 0..130 {
        group.borrow_mut().children.push(FakeNode::new(
            TEXT,
            &format!("t{i}"),
            rect(10, 10, 80, 30),
        ));
    }
    for i in 0..5 {
        let b = FakeNode::new(
            BUTTON,
            &format!("v{i}"),
            rect(10 + i * 60, 100, 60 + i * 60, 130),
        );
        b.borrow_mut().patterns = vec![Pattern::Invoke];
        group.borrow_mut().children.push(b);
    }
    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children.push(group);

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, root);
    let found = insp.inspect_area(1, AREA, None, Some(2000), None, &[]);
    let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["v0", "v1", "v2", "v3", "v4"]);
}

#[test]
fn visible_button_inside_offscreen_group_is_found() {
    let button = FakeNode::new(BUTTON, "Visível", rect(100, 100, 220, 140));
    button.borrow_mut().patterns = vec![Pattern::Invoke];
    let hidden = FakeNode::new(GROUP, "", rect(2000, 0, 2100, 50));
    hidden.borrow_mut().offscreen = true;
    hidden.borrow_mut().children.push(button);
    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children.push(hidden);

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, root);
    let found = insp.inspect_area(1, AREA, None, Some(2000), None, &[]);
    let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Visível"]);
}

#[test]
fn password_descendant_never_appears_and_marks_password_seen() {
    let secret = FakeNode::new(BUTTON, "segredo", rect(20, 20, 80, 50));
    secret.borrow_mut().patterns = vec![Pattern::Invoke];
    let pw = FakeNode::new(EDIT, "Senha", rect(10, 10, 200, 60));
    pw.borrow_mut().password = true;
    pw.borrow_mut().children.push(secret);
    let ok = FakeNode::new(BUTTON, "Entrar", rect(10, 100, 100, 140));
    ok.borrow_mut().patterns = vec![Pattern::Invoke];
    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children = vec![pw.clone(), ok];

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, root);
    let found = insp.inspect_area(1, AREA, None, Some(2000), None, &[]);
    let names: Vec<&str> = found.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, vec!["Entrar"]);
    assert!(insp.password_seen());
    assert_eq!(pw.borrow().expanded, 0);
    assert_eq!(pw.borrow().name_reads, 0);
}

#[test]
fn timeout_returns_partial_marks_busy_for_one_second_and_blocks_tabs() {
    let item = FakeNode::new(MENU_ITEM, "Copiar", rect(10, 10, 100, 30));
    item.borrow_mut().patterns = vec![Pattern::Invoke];
    let saved = FakeNode::new(BUTTON, "Salvar", rect(10, 100, 100, 130));
    saved.borrow_mut().patterns = vec![Pattern::Invoke];
    let tab1 = FakeNode::new(TAB_ITEM, "Aba 1", rect(10, 10, 80, 30));
    tab1.borrow_mut().selected = true;
    let strip = FakeNode::new(TAB, "", AREA);
    strip.borrow_mut().children.push(tab1);

    let r1 = FakeNode::new(PANE, "", AREA);
    r1.borrow_mut().children = vec![saved, strip];
    let r2 = FakeNode::new(MENU, "", AREA);
    r2.borrow_mut().children = vec![item];

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, r1);
    insp.backend().set_root(2, r2);
    insp.backend()
        .errors
        .borrow_mut()
        .insert(1, UiaError::Timeout);

    let found = insp.inspect_area(1, AREA, None, Some(400), None, &[2]);
    assert_eq!(
        found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        vec!["Copiar"]
    );
    assert!(insp.password_seen());
    assert_eq!(*insp.backend().asked.borrow(), vec![2, 1]);

    // Antes de 1 s: pula janela ocupada e bloqueia tab_items.
    insp.backend().advance(Duration::from_millis(500));
    assert!(
        insp.inspect_area(1, AREA, None, Some(400), None, &[])
            .is_empty()
    );
    assert!(insp.password_seen());
    let (tabs_busy, complete_busy) =
        insp.tab_items(1, insp.backend().now() + Duration::from_secs(5));
    assert!(tabs_busy.is_empty() && !complete_busy);
    assert_eq!(*insp.backend().asked.borrow(), vec![2, 1]);

    // Depois de 1 s: volta a perguntar e limpa a entrada vencida.
    insp.backend().advance(Duration::from_millis(600));
    insp.backend().errors.borrow_mut().remove(&1);
    let found_after = insp.inspect_area(1, AREA, None, Some(400), None, &[]);
    assert_eq!(
        found_after
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Salvar", "Aba 1"]
    );
    assert!(!insp.password_seen());
    assert_eq!(*insp.backend().asked.borrow(), vec![2, 1, 1]);
    assert!(!insp.has_busy_entry(1));

    let (tabs, complete) = insp.tab_items(1, insp.backend().now() + Duration::from_secs(5));
    assert!(complete);
    assert_eq!(
        tabs.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["Aba 1"]
    );
}

#[test]
fn other_error_does_not_mark_window_busy() {
    let btn = FakeNode::new(BUTTON, "OK", rect(10, 10, 80, 40));
    btn.borrow_mut().patterns = vec![Pattern::Invoke];
    let r1 = FakeNode::new(PANE, "", AREA);
    r1.borrow_mut().children.push(btn);

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, r1);
    insp.backend()
        .errors
        .borrow_mut()
        .insert(1, UiaError::Other);

    assert!(
        insp.inspect_area(1, AREA, None, Some(400), None, &[])
            .is_empty()
    );
    assert!(!insp.has_busy_entry(1));

    insp.backend().errors.borrow_mut().remove(&1);
    let found = insp.inspect_area(1, AREA, None, Some(400), None, &[]);
    assert_eq!(
        found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        vec!["OK"]
    );
    assert_eq!(*insp.backend().asked.borrow(), vec![1, 1]);
}

#[test]
fn window_that_fails_whole_is_read_by_its_page() {
    let btn = FakeNode::new(BUTTON, "Enviar", rect(10, 10, 80, 40));
    btn.borrow_mut().patterns = vec![Pattern::Invoke];
    let pagina = FakeNode::new(PANE, "", AREA);
    pagina.borrow_mut().children.push(btn);

    let insp = inspector_with(Some(20000));
    let falso = insp.backend();
    falso.set_root(7, pagina);
    falso.pages.borrow_mut().insert(1, vec![7]);
    falso.errors.borrow_mut().insert(1, UiaError::Other);
    let ler = || insp.inspect_area(1, AREA, None, Some(400), None, &[]).len();

    assert_eq!(ler(), 1);
    assert_eq!(*falso.asked.borrow(), vec![1, 7]);
    // Nas próximas, vai direto à página; depois de 5 minutos, tenta a janela inteira de novo.
    assert_eq!(ler(), 1);
    assert_eq!(*falso.asked.borrow(), vec![1, 7, 7]);
    falso.advance(Duration::from_secs(301));
    assert_eq!(ler(), 1);
    assert_eq!(*falso.asked.borrow(), vec![1, 7, 7, 1, 7]);
}

#[test]
fn transaction_timeout_restored_on_success_and_failure_and_budget_stops_next_window() {
    let btn = FakeNode::new(BUTTON, "OK", rect(10, 10, 80, 40));
    btn.borrow_mut().patterns = vec![Pattern::Invoke];
    let r1 = FakeNode::new(PANE, "", AREA);
    r1.borrow_mut().children.push(btn);
    let r2 = FakeNode::new(PANE, "", AREA);

    let insp = inspector_with(Some(20000));
    insp.backend().set_root(1, r1);
    insp.backend().set_root(2, r2);

    // Falha com timeout: restaura o TransactionTimeout original.
    insp.backend()
        .errors
        .borrow_mut()
        .insert(1, UiaError::Timeout);
    let _ = insp.inspect_area(1, AREA, None, Some(300), None, &[]);
    assert_eq!(*insp.backend().timeouts_seen.borrow(), vec![Some(300)]);
    assert_eq!(insp.backend().get_transaction_timeout(), Some(20000));

    // Outro erro: também restaura o original, respeitando o mínimo de 50 ms.
    insp.backend()
        .errors
        .borrow_mut()
        .insert(1, UiaError::Other);
    insp.backend().advance(Duration::from_secs(5));
    let _ = insp.inspect_area(1, AREA, None, Some(20), None, &[]);
    assert_eq!(
        insp.backend().timeouts_seen.borrow().last().copied(),
        Some(Some(50))
    );
    assert_eq!(insp.backend().get_transaction_timeout(), Some(20000));

    // Orçamento esgotado depois da primeira janela: não abre a segunda e marca password_seen.
    insp.backend().errors.borrow_mut().remove(&1);
    insp.backend().asked.borrow_mut().clear();
    insp.backend().hooks.borrow_mut().insert(
        2,
        Box::new(|b: &FakeUia| {
            b.advance(Duration::from_millis(500));
            None
        }),
    );
    let _ = insp.inspect_area(1, AREA, None, Some(400), None, &[2]);
    assert_eq!(*insp.backend().asked.borrow(), vec![2]);
    assert!(insp.password_seen());
    assert_eq!(insp.backend().get_transaction_timeout(), Some(20000));
}

#[test]
fn works_without_cuiautomation8() {
    let btn = FakeNode::new(BUTTON, "Sem8", rect(10, 10, 80, 40));
    btn.borrow_mut().patterns = vec![Pattern::Invoke];
    let r1 = FakeNode::new(PANE, "", AREA);
    r1.borrow_mut().children.push(btn);

    let insp = inspector_with(None);
    insp.backend().set_root(1, r1);
    assert_eq!(insp.backend().get_transaction_timeout(), None);
    let found = insp.inspect_area(1, AREA, None, Some(400), None, &[]);
    assert_eq!(
        found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
        vec!["Sem8"]
    );
}

// ---------------------------------------------------------------------------
// Testes portados de test_windows.py::Popups
// ---------------------------------------------------------------------------

struct FakePopWin {
    pid: u32,
    cls: String,
    owner: isize,
    visible: bool,
    iconic: bool,
    cloaked: bool,
    rect: Option<Rect>,
}

struct FakePopupSys {
    order: Vec<isize>,
    wins: HashMap<isize, FakePopWin>,
}

impl FakePopupSys {
    fn new() -> Self {
        Self {
            order: Vec::new(),
            wins: HashMap::new(),
        }
    }

    fn add(&mut self, hwnd: isize, w: FakePopWin) {
        self.order.push(hwnd);
        self.wins.insert(hwnd, w);
    }
}

impl SistemaPopups for FakePopupSys {
    fn enum_windows(&self) -> Vec<isize> {
        self.order.clone()
    }
    fn is_window_visible(&self, hwnd: isize) -> bool {
        self.wins.get(&hwnd).is_some_and(|w| w.visible)
    }
    fn is_iconic(&self, hwnd: isize) -> bool {
        self.wins.get(&hwnd).is_some_and(|w| w.iconic)
    }
    fn is_cloaked(&self, hwnd: isize) -> bool {
        self.wins.get(&hwnd).is_some_and(|w| w.cloaked)
    }
    fn window_rect(&self, hwnd: isize) -> Option<Rect> {
        self.wins.get(&hwnd).and_then(|w| w.rect)
    }
    fn class_name(&self, hwnd: isize) -> String {
        self.wins
            .get(&hwnd)
            .map(|w| w.cls.clone())
            .unwrap_or_default()
    }
    fn owner(&self, hwnd: isize) -> isize {
        self.wins.get(&hwnd).map_or(0, |w| w.owner)
    }
    fn pid(&self, hwnd: isize) -> u32 {
        self.wins.get(&hwnd).map_or(0, |w| w.pid)
    }
}

#[test]
fn menus_and_owned_windows_of_the_target() {
    let mk = |pid: u32, cls: &str, owner: isize| FakePopWin {
        pid,
        cls: cls.to_owned(),
        owner,
        visible: true,
        iconic: false,
        cloaked: false,
        rect: Some(rect(0, 0, 200, 100)),
    };
    let mut sys = FakePopupSys::new();
    sys.add(10, mk(50, "#32768", 0)); // menu do mesmo processo
    sys.add(11, mk(60, "#32768", 0)); // menu de outro programa
    sys.add(12, mk(50, "#32770", 20)); // diálogo
    sys.add(13, mk(50, "#32770", 12)); // diálogo do diálogo
    let mut w14 = mk(50, "", 20);
    w14.visible = false;
    sys.add(14, w14);
    let mut w15 = mk(50, "", 20);
    w15.rect = None;
    sys.add(15, w15);
    let mut w16 = mk(50, "", 20);
    w16.cloaked = true;
    sys.add(16, w16);
    sys.add(17, mk(50, "", 0)); // outra janela do mesmo programa
    sys.add(20, mk(50, "", 0));

    assert_eq!(popups_for_with(&sys, 20), vec![10, 12, 13]);
    assert_eq!(popups_for_with(&sys, 0), Vec::<isize>::new());
}

// ---------------------------------------------------------------------------
// Testes portados de test_windows.py::Tabs
// ---------------------------------------------------------------------------

#[test]
fn reads_tab_items_and_never_enters_the_page() {
    let page_tab = FakeNode::new(TAB_ITEM, "aba dentro da página", AREA);
    let page = FakeNode::new(DOCUMENT, "página", AREA);
    page.borrow_mut().children.push(page_tab);

    let grouped = FakeNode::new(GROUP, "", AREA);
    grouped
        .borrow_mut()
        .children
        .push(FakeNode::new(TAB_ITEM, "Agrupada", AREA));

    let first = FakeNode::new(TAB_ITEM, "Primeira", AREA);
    first.borrow_mut().selected = true;
    first.borrow_mut().runtime_id = vec![1, 2];
    first
        .borrow_mut()
        .children
        .push(FakeNode::new(BUTTON, "Fechar", AREA));

    let strip = FakeNode::new(TAB, "", AREA);
    strip.borrow_mut().children = vec![
        first.clone(),
        FakeNode::new(TAB_ITEM, "Segunda", AREA),
        grouped,
    ];
    let wrap = FakeNode::new(PANE, "", AREA);
    wrap.borrow_mut().children.push(strip);
    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children = vec![page.clone(), wrap];

    let insp = inspector_with(Some(1000));
    insp.backend().set_root(5, root);

    let (items, complete) = insp.tab_items(5, insp.backend().now() + Duration::from_secs(5));
    assert!(complete);
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, vec!["Primeira", "Segunda", "Agrupada"]);
    assert!(items[0].selected);
    assert!(!items[1].selected);
    assert_eq!(items[0].runtime_id, vec![1, 2]);
    assert_eq!(page.borrow().expanded, 0);
    assert_eq!(first.borrow().expanded, 0);
    // TransactionTimeout restaurado após tab_items.
    assert_eq!(insp.backend().get_transaction_timeout(), Some(1000));
}

#[test]
fn deadline_marks_the_scan_as_incomplete() {
    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut()
        .children
        .push(FakeNode::new(PANE, "", AREA));
    let insp = inspector_with(Some(1000));
    insp.backend().set_root(5, root);
    let past = insp.backend().now() - Duration::from_secs(1);
    let (items, complete) = insp.tab_items(5, past);
    assert!(items.is_empty() && !complete);
}

#[test]
fn select_point_and_focus() {
    let el = FakeNode::new(TAB_ITEM, "x", rect(10, 20, 110, 60));
    let off = FakeNode::new(TAB_ITEM, "off", AREA);
    off.borrow_mut().offscreen = true;

    let insp = inspector_with(Some(1000));
    assert!(!insp.element_selected(&el));
    assert!(insp.select_element(&el));
    assert!(insp.element_selected(&el));
    assert_eq!(insp.element_point(&el), Some((60, 40)));
    assert_eq!(insp.element_point(&off), None);
    assert!(insp.set_focus(9));
    assert_eq!(*insp.backend().focused.borrow(), vec![9]);
}

// ---------------------------------------------------------------------------
// Testes unitários de resolve_and_verify, inspect_focused e inspect_point
// ---------------------------------------------------------------------------

#[test]
fn resolve_and_verify_refreshes_and_rejects_invalid_states() {
    let btn = FakeNode::new(BUTTON, "Enviar", rect(100, 100, 200, 140));
    btn.borrow_mut().patterns = vec![Pattern::Invoke];
    btn.borrow_mut().native_hwnd = 7;
    btn.borrow_mut().runtime_id = vec![10, 20];

    let root = FakeNode::new(PANE, "", AREA);
    root.borrow_mut().children.push(btn.clone());

    let insp = inspector_with(Some(1000));
    insp.backend().set_root(7, root);
    let found = insp.inspect_area(7, AREA, None, Some(2000), None, &[]);
    assert_eq!(found.len(), 1);
    let id = found[0].element_id;

    // Ainda válido, com nome e posição atualizados.
    btn.borrow_mut().name = "Confirmar".to_owned();
    btn.borrow_mut().rect = Some(rect(120, 120, 220, 160));
    let refreshed = insp.resolve_and_verify(id, 7, AREA).unwrap();
    assert_eq!(refreshed.name, "Confirmar");
    assert_eq!(refreshed.rect, rect(120, 120, 220, 160));

    // Desabilitado -> None.
    btn.borrow_mut().enabled = false;
    assert!(insp.resolve_and_verify(id, 7, AREA).is_none());
    btn.borrow_mut().enabled = true;

    // Fora da tela -> None.
    btn.borrow_mut().offscreen = true;
    assert!(insp.resolve_and_verify(id, 7, AREA).is_none());
    btn.borrow_mut().offscreen = false;

    // Virou senha -> None.
    btn.borrow_mut().password = true;
    assert!(insp.resolve_and_verify(id, 7, AREA).is_none());
    btn.borrow_mut().password = false;

    // RuntimeId mudou -> None.
    btn.borrow_mut().runtime_id = vec![99, 99];
    assert!(insp.resolve_and_verify(id, 7, AREA).is_none());
    btn.borrow_mut().runtime_id = vec![10, 20];

    // Outro processo -> None.
    btn.borrow_mut().native_hwnd = 999;
    assert!(insp.resolve_and_verify(id, 7, AREA).is_none());
    btn.borrow_mut().native_hwnd = 7;

    // Centro fora da caixa -> None.
    assert!(
        insp.resolve_and_verify(id, 7, rect(0, 0, 150, 150))
            .is_none()
    );

    // ID desconhecido -> None.
    assert!(insp.resolve_and_verify(999, 7, AREA).is_none());
}

#[test]
fn inspect_focused_password_editable_and_process_check() {
    let insp = inspector_with(Some(1000));

    // Campo editável normal.
    let edit = FakeNode::new(EDIT, "Busca", rect(10, 10, 200, 40));
    edit.borrow_mut().patterns = vec![Pattern::Value { readonly: false }];
    edit.borrow_mut().native_hwnd = 70;
    edit.borrow_mut().runtime_id = vec![7, 1];
    *insp.backend().focused_el.borrow_mut() = Ok(Some(edit.clone()));
    insp.backend().same_proc.borrow_mut().insert((7, 70), true);

    let f = insp.inspect_focused(Some(7));
    assert_eq!(
        insp.backend().conferencias.get(),
        1,
        "uma ida só por conferência"
    );
    assert_eq!(insp.backend().get_transaction_timeout(), Some(1000));
    assert!(f.available);
    assert!(f.focused);
    assert!(!f.is_password);
    assert!(f.is_editable);
    assert!(f.is_enabled);
    assert_eq!(f.role, "Edit");
    assert_eq!(f.name, "Busca");
    assert_eq!(f.runtime_id, vec![7, 1]);

    // Campo somente leitura -> não editável.
    edit.borrow_mut().patterns = vec![Pattern::Value { readonly: true }];
    assert!(!insp.inspect_focused(Some(7)).is_editable);

    // Outro processo -> focused = false.
    insp.backend().same_proc.borrow_mut().insert((7, 70), false);
    assert!(!insp.inspect_focused(Some(7)).focused);

    // Campo de senha: nome vazio, não lê nome nem padrões.
    let pw = FakeNode::new(EDIT, "SenhaSecreta", rect(10, 10, 200, 40));
    pw.borrow_mut().password = true;
    pw.borrow_mut().patterns = vec![Pattern::Value { readonly: false }];
    *insp.backend().focused_el.borrow_mut() = Ok(Some(pw.clone()));
    let fpw = insp.inspect_focused(None);
    assert!(fpw.available);
    assert!(fpw.is_password);
    assert_eq!(fpw.name, "");

    // Erro na chamada -> available = false.
    *insp.backend().focused_el.borrow_mut() = Err(UiaError::Timeout);
    assert!(!insp.inspect_focused(None).available);
}

#[test]
fn inspect_point_password_and_normal() {
    let insp = inspector_with(Some(1000));

    let btn = FakeNode::new(BUTTON, "Comprar", rect(10, 10, 100, 40));
    *insp.backend().point_el.borrow_mut() = Ok(Some(btn));
    let p = insp.inspect_point(50, 25);
    assert!(p.available);
    assert!(!p.is_password);
    assert!(p.is_enabled);
    assert_eq!(p.role, "Button");
    assert_eq!(p.name, "Comprar");

    let pw = FakeNode::new(EDIT, "PinSecreto", rect(10, 10, 100, 40));
    pw.borrow_mut().password = true;
    *insp.backend().point_el.borrow_mut() = Ok(Some(pw.clone()));
    let ppw = insp.inspect_point(50, 25);
    assert!(ppw.available);
    assert!(ppw.is_password);
    assert_eq!(ppw.name, "");

    *insp.backend().point_el.borrow_mut() = Ok(None);
    let pnone = insp.inspect_point(50, 25);
    assert!(pnone.available);
    assert_eq!(pnone.role, "");

    *insp.backend().point_el.borrow_mut() = Err(UiaError::Other);
    assert!(!insp.inspect_point(50, 25).available);
}

// ---------------------------------------------------------------------------
// Janela real Win32 em thread própria (sem foco, visível <= 2 s)
// ---------------------------------------------------------------------------

const WM_FREEZE: u32 = WM_APP + 1;
const WM_LISTA: u32 = WM_APP + 2;
static REAL_WIN_LOCK: Mutex<()> = Mutex::new(());

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

extern "system" fn test_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_FREEZE => {
            let ms = wparam.0 as u64;
            thread::sleep(Duration::from_millis(ms));
            LRESULT(0)
        }
        WM_LISTA => {
            criar_lista_classica(hwnd, wparam.0);
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: fecha a janela de teste pertencente a esta thread.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: encerra o laço de mensagens desta thread de teste.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            // SAFETY: delega demais mensagens ao procedimento padrão.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

/// Lista em modo detalhes, como a de muitos programas antigos, cobrindo a janela de teste.
fn criar_lista_classica(pai: HWND, itens: usize) {
    // SAFETY: roda na thread dona da janela; os textos vivem durante cada `SendMessageW`.
    unsafe {
        let lista = CreateWindowExW(
            Default::default(),
            WC_LISTVIEWW,
            PCWSTR::null(),
            WS_CHILD
                | WS_VISIBLE
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(LVS_REPORT),
            0,
            0,
            460,
            320,
            Some(pai),
            None,
            None,
            None,
        )
        .unwrap();
        let mut texto = to_wide("Item");
        for coluna in 0..3 {
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH,
                cx: 120,
                pszText: PWSTR(texto.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(
                lista,
                LVM_INSERTCOLUMNW,
                Some(WPARAM(coluna)),
                Some(LPARAM((&col as *const LVCOLUMNW) as isize)),
            );
        }
        for i in 0..itens {
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: i as i32,
                pszText: PWSTR(texto.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(
                lista,
                LVM_INSERTITEMW,
                Some(WPARAM(0)),
                Some(LPARAM((&item as *const LVITEMW) as isize)),
            );
        }
    }
}

struct JanelaTesteInfo {
    hwnd: isize,
    btn_hwnd: isize,
    rect: Rect,
}

struct JanelaTeste {
    info: JanelaTesteInfo,
    handle: Option<thread::JoinHandle<()>>,
}

impl JanelaTeste {
    fn criar(x: i32, y: i32) -> Self {
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            // SAFETY: cria janela Win32 isolada com controles padrão nesta thread dedicada.
            unsafe {
                let icc = INITCOMMONCONTROLSEX {
                    dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                    dwICC: ICC_TAB_CLASSES | ICC_LISTVIEW_CLASSES,
                };
                let _ = InitCommonControlsEx(&icc);

                let hinst = GetModuleHandleW(None).unwrap();
                let cls_name = to_wide(&format!(
                    "NoclipUiaTestWnd_{}_{:?}",
                    std::process::id(),
                    thread::current().id()
                ));
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(test_wndproc),
                    hInstance: hinst.into(),
                    lpszClassName: PCWSTR(cls_name.as_ptr()),
                    ..Default::default()
                };
                let _ = RegisterClassW(&wc);

                let titulo = to_wide("NoclipUiaTest");
                let hwnd = CreateWindowExW(
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    PCWSTR(cls_name.as_ptr()),
                    PCWSTR(titulo.as_ptr()),
                    WS_POPUP | WS_BORDER,
                    x,
                    y,
                    460,
                    320,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();

                let cls_btn = to_wide("BUTTON");
                let txt_btn = to_wide("BotaoTeste");
                let btn = CreateWindowExW(
                    Default::default(),
                    PCWSTR(cls_btn.as_ptr()),
                    PCWSTR(txt_btn.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    20,
                    20,
                    120,
                    32,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();

                let txt_chk = to_wide("CaixaTeste");
                let _chk = CreateWindowExW(
                    Default::default(),
                    PCWSTR(cls_btn.as_ptr()),
                    PCWSTR(txt_chk.as_ptr()),
                    WS_CHILD
                        | WS_VISIBLE
                        | WS_TABSTOP
                        | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                            BS_AUTOCHECKBOX as u32,
                        ),
                    160,
                    20,
                    120,
                    32,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();

                let cls_edit = to_wide("EDIT");
                let txt_edit = to_wide("");
                let edit = CreateWindowExW(
                    Default::default(),
                    PCWSTR(cls_edit.as_ptr()),
                    PCWSTR(txt_edit.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP,
                    20,
                    70,
                    200,
                    28,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();
                let segredo_edit = to_wide("VALOR_PRIVADO_NAO_EXPOR_987");
                let _ = SetWindowTextW(edit, PCWSTR(segredo_edit.as_ptr()));

                let pw = CreateWindowExW(
                    Default::default(),
                    PCWSTR(cls_edit.as_ptr()),
                    PCWSTR(txt_edit.as_ptr()),
                    WS_CHILD
                        | WS_VISIBLE
                        | WS_BORDER
                        | WS_TABSTOP
                        | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_PASSWORD as u32),
                    240,
                    70,
                    180,
                    28,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();
                let segredo_pw = to_wide("SENHA_SECRETA_NAO_EXPOR_654");
                let _ = SetWindowTextW(pw, PCWSTR(segredo_pw.as_ptr()));

                let cls_combo = to_wide("COMBOBOX");
                let _combo = CreateWindowExW(
                    Default::default(),
                    PCWSTR(cls_combo.as_ptr()),
                    PCWSTR(txt_edit.as_ptr()),
                    WS_CHILD
                        | WS_VISIBLE
                        | WS_TABSTOP
                        | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                            CBS_DROPDOWNLIST as u32,
                        ),
                    20,
                    115,
                    180,
                    120,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();

                let tab = CreateWindowExW(
                    Default::default(),
                    WC_TABCONTROLW,
                    PCWSTR(txt_edit.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    20,
                    165,
                    400,
                    120,
                    Some(hwnd),
                    None,
                    Some(hinst.into()),
                    None,
                )
                .unwrap();

                for (idx, nome) in ["Aba Um", "Aba Dois", "Aba Três"].iter().enumerate() {
                    let mut wnome = to_wide(nome);
                    let item = TCITEMW {
                        mask: TCIF_TEXT,
                        pszText: PWSTR(wnome.as_mut_ptr()),
                        ..Default::default()
                    };
                    let _ = SendMessageW(
                        tab,
                        TCM_INSERTITEMW,
                        Some(WPARAM(idx)),
                        Some(LPARAM((&item as *const TCITEMW) as isize)),
                    );
                }

                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);

                let _ = tx.send(JanelaTesteInfo {
                    hwnd: hwnd.0 as isize,
                    btn_hwnd: btn.0 as isize,
                    rect: Rect {
                        left: r.left,
                        top: r.top,
                        right: r.right,
                        bottom: r.bottom,
                    },
                });

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });

        let info = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        // Garante que o laço de mensagens da thread da janela já está atendendo antes de ler via UIA.
        // SAFETY: `SendMessageW(WM_NULL)` apenas sincroniza com o laço de mensagens da janela de teste.
        let _ = unsafe {
            SendMessageW(
                HWND(info.hwnd as *mut c_void),
                windows::Win32::UI::WindowsAndMessaging::WM_NULL,
                Some(WPARAM(0)),
                Some(LPARAM(0)),
            )
        };
        Self {
            info,
            handle: Some(handle),
        }
    }
}

impl Drop for JanelaTeste {
    fn drop(&mut self) {
        // SAFETY: solicita fechamento da janela de teste pelo seu HWND.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.info.hwnd as *mut c_void)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            )
        };
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[test]
fn real_window_controls_privacy_resolve_and_tabs() {
    let _guard = REAL_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let foco = VigiaFoco::nova();
    let win = JanelaTeste::criar(40, 40);
    let inicio_visivel = Instant::now();

    let insp = UIInspector::new(Config::default());
    assert!(insp.available());

    let found = insp.inspect_area(win.info.hwnd, win.info.rect, None, Some(1000), None, &[]);
    assert!(
        insp.password_seen(),
        "campo de senha deve marcar password_seen"
    );

    // Verifica papéis e nomes esperados.
    let btn = found
        .iter()
        .find(|e| e.role == "Button" && e.name == "BotaoTeste")
        .expect("botão BotaoTeste deve ser encontrado");
    let chk = found
        .iter()
        .find(|e| e.role == "CheckBox" && e.name == "CaixaTeste")
        .expect("caixa CaixaTeste deve ser encontrada");
    let edits: Vec<_> = found.iter().filter(|e| e.role == "Edit").collect();
    assert_eq!(
        edits.len(),
        1,
        "apenas o campo comum deve aparecer; campo de senha deve estar ausente"
    );
    assert!(
        found.iter().any(|e| e.role == "ComboBox"),
        "lista suspensa deve ser encontrada"
    );

    // Retângulos dentro da janela.
    for el in [btn, chk, edits[0]] {
        assert!(el.rect.left >= win.info.rect.left && el.rect.right <= win.info.rect.right);
        assert!(el.rect.top >= win.info.rect.top && el.rect.bottom <= win.info.rect.bottom);
    }

    // Privacidade: nem texto digitado no campo comum nem a senha aparecem em lugar nenhum.
    let dump = insp.compact_list(&found, None);
    for segredo in ["VALOR_PRIVADO_NAO_EXPOR_987", "SENHA_SECRETA_NAO_EXPOR_654"] {
        assert!(!dump.contains(segredo), "segredo vazou em compact_list");
        assert!(
            found.iter().all(|e| !e.name.contains(segredo)),
            "segredo vazou em UIElement.name"
        );
    }

    // resolve_and_verify: vivo -> Some; desabilitado -> None; reabilitado -> Some; escondido -> None.
    assert!(
        insp.resolve_and_verify(btn.element_id, win.info.hwnd, win.info.rect)
            .is_some()
    );
    let btn_hwnd = HWND(win.info.btn_hwnd as *mut c_void);
    // SAFETY: desabilita/reabilita/esconde o botão da nossa própria janela de teste.
    unsafe {
        let _ = EnableWindow(btn_hwnd, false);
    }
    assert!(
        insp.resolve_and_verify(btn.element_id, win.info.hwnd, win.info.rect)
            .is_none()
    );
    // SAFETY: reabilita o botão da nossa própria janela de teste.
    unsafe {
        let _ = EnableWindow(btn_hwnd, true);
    }
    assert!(
        insp.resolve_and_verify(btn.element_id, win.info.hwnd, win.info.rect)
            .is_some()
    );
    // SAFETY: esconde o botão da nossa própria janela de teste.
    unsafe {
        let _ = ShowWindow(btn_hwnd, SW_HIDE);
    }
    let after_hide = insp.resolve_and_verify(btn.element_id, win.info.hwnd, win.info.rect);
    assert!(
        after_hide.is_none(),
        "esperava None após esconder botão, veio: {after_hide:?}"
    );

    // Conferência no ponto: só quando a nossa janela é mesmo a que está ali.
    let no_ponto = |x: i32, y: i32| {
        let (x, y) = (win.info.rect.left + x, win.info.rect.top + y);
        // SAFETY: consultas somente leitura da janela sob o ponto e da raiz dela.
        let raiz = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        (raiz.0 as isize == win.info.hwnd).then(|| insp.inspect_point(x, y))
    };
    match (no_ponto(180, 36), no_ponto(300, 84)) {
        (Some(caixa), Some(senha)) => {
            assert_eq!(
                (caixa.role.as_str(), caixa.name.as_str()),
                ("CheckBox", "CaixaTeste")
            );
            assert!(caixa.available && caixa.is_enabled && !caixa.is_password);
            assert!(senha.available && senha.is_password);
            assert_eq!(senha.name, "");
        }
        _ => eprintln!("[ponto] outra janela cobria a de teste: conferência no ponto não provada"),
    }

    // Abas lidas via tab_items.
    let (tabs, complete) = insp.tab_items(win.info.hwnd, Instant::now() + Duration::from_secs(1));
    assert!(complete);
    let tab_names: Vec<&str> = tabs.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(tab_names, vec!["Aba Um", "Aba Dois", "Aba Três"]);

    // Fecha a janela de teste antes de conferir o tempo visível.
    drop(win);
    assert!(
        inicio_visivel.elapsed() < Duration::from_secs(2),
        "janela de teste ficou visível por mais de 2 s"
    );

    foco.conferir();
}

/// O PC pode engasgar no meio de uma medição: o prazo precisa valer em uma de três rodadas. O resto
/// é exigido em todas.
fn dentro_do_prazo(rodada: impl Fn() -> Result<(), String>) {
    let mut erros = Vec::new();
    for _ in 0..3 {
        match rodada() {
            Ok(()) => return,
            Err(erro) => {
                eprintln!("[prazo] {erro}");
                erros.push(erro);
            }
        }
    }
    panic!("fora do prazo nas três rodadas: {erros:?}");
}

fn conferir_prazo(nome: &str, tempo: Duration, limite_ms: u64) -> Result<(), String> {
    if tempo < Duration::from_millis(limite_ms) {
        Ok(())
    } else {
        Err(format!("{nome} demorou {tempo:?}"))
    }
}

#[test]
fn real_hung_window_bounded_timeouts() {
    dentro_do_prazo(ler_janela_travada);
}

fn ler_janela_travada() -> Result<(), String> {
    let _guard = REAL_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: consulta passiva da janela em primeiro plano.
    let fg_before = unsafe { GetForegroundWindow() }.0 as isize;
    let win = JanelaTeste::criar(-3200, 40);

    // Lê um elemento válido antes de travar a janela para testar resolve_and_verify.
    let insp_resolve = UIInspector::new(Config::default());
    let pre = insp_resolve.inspect_area(win.info.hwnd, win.info.rect, None, Some(1000), None, &[]);
    let btn_id = pre
        .iter()
        .find(|e| e.role == "Button" && e.name == "BotaoTeste")
        .expect("botão deve existir antes de travar")
        .element_id;

    // Trava a thread da janela por 4,5 s, mais do que todas as leituras abaixo somadas.
    // SAFETY: envia mensagem customizada para a nossa janela de teste.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(win.info.hwnd as *mut c_void)),
            WM_FREEZE,
            WPARAM(4500),
            LPARAM(0),
        )
    };
    thread::sleep(Duration::from_millis(80));

    // 1) inspect_area com 400 ms
    let insp_area = UIInspector::new(Config::default());
    let t0 = Instant::now();
    let res_area = insp_area.inspect_area(win.info.hwnd, win.info.rect, None, Some(400), None, &[]);
    let dt_area = t0.elapsed();

    // 2) tab_items com 250 ms (em outro inspector para não bater no cooldown busy_until)
    let insp_tabs = UIInspector::new(Config::default());
    let t1 = Instant::now();
    let (res_tabs, tabs_complete) =
        insp_tabs.tab_items(win.info.hwnd, Instant::now() + Duration::from_millis(250));
    let dt_tabs = t1.elapsed();

    // 3) inspect_point sobre a janela travada
    let cx = (win.info.rect.left + win.info.rect.right) / 2;
    let cy = (win.info.rect.top + win.info.rect.bottom) / 2;
    let insp_pt = UIInspector::new(Config::default());
    let t2 = Instant::now();
    let res_pt = insp_pt.inspect_point(cx, cy);
    let dt_pt = t2.elapsed();

    // 4) resolve_and_verify no botão lido antes de travar
    let t3 = Instant::now();
    let res_rv = insp_resolve.resolve_and_verify(btn_id, win.info.hwnd, win.info.rect);
    let dt_rv = t3.elapsed();
    // Enquanto a primeira não volta, perguntar de novo não espera nem abre outra thread.
    let t4 = Instant::now();
    let de_novo = insp_resolve.resolve_and_verify(btn_id, win.info.hwnd, win.info.rect);
    let dt_de_novo = t4.elapsed();

    // Sem isto, uma leitura feita depois da trava passaria por prova.
    // SAFETY: `WM_NULL` com prazo curto só pergunta se a janela de teste atende.
    let atende = unsafe {
        SendMessageTimeoutW(
            HWND(win.info.hwnd as *mut c_void),
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            20,
            None,
        )
    };
    eprintln!(
        "[janela_travada] inspect_area(400ms)={}ms (n={}, pw={}) | tab_items(250ms)={}ms (n={}, ok={}) | inspect_point={}ms | resolve_and_verify={}ms",
        dt_area.as_millis(),
        res_area.len(),
        insp_area.password_seen(),
        dt_tabs.as_millis(),
        res_tabs.len(),
        tabs_complete,
        dt_pt.as_millis(),
        dt_rv.as_millis(),
    );

    if atende.0 != 0 {
        return Err("a janela destravou antes do fim das leituras".to_owned());
    }
    assert!(insp_area.password_seen() && !tabs_complete);
    assert!(!res_pt.available || res_pt.is_password);
    assert!(res_rv.is_none() && de_novo.is_none());
    conferir_prazo("inspect_area", dt_area, 600)?;
    conferir_prazo("tab_items", dt_tabs, 600)?;
    conferir_prazo("inspect_point", dt_pt, 600)?;
    conferir_prazo("resolve_and_verify", dt_rv, 600)?;
    conferir_prazo("resolve_and_verify de novo", dt_de_novo, 100)?;

    let test_hwnd = win.info.hwnd;
    // SAFETY: consulta passiva da janela em primeiro plano antes de fechar a janela travada.
    let fg_mid = unsafe { GetForegroundWindow() }.0 as isize;
    assert_ne!(fg_mid, test_hwnd, "janela travada de teste roubou foco");
    let _ = fg_before;
    drop(win);
    Ok(())
}

#[test]
fn classic_list_does_not_hold_the_reading() {
    dentro_do_prazo(ler_lista_classica);
}

fn ler_lista_classica() -> Result<(), String> {
    let _guard = REAL_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let win = JanelaTeste::criar(-3200, 40);
    // SAFETY: mensagem própria, atendida pela thread da nossa janela de teste.
    unsafe {
        SendMessageW(
            HWND(win.info.hwnd as *mut c_void),
            WM_LISTA,
            Some(WPARAM(3000)),
            Some(LPARAM(0)),
        );
    }
    let insp = UIInspector::new(Config::default());
    let ler = || {
        let inicio = Instant::now();
        let achados = insp.inspect_area(win.info.hwnd, win.info.rect, None, Some(400), None, &[]);
        (achados.len(), inicio.elapsed())
    };

    let (achados, tempo) = ler();
    eprintln!(
        "[lista_classica] {} ms, {achados} controles",
        tempo.as_millis()
    );
    assert_eq!(achados, 0);
    assert!(insp.password_seen());
    conferir_prazo("lista clássica", tempo, 600)?;

    // Passado 1 s, a leitura antiga ainda corre: não empilha outra.
    thread::sleep(Duration::from_millis(1050));
    let (_, tempo) = ler();
    eprintln!("[lista_classica] segunda: {} ms", tempo.as_millis());
    conferir_prazo("lista clássica", tempo, 600)?;

    drop(win);
    assert!(insp.esperar_leituras(Duration::from_secs(20)));
    Ok(())
}

/// Desligar o COM do processo enquanto uma janela nossa ainda responde a uma leitura derruba o
/// programa: o último `UIInspector` a sair não pode levar o COM junto.
#[test]
fn com_do_processo_continua_depois_do_ultimo_leitor() {
    let _guard = REAL_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    drop(UIInspector::new(Config::default()));
    let (mut tipo, mut detalhe) = (APTTYPE::default(), APTTYPEQUALIFIER::default());
    // SAFETY: consulta passiva; os dois ponteiros de saída são válidos.
    unsafe { CoGetApartmentType(&mut tipo, &mut detalhe) }.expect("COM do processo ligado");
    assert_eq!(detalhe, APTTYPEQUALIFIER_IMPLICIT_MTA);
}

fn proc_stats() -> (usize, u32) {
    let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
    let mut handles = 0u32;
    // SAFETY: consulta passiva de memória privada e contagem de handles do próprio processo.
    unsafe {
        let proc = GetCurrentProcess();
        let _ = GetProcessMemoryInfo(
            proc,
            (&mut pmc as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        );
        let _ = GetProcessHandleCount(proc, &mut handles);
    }
    (pmc.PrivateUsage, handles)
}

#[test]
fn no_leak_300_reads() {
    let _guard = REAL_WIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let win = JanelaTeste::criar(-3200, 400);
    let insp = UIInspector::new(Config::default());
    assert!(insp.available());

    for _ in 0..100 {
        let found = insp.inspect_area(win.info.hwnd, win.info.rect, None, Some(1000), None, &[]);
        assert!(!found.is_empty());
    }
    let (mem_100, h_100) = proc_stats();

    for _ in 0..100 {
        let found = insp.inspect_area(win.info.hwnd, win.info.rect, None, Some(1000), None, &[]);
        assert!(!found.is_empty());
    }
    let (mem_200, h_200) = proc_stats();

    for _ in 0..100 {
        let found = insp.inspect_area(win.info.hwnd, win.info.rect, None, Some(1000), None, &[]);
        assert!(!found.is_empty());
    }
    let (mem_300, h_300) = proc_stats();

    drop(win);

    let delta_mem_12 = mem_200.saturating_sub(mem_100);
    let delta_mem_23 = mem_300.saturating_sub(mem_200);
    let delta_h_23 = h_300.saturating_sub(h_200);

    eprintln!(
        "[sem_vazamento] priv_bytes: 100={mem_100} 200={mem_200} 300={mem_300} (d12={delta_mem_12}, d23={delta_mem_23}) | handles: 100={h_100} 200={h_200} 300={h_300} (d23={delta_h_23})"
    );

    assert!(
        delta_mem_23 < 4 * 1024 * 1024,
        "crescimento de memória privada suspeito entre 200 e 300 leituras: {delta_mem_23} bytes"
    );
    assert!(
        delta_h_23 < 20,
        "crescimento de handles suspeito entre 200 e 300 leituras: {delta_h_23} handles"
    );
}
