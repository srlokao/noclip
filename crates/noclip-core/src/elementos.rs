use std::collections::{HashSet, VecDeque};

use crate::contrato::{Pattern, Rect, UIElement};
use crate::unicode_tabela;

pub const TAB_ITEM_TYPE: i32 = 50019;
pub const DOCUMENT_TYPE: i32 = 50030;
pub const MAX_DEPTH: usize = 14;
pub const MIN_TIMEOUT_MS: u32 = 50;
pub const TIMEOUT_HRESULT: u32 = 0x8013_1505;
pub const BUSY_COOLDOWN_MS: u64 = 1000;
pub const TAB_MAX_VISITED: usize = 600;

pub const CONTROL_TYPES: &[(i32, &str)] = &[
    (50000, "Button"),
    (50001, "Calendar"),
    (50002, "CheckBox"),
    (50003, "ComboBox"),
    (50004, "Edit"),
    (50005, "Hyperlink"),
    (50006, "Image"),
    (50007, "ListItem"),
    (50008, "List"),
    (50009, "Menu"),
    (50010, "MenuBar"),
    (50011, "MenuItem"),
    (50012, "ProgressBar"),
    (50013, "RadioButton"),
    (50014, "ScrollBar"),
    (50015, "Slider"),
    (50016, "Spinner"),
    (50017, "StatusBar"),
    (50018, "Tab"),
    (50019, "TabItem"),
    (50020, "Text"),
    (50021, "ToolBar"),
    (50022, "ToolTip"),
    (50023, "Tree"),
    (50024, "TreeItem"),
    (50025, "Custom"),
    (50026, "Group"),
    (50027, "Thumb"),
    (50028, "DataGrid"),
    (50029, "DataItem"),
    (50030, "Document"),
    (50031, "SplitButton"),
    (50032, "Window"),
    (50033, "Pane"),
    (50034, "Header"),
    (50035, "HeaderItem"),
    (50036, "Table"),
    (50037, "TitleBar"),
    (50038, "Separator"),
    (50039, "SemanticZoom"),
    (50040, "AppBar"),
];

pub const INTERACTIVE_ROLES: &[&str] = &[
    "Button",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "ListItem",
    "MenuItem",
    "RadioButton",
    "Slider",
    "Spinner",
    "SplitButton",
    "TabItem",
    "TreeItem",
    "DataItem",
    "HeaderItem",
    "Thumb",
];

pub const EDITABLE_ROLES: &[&str] = &["Edit", "Document", "ComboBox"];

pub const CONTAINER_ROLES: &[&str] = &[
    "Window", "Pane", "Document", "Group", "Custom", "List", "Table", "DataGrid", "Tree", "ToolBar",
];

pub fn control_type_name(id: i32) -> &'static str {
    if let Ok(idx) = usize::try_from(id.wrapping_sub(50000))
        && let Some(&(cid, name)) = CONTROL_TYPES.get(idx)
        && cid == id
    {
        return name;
    }
    "Control"
}

pub fn is_interactive_role(role: &str) -> bool {
    INTERACTIVE_ROLES.contains(&role)
}

pub fn is_editable_role(role: &str) -> bool {
    EDITABLE_ROLES.contains(&role)
}

pub fn is_container_role(role: &str) -> bool {
    CONTAINER_ROLES.contains(&role)
}

pub fn max_visited_for(node_cap: usize) -> usize {
    node_cap.saturating_mul(6).max(200)
}

/// Equivalente a `uia._clean_name(raw, max_len)`: caracteres `< 32` viram espaço, espaços simples, corta em `max_len` caracteres.
pub fn clean_name(raw: &str, max_len: usize) -> String {
    if max_len == 0 || raw.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let mut em_palavra = false;
    let mut precisa_espaco = false;
    let mut contagem = 0usize;

    for ch in raw.chars() {
        let eh_espaco = (ch as u32) < 32 || unicode_tabela::is_space(ch);
        if eh_espaco {
            if em_palavra {
                precisa_espaco = true;
                em_palavra = false;
            }
        } else {
            if precisa_espaco {
                if contagem >= max_len {
                    break;
                }
                out.push(' ');
                contagem += 1;
                precisa_espaco = false;
            }
            if contagem >= max_len {
                break;
            }
            out.push(ch);
            contagem += 1;
            em_palavra = true;
        }
    }
    out
}

pub fn rect_intersects(a: Rect, b: Rect) -> bool {
    a.right.min(b.right) > a.left.max(b.left) && a.bottom.min(b.bottom) > a.top.max(b.top)
}

pub fn rect_intersection(a: Rect, b: Rect) -> Rect {
    Rect {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    }
}

/// Divisão inteira por 2 arredondando para menos, igual ao `// 2` do Python com negativos.
pub fn floor_div2(v: i64) -> i32 {
    v.div_euclid(2) as i32
}

/// Propriedades em cache já lidas de um controle.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedControl {
    pub rect: Rect,
    pub control_type: i32,
    pub name: String,
    pub runtime_id: Vec<i32>,
    pub enabled: bool,
    pub offscreen: bool,
    pub password: bool,
    pub focusable: bool,
    pub patterns: Vec<Pattern>,
    pub clickable_point: Option<(f64, f64)>,
}

pub type DedupKey = (&'static str, String, (i32, i32, i32, i32));

/// Transforma as propriedades já lidas em `UIElement`, aplicando filtros, deduplicação e ponto clicável.
pub fn element_from_cache(
    ctrl: CachedControl,
    area_screen: Rect,
    element_id: u32,
    seen: &mut HashSet<DedupKey>,
) -> Option<UIElement> {
    if ctrl.password || !rect_intersects(ctrl.rect, area_screen) || ctrl.offscreen || !ctrl.enabled
    {
        return None;
    }

    let role = control_type_name(ctrl.control_type);
    let name = clean_name(&ctrl.name, 80);

    let inter = rect_intersection(ctrl.rect, area_screen);
    let iw = i64::from(inter.right) - i64::from(inter.left);
    let ih = i64::from(inter.bottom) - i64::from(inter.top);
    if iw < 4 || ih < 4 {
        return None;
    }

    let area_px = (i64::from(area_screen.right) - i64::from(area_screen.left))
        * (i64::from(area_screen.bottom) - i64::from(area_screen.top));
    let limite_container = ((area_px as f64) * 0.85) as i64;
    if is_container_role(role) && (iw * ih) > limite_container {
        return None;
    }

    let has_action_pattern = ctrl.patterns.iter().any(|p| {
        matches!(
            p,
            Pattern::Invoke | Pattern::Toggle(_) | Pattern::Select(_) | Pattern::Expand(_)
        )
    });
    let is_interactive = is_interactive_role(role)
        || has_action_pattern
        || (ctrl.focusable && !name.is_empty() && !is_container_role(role));
    if !is_interactive {
        return None;
    }

    let dedup_key = (
        role,
        name.clone(),
        (
            ctrl.rect.left,
            ctrl.rect.top,
            ctrl.rect.right,
            ctrl.rect.bottom,
        ),
    );
    if !seen.insert(dedup_key) {
        return None;
    }

    let mut clickable = (
        floor_div2(i64::from(inter.left) + i64::from(inter.right)),
        floor_div2(i64::from(inter.top) + i64::from(inter.bottom)),
    );
    if let Some((px, py)) = ctrl.clickable_point
        && px.is_finite()
        && py.is_finite()
        && px >= f64::from(inter.left)
        && px < f64::from(inter.right)
        && py >= f64::from(inter.top)
        && py < f64::from(inter.bottom)
    {
        clickable = (px as i32, py as i32);
    }

    Some(UIElement {
        element_id,
        role: role.to_owned(),
        name,
        rect: ctrl.rect,
        rel_rect: Rect {
            left: ctrl.rect.left.saturating_sub(area_screen.left),
            top: ctrl.rect.top.saturating_sub(area_screen.top),
            right: ctrl.rect.right.saturating_sub(area_screen.left),
            bottom: ctrl.rect.bottom.saturating_sub(area_screen.top),
        },
        clickable: Some(clickable),
        patterns: ctrl.patterns,
        password: false,
        runtime_id: ctrl.runtime_id,
    })
}

/// Interface mínima de árvore para a varredura em largura de `inspect_area`.
pub trait ArvoreControle {
    type No;

    fn is_password(&self, no: &Self::No) -> bool;
    fn bounding_rect(&self, no: &Self::No) -> Option<Rect>;
    fn children(&self, no: &Self::No) -> Vec<Self::No>;
    fn read_control(&self, no: &Self::No, rect: Rect) -> Option<CachedControl>;
}

/// Estado acumulado entre raízes durante uma chamada de `inspect_area`.
pub struct EstadoVarredura<N> {
    pub elements: Vec<UIElement>,
    pub refs: Vec<(u32, N)>,
    pub seen: HashSet<DedupKey>,
    pub visited: usize,
    pub password_seen: bool,
    pub node_cap: usize,
    pub max_visited: usize,
}

impl<N> EstadoVarredura<N> {
    pub fn new(node_cap: usize) -> Self {
        let cap = node_cap.max(1);
        Self {
            elements: Vec::new(),
            refs: Vec::new(),
            seen: HashSet::new(),
            visited: 0,
            password_seen: false,
            node_cap: cap,
            max_visited: max_visited_for(cap),
        }
    }

    pub fn atingiu_limite(&self) -> bool {
        self.elements.len() >= self.node_cap || self.visited >= self.max_visited
    }
}

/// Varredura em largura com poda por retângulo, limite de profundidade 14 e proteção de senha.
pub fn varrer_subarvore<A: ArvoreControle>(
    arvore: &A,
    raiz: A::No,
    area_screen: Rect,
    estado: &mut EstadoVarredura<A::No>,
) {
    let mut queue: VecDeque<(A::No, usize)> = VecDeque::new();
    queue.push_back((raiz, 0));

    while let Some((el, depth)) = queue.pop_front() {
        if estado.atingiu_limite() {
            break;
        }
        estado.visited += 1;

        if arvore.is_password(&el) {
            estado.password_seen = true;
            // Privacidade: nunca expõe, lê o nome ou percorre controles de senha.
            continue;
        }

        let rect = arvore.bounding_rect(&el);
        if depth > 0
            && let Some(r) = rect
            && !rect_intersects(r, area_screen)
        {
            continue;
        }

        if depth < MAX_DEPTH {
            for filho in arvore.children(&el) {
                queue.push_back((filho, depth + 1));
            }
        }

        if depth == 0 {
            continue;
        }
        let Some(r) = rect else {
            continue;
        };
        let Some(ctrl) = arvore.read_control(&el, r) else {
            continue;
        };
        let next_id = (estado.elements.len() as u32).saturating_add(1);
        if let Some(item) = element_from_cache(ctrl, area_screen, next_id, &mut estado.seen) {
            let id = item.element_id;
            estado.elements.push(item);
            estado.refs.push((id, el));
        }
    }
}

/// O menor elemento que contém `(x, y)` em coordenadas de tela; no empate, o mais profundo.
pub fn node_at(nodes: &[UIElement], x: i32, y: i32) -> Option<&UIElement> {
    let mut best: Option<&UIElement> = None;
    let mut best_area: i64 = 0;
    for node in nodes {
        let r = node.rect;
        if r.left <= x && x < r.right && r.top <= y && y < r.bottom {
            let area =
                (i64::from(r.right) - i64::from(r.left)) * (i64::from(r.bottom) - i64::from(r.top));
            if best.is_none() || area <= best_area {
                best = Some(node);
                best_area = area;
            }
        }
    }
    best
}

/// Formata índice compacto idêntico ao Python `UIInspector.compact_list`.
pub fn compact_list(elements: &[UIElement], area_size: Option<(i32, i32)>) -> String {
    if elements.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = Vec::with_capacity(elements.len());
    for el in elements {
        let r = el.rel_rect;
        let cx = i64::from(r.left) + i64::from(r.right);
        let cy = i64::from(r.top) + i64::from(r.bottom);
        let cx = cx.div_euclid(2);
        let cy = cy.div_euclid(2);

        let (nx, ny) = match area_size {
            Some((w, h)) if w > 1 && h > 1 => {
                let rx = ((cx * 1000) as f64 / f64::from(w - 1)).round_ties_even() as i64;
                let ry = ((cy * 1000) as f64 / f64::from(h - 1)).round_ties_even() as i64;
                (rx.clamp(0, 1000), ry.clamp(0, 1000))
            }
            _ => (cx, cy),
        };

        let mut tags: Vec<&'static str> = Vec::with_capacity(el.patterns.len());
        for &p in &el.patterns {
            match p {
                Pattern::Invoke => tags.push("invoke"),
                Pattern::Toggle(Some(true)) => tags.push("toggle=on"),
                Pattern::Toggle(Some(false)) => tags.push("toggle=off"),
                Pattern::Toggle(None) => tags.push("toggle=?"),
                Pattern::Select(true) => tags.push("select=on"),
                Pattern::Select(false) => tags.push("select"),
                Pattern::Expand(true) => tags.push("expand=open"),
                Pattern::Expand(false) => tags.push("expand=closed"),
                Pattern::Value { .. } => tags.push("value"),
            }
        }

        let safe_name: String = el
            .name
            .chars()
            .take(60)
            .map(|c| if c == '"' { '\'' } else { c })
            .collect();

        let mut line = format!("[{}] {}", el.element_id, el.role);
        if !safe_name.is_empty() {
            line.push_str(" \"");
            line.push_str(&safe_name);
            line.push('"');
        }
        if !tags.is_empty() {
            line.push_str(" (");
            line.push_str(&tags.join(","));
            line.push(')');
        }
        line.push_str(&format!(" @({nx},{ny})"));
        lines.push(line);
    }
    lines.join("\n")
}
