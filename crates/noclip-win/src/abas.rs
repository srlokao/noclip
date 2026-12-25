use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use noclip_core::contrato::{TabInfo, WindowInfo};

use crate::janelas::{DEFAULT_FOCUS_TIMEOUT, SistemaJanelas, WindowManager};
use crate::uia::{TabElement, UIInspector, UiaBackend};

pub const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "opera.exe",
    "brave.exe",
    "vivaldi.exe",
    "librewolf.exe",
    "waterfox.exe",
    "chromium.exe",
];

pub const TAB_APPS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "opera.exe",
    "brave.exe",
    "vivaldi.exe",
    "librewolf.exe",
    "waterfox.exe",
    "chromium.exe",
    "windowsterminal.exe",
    "notepad++.exe",
];

pub const TAB_CACHE_TTL: Duration = Duration::from_secs(4);
pub const DEFAULT_TAB_MAX_MS: u64 = 250;

pub fn is_tab_app(app: &str) -> bool {
    TAB_APPS.contains(&app)
}

/// Operações da UI Automation usadas pela gestão de abas.
pub trait LeitorAbas {
    type Elemento: Clone;

    fn tab_items(&self, hwnd: isize, deadline: Instant) -> (Vec<TabElement<Self::Elemento>>, bool);
    fn select_element(&self, element: &Self::Elemento) -> bool;
    fn element_selected(&self, element: &Self::Elemento) -> bool;
    fn element_point(&self, element: &Self::Elemento) -> Option<(i32, i32)>;
    fn set_focus(&self, hwnd: isize) -> bool;
}

impl<B: UiaBackend> LeitorAbas for UIInspector<B> {
    type Elemento = B::Element;

    fn tab_items(&self, hwnd: isize, deadline: Instant) -> (Vec<TabElement<Self::Elemento>>, bool) {
        UIInspector::tab_items(self, hwnd, deadline)
    }

    fn select_element(&self, element: &Self::Elemento) -> bool {
        UIInspector::select_element(self, element)
    }

    fn element_selected(&self, element: &Self::Elemento) -> bool {
        UIInspector::element_selected(self, element)
    }

    fn element_point(&self, element: &Self::Elemento) -> Option<(i32, i32)> {
        UIInspector::element_point(self, element)
    }

    fn set_focus(&self, hwnd: isize) -> bool {
        UIInspector::set_focus(self, hwnd)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TabKey {
    RuntimeId(isize, Vec<i32>),
    Posicao(isize, usize),
}

struct EstadoAbas<E> {
    tab_ids: HashMap<TabKey, u32>,
    tabs: HashMap<u32, (isize, TabElement<E>)>,
    tab_cache: HashMap<isize, (String, Instant, Vec<TabInfo>)>,
}

/// Lista, seleciona e localiza abas das janelas com suporte a abas, com cache de 4 s por título.
///
/// Guarda elementos da UI Automation: quem tem as duas deve soltar esta antes do `UIInspector`.
pub struct Abas<E> {
    estado: RefCell<EstadoAbas<E>>,
    cache_ttl: Duration,
}

impl<E> Default for Abas<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E> Abas<E> {
    pub fn new() -> Self {
        Self::with_cache_ttl(TAB_CACHE_TTL)
    }

    pub fn with_cache_ttl(cache_ttl: Duration) -> Self {
        Self {
            estado: RefCell::new(EstadoAbas {
                tab_ids: HashMap::new(),
                tabs: HashMap::new(),
                tab_cache: HashMap::new(),
            }),
            cache_ttl,
        }
    }

    /// Abas dos navegadores e apps com abas, começando pela janela ativa.
    pub fn list_tabs<S: SistemaJanelas, L: LeitorAbas<Elemento = E>>(
        &self,
        wm: &WindowManager<S>,
        leitor: &L,
        windows: Option<&[WindowInfo]>,
        max_ms: u64,
        refresh: bool,
    ) -> Vec<TabInfo>
    where
        E: Clone,
    {
        let owned;
        let lista = match windows {
            Some(ws) => ws,
            None => {
                owned = wm.list_windows();
                &owned
            }
        };

        let end = Instant::now() + Duration::from_millis(max_ms);
        let mut alvo: Vec<&WindowInfo> = lista.iter().filter(|w| is_tab_app(&w.app)).collect();
        alvo.sort_by_key(|w| !w.active);

        let mut tabs = Vec::new();
        for window in alvo {
            if refresh {
                self.estado.borrow_mut().tab_cache.remove(&window.hwnd);
            }
            tabs.extend(self.window_tabs(wm, leitor, window, end));
            if refresh && !self.estado.borrow().tab_cache.contains_key(&window.hwnd) {
                // Uma leitura parcial não pode provar que um título é único.
                return Vec::new();
            }
        }
        tabs
    }

    fn window_tabs<S: SistemaJanelas, L: LeitorAbas<Elemento = E>>(
        &self,
        wm: &WindowManager<S>,
        leitor: &L,
        window: &WindowInfo,
        end: Instant,
    ) -> Vec<TabInfo>
    where
        E: Clone,
    {
        let title = wm.title(window.hwnd);
        let now = Instant::now();
        {
            let st = self.estado.borrow();
            if let Some((cached_title, ts, cached_tabs)) = st.tab_cache.get(&window.hwnd)
                && *cached_title == title
                && now.saturating_duration_since(*ts) < self.cache_ttl
            {
                return cached_tabs.clone();
            }
        }
        if now >= end {
            return Vec::new();
        }

        let (items, complete) = leitor.tab_items(window.hwnd, end);
        let mut tabs = Vec::with_capacity(items.len());
        let mut st = self.estado.borrow_mut();
        for (index, item) in items.into_iter().enumerate() {
            let key = if !item.runtime_id.is_empty() {
                TabKey::RuntimeId(window.hwnd, item.runtime_id.clone())
            } else {
                TabKey::Posicao(window.hwnd, index)
            };
            let tab_id = if let Some(&id) = st.tab_ids.get(&key) {
                id
            } else {
                let id = (st.tab_ids.len() as u32).saturating_add(1);
                st.tab_ids.insert(key, id);
                id
            };
            let tab_info = TabInfo {
                id: tab_id,
                window_id: window.id,
                title: item.name.clone(),
                active: item.selected,
            };
            st.tabs.insert(tab_id, (window.hwnd, item));
            tabs.push(tab_info);
        }
        if complete && !tabs.is_empty() {
            st.tab_cache.insert(window.hwnd, (title, now, tabs.clone()));
        }
        tabs
    }

    fn refresh_tab<L: LeitorAbas<Elemento = E>>(
        &self,
        leitor: &L,
        tab_id: u32,
    ) -> Option<TabElement<E>>
    where
        E: Clone,
    {
        let (hwnd, old) = self.estado.borrow().tabs.get(&tab_id).cloned()?;
        let (items, _) = leitor.tab_items(hwnd, Instant::now() + Duration::from_millis(300));
        let fresh = items
            .iter()
            .find(|i| !old.runtime_id.is_empty() && i.runtime_id == old.runtime_id)
            .or_else(|| items.iter().find(|i| i.name == old.name))
            .cloned();
        if let Some(ref item) = fresh {
            self.estado
                .borrow_mut()
                .tabs
                .insert(tab_id, (hwnd, item.clone()));
        }
        fresh
    }

    /// Traz a janela à frente e seleciona a aba. Em `false`, clique em `tab_point(tab_id)`.
    pub fn select_tab<S: SistemaJanelas, L: LeitorAbas<Elemento = E>>(
        &self,
        wm: &WindowManager<S>,
        leitor: &L,
        tab_id: u32,
    ) -> bool
    where
        E: Clone,
    {
        let Some((hwnd, mut item)) = self.estado.borrow().tabs.get(&tab_id).cloned() else {
            return false;
        };
        let uia_focus = |h: isize| leitor.set_focus(h);
        if !wm.focus(hwnd, DEFAULT_FOCUS_TIMEOUT, Some(&uia_focus)) {
            return false;
        }
        self.estado.borrow_mut().tab_cache.remove(&hwnd);
        let before = wm.title(hwnd);

        if !leitor.select_element(&item.element) {
            let Some(fresh) = self.refresh_tab(leitor, tab_id) else {
                return false;
            };
            if !leitor.select_element(&fresh.element) {
                return false;
            }
            item = fresh;
        }

        let end = Instant::now() + Duration::from_millis(400);
        let prefix: String = item.name.chars().take(40).collect();
        while !leitor.element_selected(&item.element) {
            let title = wm.title(hwnd);
            if title != before && !prefix.is_empty() && title.contains(&prefix) {
                break;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    /// Centro da aba na tela, ou `None` se ela não está visível.
    pub fn tab_point<S: SistemaJanelas, L: LeitorAbas<Elemento = E>>(
        &self,
        wm: &WindowManager<S>,
        leitor: &L,
        tab_id: u32,
    ) -> Option<(i32, i32)>
    where
        E: Clone,
    {
        let (hwnd, item) = self.estado.borrow().tabs.get(&tab_id).cloned()?;
        if !wm.backend().is_window(hwnd) || wm.backend().is_iconic(hwnd) {
            return None;
        }
        if let Some(pt) = leitor.element_point(&item.element) {
            return Some(pt);
        }
        let fresh = self.refresh_tab(leitor, tab_id)?;
        leitor.element_point(&fresh.element)
    }
}
