#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use noclip_core::contrato::Rect;
use noclip_win::janelas::{
    DEFAULT_FOCUS_TIMEOUT, ProcessCreation, ProcessIntegrity, SistemaJanelas, WindowManager,
};

const OWN_PID: u32 = 1000;
const CURRENT_TID: u32 = 4242;
const TOOL: u32 = 0x80;
const TOPMOST: u32 = 0x08;
const LAYERED: u32 = 0x0008_0000;
const TRANSPARENT: u32 = 0x20;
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
    children: Vec<isize>,
}

impl FakeWin {
    fn new(hwnd: isize, title: &str) -> Self {
        Self {
            hwnd,
            pid: 2000 + hwnd as u32,
            tid: 100 + hwnd as u32,
            title: title.to_owned(),
            cls: "Chrome_WidgetWin_1".to_owned(),
            app: "chrome.exe".to_owned(),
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
            children: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    ShowWindow(isize, i32),
    AttachThreadInput(u32, u32, bool),
    BringWindowToTop(isize),
    SetForegroundWindow(isize),
}

struct FakeState {
    windows: HashMap<isize, FakeWin>,
    order: Vec<isize>,
    foreground: isize,
    allow_foreground: bool,
    only_after_attach: bool,
    panic_on_bring_to_top: bool,
    calls: Vec<Call>,
    own_integrity: u32,
    process_creation: HashMap<u32, ProcessCreation>,
    process_integrity: HashMap<u32, ProcessIntegrity>,
    integrity_calls: HashMap<u32, usize>,
}

impl FakeState {
    fn new() -> Self {
        Self {
            windows: HashMap::new(),
            order: Vec::new(),
            foreground: 0,
            allow_foreground: true,
            only_after_attach: false,
            panic_on_bring_to_top: false,
            calls: Vec::new(),
            own_integrity: 0x2000,
            process_creation: HashMap::new(),
            process_integrity: HashMap::new(),
            integrity_calls: HashMap::new(),
        }
    }

    fn add(&mut self, win: FakeWin) {
        let hwnd = win.hwnd;
        let pid = win.pid;
        self.process_creation
            .entry(pid)
            .or_insert(ProcessCreation::Running(1000 + u64::from(pid)));
        self.process_integrity
            .entry(pid)
            .or_insert(ProcessIntegrity::Level(0x2000));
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
        let mut guard = self.st.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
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

    fn enum_child_windows(&self, hwnd: isize) -> Vec<isize> {
        self.with(|s| {
            s.windows
                .get(&hwnd)
                .map(|w| w.children.clone())
                .unwrap_or_default()
        })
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

    fn window_from_point(&self, x: i32, y: i32) -> isize {
        self.with(|s| {
            for &hwnd in &s.order {
                let Some(w) = s.windows.get(&hwnd) else {
                    continue;
                };
                if !w.visible || w.iconic || w.cloaked {
                    continue;
                }
                if let Some(r) = w.rect
                    && r.left <= x
                    && x < r.right
                    && r.top <= y
                    && y < r.bottom
                {
                    return hwnd;
                }
            }
            0
        })
    }

    fn last_active_popup(&self, hwnd: isize) -> isize {
        self.with(|s| s.windows.get(&hwnd).map_or(0, |w| w.popup))
    }

    fn show_window(&self, hwnd: isize, cmd: i32) {
        self.with(|s| {
            s.calls.push(Call::ShowWindow(hwnd, cmd));
            if cmd == 9
                && let Some(w) = s.windows.get_mut(&hwnd)
            {
                w.iconic = false;
            }
        });
    }

    fn peek_message(&self) {}

    fn attach_thread_input(&self, id_attach: u32, id_attach_to: u32, attach: bool) -> bool {
        self.with(|s| {
            s.calls
                .push(Call::AttachThreadInput(id_attach, id_attach_to, attach));
            true
        })
    }

    fn bring_window_to_top(&self, hwnd: isize) -> bool {
        let should_panic = self.with(|s| {
            s.calls.push(Call::BringWindowToTop(hwnd));
            s.panic_on_bring_to_top
        });
        if should_panic {
            panic!("falhou");
        }
        true
    }

    fn set_foreground_window(&self, hwnd: isize) -> bool {
        self.with(|s| {
            s.calls.push(Call::SetForegroundWindow(hwnd));
            if s.only_after_attach {
                let attached = s
                    .calls
                    .iter()
                    .any(|c| matches!(c, Call::AttachThreadInput(_, _, true)));
                if attached {
                    s.foreground = hwnd;
                }
                return false;
            }
            if s.allow_foreground {
                s.foreground = hwnd;
                true
            } else {
                false
            }
        })
    }

    fn own_integrity(&self) -> u32 {
        self.with(|s| s.own_integrity)
    }

    fn process_creation(&self, pid: u32) -> ProcessCreation {
        self.with(|s| {
            s.process_creation
                .get(&pid)
                .copied()
                .unwrap_or(ProcessCreation::Ended)
        })
    }

    fn process_integrity(&self, pid: u32) -> ProcessIntegrity {
        self.with(|s| {
            *s.integrity_calls.entry(pid).or_insert(0) += 1;
            s.process_integrity
                .get(&pid)
                .copied()
                .unwrap_or(ProcessIntegrity::Ended)
        })
    }
}

fn criar_wm() -> (WindowManager<FakeWindows>, FakeWindows) {
    let fake = FakeWindows::new();
    let wm = WindowManager::with_backend(fake.clone(), OWN_PID);
    (wm, fake)
}

fn setup_list_windows() -> (WindowManager<FakeWindows>, FakeWindows) {
    let (wm, fake) = criar_wm();
    fake.with(|s| {
        let mut w1 = FakeWin::new(1, "Noclip");
        w1.pid = OWN_PID;
        w1.exstyle = TOPMOST;
        s.add(w1);

        s.add(FakeWin::new(2, "Vídeo - Chrome"));

        let mut w3 = FakeWin::new(3, "Barra flutuante");
        w3.exstyle = TOOL;
        s.add(w3);

        let mut w4 = FakeWin::new(4, "Suspenso");
        w4.cloaked = true;
        s.add(w4);

        s.add(FakeWin::new(5, "   "));

        let mut w6 = FakeWin::new(6, "Invisível");
        w6.visible = false;
        s.add(w6);

        let mut w7 = FakeWin::new(7, "Documento");
        w7.iconic = true;
        w7.app = "winword.exe".to_owned();
        s.add(w7);

        let mut w8 = FakeWin::new(8, "Program Manager");
        w8.cls = "Progman".to_owned();
        w8.app = "explorer.exe".to_owned();
        s.add(w8);

        s.foreground = 2;
    });
    (wm, fake)
}

#[test]
fn list_windows_filters_order_and_flags() {
    let (wm, _) = setup_list_windows();
    let windows = wm.list_windows();
    let hwnds: Vec<isize> = windows.iter().map(|w| w.hwnd).collect();
    assert_eq!(hwnds, vec![2, 7]);
    let first = &windows[0];
    let second = &windows[1];
    assert_eq!(first.app, "chrome.exe");
    assert!(first.active);
    assert!(!first.minimized);
    assert_eq!(
        first.rect,
        Some(Rect {
            left: 0,
            top: 0,
            right: 800,
            bottom: 600
        })
    );
    assert!(!second.active);
    assert!(second.minimized);
    assert_eq!(second.rect, None);
}

#[test]
fn list_windows_ids_are_stable_and_pid_reuse_changes_id() {
    let (wm, fake) = setup_list_windows();
    let before: HashMap<isize, u32> = wm
        .list_windows()
        .into_iter()
        .map(|w| (w.hwnd, w.id))
        .collect();

    fake.with(|s| {
        s.order.retain(|&h| h != 7);
        s.order.insert(0, 7);
    });
    let after: HashMap<isize, u32> = wm
        .list_windows()
        .into_iter()
        .map(|w| (w.hwnd, w.id))
        .collect();
    assert_eq!(before, after);

    fake.with(|s| {
        s.windows.get_mut(&2).unwrap().pid = 4321;
    });
    let last_id = wm.list_windows().last().unwrap().id;
    assert!(!before.values().any(|&id| id == last_id));
}

#[test]
fn list_windows_get() {
    let (wm, fake) = setup_list_windows();
    let window = wm.list_windows()[0].clone();
    fake.with(|s| {
        s.windows.get_mut(&2).unwrap().title = "Novo título".to_owned();
    });
    assert_eq!(wm.get(window.id).unwrap().title, "Novo título");

    fake.with(|s| {
        s.windows.get_mut(&2).unwrap().visible = false;
    });
    assert!(wm.get(window.id).is_none());

    fake.with(|s| {
        s.windows.remove(&2);
    });
    assert!(wm.get(window.id).is_none());
    assert!(wm.get(999).is_none());
}

#[test]
fn list_windows_store_apps_report_the_real_process() {
    let (wm, fake) = setup_list_windows();
    fake.with(|s| {
        let mut w9 = FakeWin::new(9, "Calculadora");
        w9.app = "applicationframehost.exe".to_owned();
        w9.pid = 70;
        w9.children = vec![90];
        s.add(w9);

        let mut w90 = FakeWin::new(90, "");
        w90.app = "calculatorapp.exe".to_owned();
        w90.pid = 71;
        w90.visible = false;
        s.add(w90);
    });
    assert_eq!(wm.list_windows().last().unwrap().app, "calculatorapp.exe");
}

#[test]
fn list_windows_exclude_hwnd_and_pid() {
    let (wm, fake) = setup_list_windows();
    wm.exclude_hwnd(2);
    let hwnds: Vec<isize> = wm.list_windows().into_iter().map(|w| w.hwnd).collect();
    assert_eq!(hwnds, vec![7]);

    let pid7 = fake.with(|s| s.windows.get(&7).unwrap().pid);
    wm.exclude_pid(pid7);
    assert!(wm.list_windows().is_empty());
}

fn setup_foreground() -> (WindowManager<FakeWindows>, FakeWindows) {
    let (wm, fake) = criar_wm();
    fake.with(|s| {
        let mut w1 = FakeWin::new(1, "Noclip");
        w1.pid = OWN_PID;
        w1.exstyle = TOPMOST;
        s.add(w1);

        s.add(FakeWin::new(2, "Editor"));
        s.add(FakeWin::new(3, "Navegador"));

        let mut w8 = FakeWin::new(8, "Program Manager");
        w8.cls = "Progman".to_owned();
        w8.app = "explorer.exe".to_owned();
        s.add(w8);

        let mut w9 = FakeWin::new(9, "");
        w9.cls = "Shell_TrayWnd".to_owned();
        w9.app = "explorer.exe".to_owned();
        w9.exstyle = TOOL;
        s.add(w9);
    });
    (wm, fake)
}

#[test]
fn foreground_desktop_taskbar_and_nothing_are_none() {
    let (wm, fake) = setup_foreground();
    for hwnd in [0, 8, 9] {
        fake.with(|s| s.foreground = hwnd);
        assert!(wm.foreground().is_none(), "hwnd={hwnd}");
    }
}

#[test]
fn foreground_noclip_in_front_gives_the_last_external_window() {
    let (wm, fake) = setup_foreground();
    fake.with(|s| s.foreground = 2);
    assert_eq!(wm.foreground().unwrap().hwnd, 2);

    fake.with(|s| s.foreground = 1);
    assert_eq!(wm.foreground().unwrap().hwnd, 2);
    let ativas: Vec<isize> = wm
        .list_windows()
        .into_iter()
        .filter(|w| w.active)
        .map(|w| w.hwnd)
        .collect();
    assert_eq!(ativas, vec![2]);
}

#[test]
fn foreground_newer_window_on_top_wins_over_memory() {
    let (wm, fake) = setup_foreground();
    fake.with(|s| s.foreground = 3);
    let _ = wm.foreground();
    fake.with(|s| s.foreground = 1);
    assert_eq!(wm.foreground().unwrap().hwnd, 2);
}

#[test]
fn foreground_always_on_top_window_is_remembered() {
    let (wm, fake) = setup_foreground();
    fake.with(|s| {
        s.windows.get_mut(&3).unwrap().exstyle = TOPMOST;
        s.foreground = 3;
    });
    let _ = wm.foreground();
    fake.with(|s| s.foreground = 1);
    assert_eq!(wm.foreground().unwrap().hwnd, 3);
}

#[test]
fn foreground_untitled_dialog_marks_its_owner() {
    let (wm, fake) = setup_foreground();
    fake.with(|s| {
        let mut w20 = FakeWin::new(20, "");
        w20.cls = "#32770".to_owned();
        w20.owner = 3;
        s.add(w20);
        s.foreground = 20;
    });
    assert_eq!(wm.foreground().unwrap().hwnd, 20);
    let ativas: Vec<isize> = wm
        .list_windows()
        .into_iter()
        .filter(|w| w.active)
        .map(|w| w.hwnd)
        .collect();
    assert_eq!(ativas, vec![3]);
}

fn setup_at() -> (WindowManager<FakeWindows>, FakeWindows) {
    let (wm, fake) = criar_wm();
    fake.with(|s| {
        let mut w1 = FakeWin::new(1, "Noclip");
        w1.pid = OWN_PID;
        w1.rect = Some(Rect {
            left: 100,
            top: 100,
            right: 300,
            bottom: 200,
        });
        s.add(w1);

        let mut w2 = FakeWin::new(2, "Halo");
        w2.rect = Some(Rect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 500,
        });
        w2.exstyle = LAYERED | TRANSPARENT;
        s.add(w2);

        let mut w3 = FakeWin::new(3, "Editor");
        w3.rect = Some(Rect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 500,
        });
        s.add(w3);

        let mut w4 = FakeWin::new(4, "");
        w4.rect = Some(Rect {
            left: 0,
            top: 560,
            right: 800,
            bottom: 600,
        });
        w4.cls = "Shell_TrayWnd".to_owned();
        w4.app = "explorer.exe".to_owned();
        w4.exstyle = TOOL;
        s.add(w4);
    });
    (wm, fake)
}

#[test]
fn at_own_windows_are_skipped() {
    let (wm, _) = setup_at();
    assert_eq!(wm.at(150, 150).unwrap().hwnd, 3);
}

#[test]
fn at_direct_hit_taskbar_and_nothing() {
    let (wm, _) = setup_at();
    assert_eq!(wm.at(400, 400).unwrap().hwnd, 2);
    let bar = wm.at(10, 580).unwrap();
    assert_eq!(bar.title, "Barra de tarefas");
    assert_eq!(bar.app, "explorer.exe");
    assert!(wm.at(900, 900).is_none());
}

fn setup_focus() -> (WindowManager<FakeWindows>, FakeWindows) {
    let (wm, fake) = criar_wm();
    fake.with(|s| {
        let mut w2 = FakeWin::new(2, "Editor");
        w2.tid = 200;
        s.add(w2);

        let mut w3 = FakeWin::new(3, "Navegador");
        w3.tid = 300;
        s.add(w3);

        s.foreground = 2;
    });
    (wm, fake)
}

fn assert_attach_undone(fake: &FakeWindows) {
    let calls = fake.with(|s| s.calls.clone());
    let mut on: Vec<(u32, u32)> = calls
        .iter()
        .filter_map(|c| match *c {
            Call::AttachThreadInput(a, b, true) => Some((a, b)),
            _ => None,
        })
        .collect();
    let mut off: Vec<(u32, u32)> = calls
        .iter()
        .filter_map(|c| match *c {
            Call::AttachThreadInput(a, b, false) => Some((a, b)),
            _ => None,
        })
        .collect();
    on.sort();
    off.sort();
    assert_eq!(on, vec![(CURRENT_TID, 200), (CURRENT_TID, 300)]);
    assert_eq!(off, on);
}

#[test]
fn focus_already_in_front() {
    let (wm, fake) = setup_focus();
    assert!(wm.focus(2, DEFAULT_FOCUS_TIMEOUT, None));
    assert!(fake.with(|s| s.calls.is_empty()));
}

#[test]
fn focus_restores_minimized_window() {
    let (wm, fake) = setup_focus();
    fake.with(|s| s.windows.get_mut(&3).unwrap().iconic = true);
    assert!(wm.focus(3, DEFAULT_FOCUS_TIMEOUT, None));
    let calls = fake.with(|s| s.calls.clone());
    let show: Vec<_> = calls
        .iter()
        .filter(|c| matches!(c, Call::ShowWindow(_, _)))
        .cloned()
        .collect();
    assert_eq!(show, vec![Call::ShowWindow(3, 9)]);
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, Call::AttachThreadInput(_, _, _)))
    );
}

#[test]
fn focus_attaches_when_windows_refuses_and_always_detaches() {
    let (wm, fake) = setup_focus();
    fake.with(|s| s.only_after_attach = true);
    let uia_called = Mutex::new(Vec::new());
    let uia = |hwnd: isize| {
        uia_called.lock().unwrap().push(hwnd);
        true
    };
    assert!(wm.focus(3, DEFAULT_FOCUS_TIMEOUT, Some(&uia)));
    assert_attach_undone(&fake);
    let bring: Vec<_> = fake.with(|s| {
        s.calls
            .iter()
            .filter(|c| matches!(c, Call::BringWindowToTop(_)))
            .cloned()
            .collect()
    });
    assert_eq!(bring, vec![Call::BringWindowToTop(3)]);
    assert!(uia_called.lock().unwrap().is_empty());
}

#[test]
fn focus_detaches_even_if_call_fails() {
    let (wm, fake) = setup_focus();
    fake.with(|s| {
        s.allow_foreground = false;
        s.panic_on_bring_to_top = true;
    });
    let res = catch_unwind(AssertUnwindSafe(|| {
        wm.focus(3, Duration::from_millis(200), None)
    }));
    assert!(res.is_err());
    assert_attach_undone(&fake);
}

#[test]
fn focus_ui_automation_is_last_resort() {
    let (wm, fake) = setup_focus();
    fake.with(|s| s.allow_foreground = false);
    let uia_calls = Mutex::new(Vec::new());
    let fake_ref = fake.clone();
    let uia = |hwnd: isize| {
        uia_calls.lock().unwrap().push(hwnd);
        fake_ref.with(|s| s.foreground = hwnd);
        true
    };
    assert!(wm.focus(3, DEFAULT_FOCUS_TIMEOUT, Some(&uia)));
    assert_eq!(*uia_calls.lock().unwrap(), vec![3]);
}

#[test]
fn focus_reports_failure_within_timeout() {
    let (wm, fake) = setup_focus();
    fake.with(|s| s.allow_foreground = false);
    let started = Instant::now();
    assert!(!wm.focus(3, Duration::from_millis(300), None));
    assert!(started.elapsed() < Duration::from_millis(700));
}

#[test]
fn focus_hung_and_missing_windows() {
    let (wm, fake) = setup_focus();
    fake.with(|s| s.windows.get_mut(&3).unwrap().hung = true);
    assert!(!wm.focus(3, DEFAULT_FOCUS_TIMEOUT, None));
    assert!(!wm.focus(999, DEFAULT_FOCUS_TIMEOUT, None));
    assert!(fake.with(|s| s.calls.is_empty()));
}

#[test]
fn focus_modal_dialog_receives_focus() {
    let (wm, fake) = setup_focus();
    fake.with(|s| {
        let pid3 = s.windows.get(&3).unwrap().pid;
        {
            let w3 = s.windows.get_mut(&3).unwrap();
            w3.enabled = false;
            w3.popup = 30;
        }
        let mut popup = FakeWin::new(30, "Salvar como");
        popup.owner = 3;
        popup.pid = pid3;
        s.add(popup);
    });
    assert!(wm.focus(3, DEFAULT_FOCUS_TIMEOUT, None));
    let fg_calls: Vec<_> = fake.with(|s| {
        s.calls
            .iter()
            .filter(|c| matches!(c, Call::SetForegroundWindow(_)))
            .cloned()
            .collect()
    });
    assert_eq!(fg_calls, vec![Call::SetForegroundWindow(30)]);
}

#[test]
fn elevated_integrity_access_denied_ended_and_cache() {
    let (wm, fake) = criar_wm();
    fake.with(|s| {
        // 1) Integridade maior que o Noclip (High > Medium) -> elevated = true
        let mut w_high = FakeWin::new(10, "Admin");
        w_high.pid = 5001;
        s.add(w_high);
        s.process_creation
            .insert(5001, ProcessCreation::Running(111));
        s.process_integrity
            .insert(5001, ProcessIntegrity::Level(0x3000));

        // 2) Integridade igual ao Noclip (Medium == Medium) -> elevated = false
        let mut w_med = FakeWin::new(11, "Normal");
        w_med.pid = 5002;
        s.add(w_med);
        s.process_creation
            .insert(5002, ProcessCreation::Running(222));
        s.process_integrity
            .insert(5002, ProcessIntegrity::Level(0x2000));

        // 3) Acesso negado ao token -> elevated = true
        let mut w_denied = FakeWin::new(12, "Protegido");
        w_denied.pid = 5003;
        s.add(w_denied);
        s.process_creation
            .insert(5003, ProcessCreation::Running(333));
        s.process_integrity
            .insert(5003, ProcessIntegrity::AccessDenied);

        // 4) Processo que já acabou -> elevated = false
        let mut w_ended = FakeWin::new(13, "Encerrado");
        w_ended.pid = 5004;
        s.add(w_ended);
        s.process_creation.insert(5004, ProcessCreation::Ended);
    });

    let primeira = wm.list_windows();
    let por_hwnd: HashMap<isize, bool> = primeira.iter().map(|w| (w.hwnd, w.elevated)).collect();
    assert!(por_hwnd[&10]);
    assert!(!por_hwnd[&11]);
    assert!(por_hwnd[&12]);
    assert!(!por_hwnd[&13]);

    // Segunda leitura: o cache por (pid, creation_time) evita reabrir o token.
    let _ = wm.list_windows();
    fake.with(|s| {
        assert_eq!(s.integrity_calls.get(&5001).copied(), Some(1));
        assert_eq!(s.integrity_calls.get(&5002).copied(), Some(1));
        assert_eq!(s.integrity_calls.get(&5003).copied(), Some(1));
        assert_eq!(s.integrity_calls.get(&5004).copied(), None);
    });

    // Falha passageira ao ler o token não fica guardada.
    fake.with(|s| {
        s.process_creation
            .insert(5004, ProcessCreation::Running(444));
        s.process_integrity.insert(5004, ProcessIntegrity::Ended);
    });
    let elevada = |wm: &WindowManager<FakeWindows>| {
        wm.list_windows().iter().any(|w| w.hwnd == 13 && w.elevated)
    };
    assert!(!elevada(&wm));
    fake.with(|s| {
        s.process_integrity
            .insert(5004, ProcessIntegrity::Level(0x3000));
    });
    assert!(elevada(&wm));

    // PID reaproveitado com outro instante de criação reavalia o token.
    fake.with(|s| {
        s.process_creation
            .insert(5001, ProcessCreation::Running(999));
        s.process_integrity
            .insert(5001, ProcessIntegrity::Level(0x2000));
    });
    let terceira = wm.list_windows();
    let w10 = terceira.iter().find(|w| w.hwnd == 10).unwrap();
    assert!(!w10.elevated);
    fake.with(|s| {
        assert_eq!(s.integrity_calls.get(&5001).copied(), Some(2));
    });
}
