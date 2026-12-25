#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use noclip_core::contrato::Rect;
use noclip_win::abas::{Abas, DEFAULT_TAB_MAX_MS, LeitorAbas};
use noclip_win::janelas::{ProcessCreation, ProcessIntegrity, SistemaJanelas, WindowManager};
use noclip_win::uia::TabElement;

const OWN_PID: u32 = 1000;
const CURRENT_TID: u32 = 4242;
const GA_ROOTOWNER: u32 = 3;

#[derive(Clone)]
struct FakeWin {
    hwnd: isize,
    pid: u32,
    tid: u32,
    title: String,
    cls: String,
    app: String,
    visible: bool,
    iconic: bool,
    enabled: bool,
    hung: bool,
    cloaked: bool,
    exstyle: u32,
    rect: Option<Rect>,
    owner: isize,
    popup: isize,
}

impl FakeWin {
    fn new(hwnd: isize, title: &str, app: &str) -> Self {
        Self {
            hwnd,
            pid: 2000 + hwnd as u32,
            tid: 100 + hwnd as u32,
            title: title.to_owned(),
            cls: "Chrome_WidgetWin_1".to_owned(),
            app: app.to_owned(),
            visible: true,
            iconic: false,
            enabled: true,
            hung: false,
            cloaked: false,
            exstyle: 0,
            rect: Some(Rect {
                left: 0,
                top: 0,
                right: 800,
                bottom: 600,
            }),
            owner: 0,
            popup: 0,
        }
    }
}

struct FakeState {
    windows: HashMap<isize, FakeWin>,
    order: Vec<isize>,
    foreground: isize,
}

impl FakeState {
    fn new() -> Self {
        Self {
            windows: HashMap::new(),
            order: Vec::new(),
            foreground: 0,
        }
    }

    fn add(&mut self, win: FakeWin) {
        let hwnd = win.hwnd;
        self.windows.insert(hwnd, win);
        if !self.order.contains(&hwnd) {
            self.order.push(hwnd);
        }
    }
}

#[derive(Clone)]
struct FakeWindows {
    st: Arc<Mutex<FakeState>>,
}

impl FakeWindows {
    fn new() -> Self {
        Self {
            st: Arc::new(Mutex::new(FakeState::new())),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut FakeState) -> R) -> R {
        let mut g = self.st.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut g)
    }
}

impl SistemaJanelas for FakeWindows {
    fn enum_windows(&self) -> Vec<isize> {
        self.with(|s| {
            s.order
                .iter()
                .copied()
                .filter(|h| s.windows.contains_key(h))
                .collect()
        })
    }

    fn enum_child_windows(&self, _hwnd: isize) -> Vec<isize> {
        Vec::new()
    }

    fn is_window(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.contains_key(&hwnd))
    }

    fn is_window_visible(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.get(&hwnd).is_some_and(|w| w.visible))
    }

    fn is_iconic(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.get(&hwnd).is_some_and(|w| w.iconic))
    }

    fn is_window_enabled(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.get(&hwnd).is_some_and(|w| w.enabled))
    }

    fn is_hung_app_window(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.get(&hwnd).is_some_and(|w| w.hung))
    }

    fn ex_style(&self, hwnd: isize) -> u32 {
        self.with(|s| s.windows.get(&hwnd).map_or(0, |w| w.exstyle))
    }

    fn is_cloaked(&self, hwnd: isize) -> bool {
        self.with(|s| s.windows.get(&hwnd).is_some_and(|w| w.cloaked))
    }

    fn window_text(&self, hwnd: isize) -> String {
        self.with(|s| {
            s.windows
                .get(&hwnd)
                .map(|w| w.title.clone())
                .unwrap_or_default()
        })
    }

    fn window_class(&self, hwnd: isize) -> String {
        self.with(|s| {
            s.windows
                .get(&hwnd)
                .map(|w| w.cls.clone())
                .unwrap_or_default()
        })
    }

    fn pid(&self, hwnd: isize) -> u32 {
        self.with(|s| s.windows.get(&hwnd).map_or(0, |w| w.pid))
    }

    fn thread_id(&self, hwnd: isize) -> u32 {
        self.with(|s| s.windows.get(&hwnd).map_or(0, |w| w.tid))
    }

    fn current_thread_id(&self) -> u32 {
        CURRENT_TID
    }

    fn app_name(&self, pid: u32) -> Option<String> {
        self.with(|s| {
            s.windows
                .values()
                .find(|w| w.pid == pid)
                .map(|w| w.app.clone())
        })
    }

    fn frame_rect(&self, hwnd: isize) -> Option<Rect> {
        self.with(|s| s.windows.get(&hwnd).and_then(|w| w.rect))
    }

    fn foreground_window(&self) -> isize {
        self.with(|s| s.foreground)
    }

    fn ancestor(&self, hwnd: isize, flags: u32) -> isize {
        self.with(|s| {
            if flags == GA_ROOTOWNER {
                let mut cur = hwnd;
                while let Some(owner) = s.windows.get(&cur).map(|w| w.owner) {
                    if owner == 0 {
                        break;
                    }
                    cur = owner;
                }
                cur
            } else {
                hwnd
            }
        })
    }

    fn window_from_point(&self, _x: i32, _y: i32) -> isize {
        0
    }

    fn last_active_popup(&self, hwnd: isize) -> isize {
        self.with(|s| s.windows.get(&hwnd).map_or(0, |w| w.popup))
    }

    fn show_window(&self, hwnd: isize, cmd: i32) {
        self.with(|s| {
            if cmd == 9
                && let Some(w) = s.windows.get_mut(&hwnd)
            {
                w.iconic = false;
            }
        });
    }

    fn peek_message(&self) {}

    fn attach_thread_input(&self, _a: u32, _b: u32, _attach: bool) -> bool {
        true
    }

    fn bring_window_to_top(&self, _hwnd: isize) -> bool {
        true
    }

    fn set_foreground_window(&self, hwnd: isize) -> bool {
        self.with(|s| {
            s.foreground = hwnd;
            true
        })
    }

    fn own_integrity(&self) -> u32 {
        0x2000
    }

    fn process_creation(&self, pid: u32) -> ProcessCreation {
        ProcessCreation::Running(1000 + u64::from(pid))
    }

    fn process_integrity(&self, _pid: u32) -> ProcessIntegrity {
        ProcessIntegrity::Level(0x2000)
    }
}

#[derive(Clone)]
struct FakeTabNode {
    uid: u64,
    name: String,
    selected: bool,
    point: (i32, i32),
}

struct FakeTabsState {
    next_uid: u64,
    nodes: HashMap<u64, FakeTabNode>,
    windows: HashMap<isize, Vec<(u64, Vec<i32>)>>,
    complete: bool,
    scans: Vec<isize>,
    select_works: bool,
    stale: HashSet<u64>,
    focus_calls: Vec<isize>,
}

struct FakeTabs {
    st: RefCell<FakeTabsState>,
}

impl FakeTabs {
    fn new() -> Self {
        Self {
            st: RefCell::new(FakeTabsState {
                next_uid: 1,
                nodes: HashMap::new(),
                windows: HashMap::new(),
                complete: true,
                scans: Vec::new(),
                select_works: true,
                stale: HashSet::new(),
                focus_calls: Vec::new(),
            }),
        }
    }

    fn tab(
        &self,
        hwnd: isize,
        name: &str,
        runtime_id: Vec<i32>,
        selected: bool,
        point: (i32, i32),
    ) -> u64 {
        let mut st = self.st.borrow_mut();
        let uid = st.next_uid;
        st.next_uid += 1;
        st.nodes.insert(
            uid,
            FakeTabNode {
                uid,
                name: name.to_owned(),
                selected,
                point,
            },
        );
        st.windows.entry(hwnd).or_default().push((uid, runtime_id));
        uid
    }

    fn replace_tab(
        &self,
        hwnd: isize,
        idx: usize,
        name: &str,
        runtime_id: Vec<i32>,
        selected: bool,
        point: (i32, i32),
    ) -> u64 {
        let mut st = self.st.borrow_mut();
        let uid = st.next_uid;
        st.next_uid += 1;
        st.nodes.insert(
            uid,
            FakeTabNode {
                uid,
                name: name.to_owned(),
                selected,
                point,
            },
        );
        st.windows.get_mut(&hwnd).unwrap()[idx] = (uid, runtime_id);
        uid
    }

    fn is_selected(&self, uid: u64) -> bool {
        self.st.borrow().nodes.get(&uid).is_some_and(|n| n.selected)
    }

    fn scans(&self) -> Vec<isize> {
        self.st.borrow().scans.clone()
    }
}

impl LeitorAbas for FakeTabs {
    type Elemento = u64;

    fn tab_items(&self, hwnd: isize, _deadline: Instant) -> (Vec<TabElement<u64>>, bool) {
        let mut st = self.st.borrow_mut();
        st.scans.push(hwnd);
        let list = st.windows.get(&hwnd).cloned().unwrap_or_default();
        let items = list
            .into_iter()
            .map(|(uid, rt)| {
                let n = &st.nodes[&uid];
                TabElement {
                    element: n.uid,
                    name: n.name.clone(),
                    selected: n.selected,
                    runtime_id: rt,
                }
            })
            .collect();
        (items, st.complete)
    }

    fn select_element(&self, element: &u64) -> bool {
        let mut st = self.st.borrow_mut();
        if st.stale.contains(element) {
            return false;
        }
        if st.select_works
            && let Some(n) = st.nodes.get_mut(element)
        {
            n.selected = true;
        }
        true
    }

    fn element_selected(&self, element: &u64) -> bool {
        self.st
            .borrow()
            .nodes
            .get(element)
            .is_some_and(|n| n.selected)
    }

    fn element_point(&self, element: &u64) -> Option<(i32, i32)> {
        let st = self.st.borrow();
        if st.stale.contains(element) {
            return None;
        }
        st.nodes.get(element).map(|n| n.point)
    }

    fn set_focus(&self, hwnd: isize) -> bool {
        self.st.borrow_mut().focus_calls.push(hwnd);
        true
    }
}

fn setup() -> (
    WindowManager<FakeWindows>,
    FakeWindows,
    FakeTabs,
    Abas<u64>,
    u64,
) {
    let fake = FakeWindows::new();
    fake.with(|s| {
        s.add(FakeWin::new(2, "A - Chrome", "chrome.exe"));
        s.add(FakeWin::new(3, "Editor", "notepad.exe"));
        s.add(FakeWin::new(4, "B - Edge", "msedge.exe"));
        s.foreground = 4;
    });
    let wm = WindowManager::with_backend(fake.clone(), OWN_PID);
    let tabs = FakeTabs::new();
    let _first = tabs.tab(2, "A", vec![1], true, (30, 20));
    let second = tabs.tab(2, "Outra", vec![2], false, (200, 20));
    tabs.tab(4, "B", vec![3], true, (30, 20));
    let abas = Abas::new();
    (wm, fake, tabs, abas, second)
}

#[test]
fn only_tab_apps_active_window_first() {
    let (wm, _, tabs, abas, _) = setup();
    let listed = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    let titles: Vec<&str> = listed.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, vec!["B", "A", "Outra"]);
    assert_eq!(tabs.scans(), vec![4, 2]);
    let actives: Vec<bool> = listed.iter().map(|t| t.active).collect();
    assert_eq!(actives, vec![true, true, false]);
    let ids: HashMap<isize, u32> = wm
        .list_windows()
        .into_iter()
        .map(|w| (w.hwnd, w.id))
        .collect();
    let wids: Vec<u32> = listed.iter().map(|t| t.window_id).collect();
    assert_eq!(wids, vec![ids[&4], ids[&2], ids[&2]]);
}

#[test]
fn cache_until_the_title_changes() {
    let (wm, fake, tabs, abas, _) = setup();
    let first = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    assert_eq!(
        abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false),
        first
    );
    assert_eq!(tabs.scans(), vec![4, 2]);

    fake.with(|s| {
        s.windows.get_mut(&2).unwrap().title = "Outra - Chrome".to_owned();
    });
    let _ = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    assert_eq!(tabs.scans(), vec![4, 2, 2]);
}

#[test]
fn named_tab_requires_fresh_complete_scan() {
    let (wm, _, tabs, abas, _) = setup();
    let _ = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    tabs.st.borrow_mut().complete = false;
    assert_eq!(
        abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, true),
        Vec::new()
    );
    assert_eq!(tabs.scans(), vec![4, 2, 4]);
}

#[test]
fn cache_expires_and_ids_follow_the_runtime_id() {
    let (wm, _, tabs, _, _) = setup();
    let abas = Abas::with_cache_ttl(Duration::ZERO);
    let before: HashMap<String, u32> = abas
        .list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)
        .into_iter()
        .map(|t| (t.title, t.id))
        .collect();
    tabs.st.borrow_mut().windows.get_mut(&2).unwrap().reverse();
    let after: HashMap<String, u32> = abas
        .list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)
        .into_iter()
        .map(|t| (t.title, t.id))
        .collect();
    assert_eq!(before, after);
    assert_eq!(tabs.scans().len(), 4);
}

#[test]
fn cut_off_scan_is_not_cached() {
    let (wm, _, tabs, abas, _) = setup();
    tabs.st.borrow_mut().complete = false;
    let _ = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    let _ = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    assert_eq!(tabs.scans(), vec![4, 2, 4, 2]);
}

#[test]
fn empty_scan_is_not_cached() {
    let (wm, _, tabs, abas, _) = setup();
    tabs.st.borrow_mut().windows.clear();
    assert!(
        abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)
            .is_empty()
    );
    tabs.tab(2, "Carregou", vec![9], false, (30, 20));
    let titles: Vec<String> = abas
        .list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)
        .into_iter()
        .map(|t| t.title)
        .collect();
    assert_eq!(titles, vec!["Carregou"]);
}

#[test]
fn no_budget_no_scan() {
    let (wm, _, tabs, abas, _) = setup();
    assert!(abas.list_tabs(&wm, &tabs, None, 0, false).is_empty());
    assert!(tabs.scans().is_empty());
}

#[test]
fn select_brings_the_window_and_selects() {
    let (wm, fake, tabs, abas, second) = setup();
    let tab = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)[2].clone();
    assert!(abas.select_tab(&wm, &tabs, tab.id));
    assert!(tabs.is_selected(second));
    assert_eq!(fake.with(|s| s.foreground), 2);
    let _ = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false);
    assert_eq!(tabs.scans().iter().filter(|&&h| h == 2).count(), 2);
}

#[test]
fn select_that_does_nothing_leaves_a_point_to_click() {
    let (wm, _, tabs, abas, _) = setup();
    let tab = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)[2].clone();
    tabs.st.borrow_mut().select_works = false;
    assert!(!abas.select_tab(&wm, &tabs, tab.id));
    assert_eq!(abas.tab_point(&wm, &tabs, tab.id), Some((200, 20)));
}

#[test]
fn stale_element_is_found_again() {
    let (wm, _, tabs, abas, second) = setup();
    let tab = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)[2].clone();
    tabs.st.borrow_mut().stale.insert(second);
    let fresh = tabs.replace_tab(2, 1, "Outra", vec![2], false, (260, 20));
    assert_eq!(abas.tab_point(&wm, &tabs, tab.id), Some((260, 20)));
    assert!(abas.select_tab(&wm, &tabs, tab.id));
    assert!(tabs.is_selected(fresh));
}

#[test]
fn unknown_or_minimized() {
    let (wm, fake, tabs, abas, _) = setup();
    assert!(!abas.select_tab(&wm, &tabs, 99));
    assert_eq!(abas.tab_point(&wm, &tabs, 99), None);
    let tab = abas.list_tabs(&wm, &tabs, None, DEFAULT_TAB_MAX_MS, false)[2].clone();
    fake.with(|s| {
        s.windows.get_mut(&2).unwrap().iconic = true;
    });
    assert_eq!(abas.tab_point(&wm, &tabs, tab.id), None);
}
