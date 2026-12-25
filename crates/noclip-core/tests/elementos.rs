#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::cell::Cell;
use std::collections::HashSet;

use noclip_core::contrato::{Pattern, Rect, UIElement};
use noclip_core::elementos::{
    ArvoreControle, CachedControl, EstadoVarredura, clean_name, compact_list, control_type_name,
    element_from_cache, node_at, varrer_subarvore,
};

const BUTTON: i32 = 50000;
const EDIT: i32 = 50004;
const HYPERLINK: i32 = 50005;
const TEXT: i32 = 50020;
const GROUP: i32 = 50026;
const DOCUMENT: i32 = 50030;
const PANE: i32 = 50033;

fn rect(l: i32, t: i32, r: i32, b: i32) -> Rect {
    Rect {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

struct NoFalso {
    control_type: i32,
    name: String,
    rect: Option<Rect>,
    password: bool,
    offscreen: bool,
    enabled: bool,
    focusable: bool,
    patterns: Vec<Pattern>,
    clickable_point: Option<(f64, f64)>,
    runtime_id: Vec<i32>,
    children: Vec<NoFalso>,
    expanded: Cell<usize>,
    name_reads: Cell<usize>,
}

impl NoFalso {
    fn new(control_type: i32, name: &str, r: Rect) -> Self {
        Self {
            control_type,
            name: name.to_owned(),
            rect: Some(r),
            password: false,
            offscreen: false,
            enabled: true,
            focusable: false,
            patterns: Vec::new(),
            clickable_point: None,
            runtime_id: Vec::new(),
            children: Vec::new(),
            expanded: Cell::new(0),
            name_reads: Cell::new(0),
        }
    }
}

struct ArvoreFalsa;

impl ArvoreControle for ArvoreFalsa {
    type No = NoFalso;

    fn is_password(&self, no: &Self::No) -> bool {
        no.password
    }

    fn bounding_rect(&self, no: &Self::No) -> Option<Rect> {
        no.rect
    }

    fn children(&self, no: &Self::No) -> Vec<Self::No> {
        no.expanded.set(no.expanded.get() + 1);
        no.children
            .iter()
            .map(|c| NoFalso {
                control_type: c.control_type,
                name: c.name.clone(),
                rect: c.rect,
                password: c.password,
                offscreen: c.offscreen,
                enabled: c.enabled,
                focusable: c.focusable,
                patterns: c.patterns.clone(),
                clickable_point: c.clickable_point,
                runtime_id: c.runtime_id.clone(),
                children: Vec::new(),
                expanded: Cell::new(0),
                name_reads: Cell::new(0),
            })
            .collect()
    }

    fn read_control(&self, no: &Self::No, r: Rect) -> Option<CachedControl> {
        no.name_reads.set(no.name_reads.get() + 1);
        Some(CachedControl {
            rect: r,
            control_type: no.control_type,
            name: no.name.clone(),
            runtime_id: no.runtime_id.clone(),
            enabled: no.enabled,
            offscreen: no.offscreen,
            password: no.password,
            focusable: no.focusable,
            patterns: no.patterns.clone(),
            clickable_point: no.clickable_point,
        })
    }
}

#[test]
fn names_are_not_spaced_letter_by_letter() {
    assert_eq!(clean_name("Enviar mensagem", 80), "Enviar mensagem");
    assert_eq!(clean_name("  Excluir\r\n\tconta  ", 80), "Excluir conta");
    assert_eq!(clean_name(&"x".repeat(200), 80).chars().count(), 80);
    assert_eq!(clean_name("", 80), "");
    // Diferente de clean_janelas: 0x7f (>= 32) não vira espaço.
    assert_eq!(clean_name("a\x7fb", 80), "a\x7fb");
    assert_eq!(clean_name("a\x00b\x1fc", 80), "a b c");
}

#[test]
fn node_at_smallest_element_wins() {
    let mk = |id: u32, r: Rect| UIElement {
        element_id: id,
        role: "Button".to_owned(),
        name: String::new(),
        rect: r,
        rel_rect: r,
        clickable: None,
        patterns: Vec::new(),
        password: false,
        runtime_id: Vec::new(),
    };
    let big = mk(1, rect(0, 0, 500, 500));
    let small = mk(2, rect(10, 10, 60, 60));
    let twin = mk(3, rect(10, 10, 60, 60));

    assert_eq!(
        node_at(&[big.clone(), small.clone()], 20, 20).map(|e| e.element_id),
        Some(2)
    );
    assert_eq!(
        node_at(&[small.clone(), big.clone()], 20, 20).map(|e| e.element_id),
        Some(2)
    );
    assert_eq!(
        node_at(&[big.clone(), small.clone(), twin], 20, 20).map(|e| e.element_id),
        Some(3)
    );
    assert_eq!(
        node_at(&[big.clone(), small.clone()], 200, 200).map(|e| e.element_id),
        Some(1)
    );
    assert_eq!(node_at(&[big, small], 500, 20), None);
}

#[test]
fn compact_list_formato_e_arredondamento_meio_par() {
    let el = UIElement {
        element_id: 1,
        role: "Button".to_owned(),
        name: "Diz \"Olá\"".to_owned(),
        rect: rect(200, 200, 320, 250),
        rel_rect: rect(0, 0, 1, 3),
        clickable: Some((260, 225)),
        patterns: vec![
            Pattern::Invoke,
            Pattern::Toggle(Some(true)),
            Pattern::Toggle(Some(false)),
            Pattern::Toggle(None),
            Pattern::Select(true),
            Pattern::Select(false),
            Pattern::Expand(true),
            Pattern::Expand(false),
            Pattern::Value { readonly: true },
        ],
        password: false,
        runtime_id: vec![1, 2],
    };
    // Sem area_size: usa centro inteiro (0+1)//2 = 0, (0+3)//2 = 1.
    let txt = compact_list(std::slice::from_ref(&el), None);
    assert_eq!(
        txt,
        "[1] Button \"Diz 'Olá'\" (invoke,toggle=on,toggle=off,toggle=?,select=on,select,expand=open,expand=closed,value) @(0,1)"
    );

    // Negativos com floor division: (-3 + 0) // 2 = -2.
    let neg = UIElement {
        rel_rect: rect(-3, -1, 0, 0),
        patterns: Vec::new(),
        name: String::new(),
        ..el
    };
    assert_eq!(compact_list(&[neg], None), "[1] Button @(-2,-1)");
}

#[test]
fn control_type_name_tabela_e_fallback() {
    assert_eq!(control_type_name(50000), "Button");
    assert_eq!(control_type_name(50019), "TabItem");
    assert_eq!(control_type_name(50030), "Document");
    assert_eq!(control_type_name(50040), "AppBar");
    assert_eq!(control_type_name(49999), "Control");
    assert_eq!(control_type_name(50041), "Control");
}

#[test]
fn element_from_cache_filtros_e_dedup() {
    let area = rect(0, 0, 1000, 800);
    let mut seen = HashSet::new();

    // Contêiner gigante (> 85% da área) é ignorado.
    let big_group = CachedControl {
        rect: rect(0, 0, 990, 790),
        control_type: GROUP,
        name: "Fundo".to_owned(),
        runtime_id: vec![1],
        enabled: true,
        offscreen: false,
        password: false,
        focusable: true,
        patterns: vec![Pattern::Invoke],
        clickable_point: None,
    };
    assert!(element_from_cache(big_group, area, 1, &mut seen).is_none());

    // Texto não interativo sem foco é ignorado.
    let text = CachedControl {
        rect: rect(10, 10, 100, 30),
        control_type: TEXT,
        name: "Rótulo".to_owned(),
        runtime_id: vec![2],
        enabled: true,
        offscreen: false,
        password: false,
        focusable: false,
        patterns: Vec::new(),
        clickable_point: None,
    };
    assert!(element_from_cache(text, area, 1, &mut seen).is_none());

    // Link com ponto clicável válido e deduplicação.
    let link = CachedControl {
        rect: rect(100, 100, 300, 140),
        control_type: HYPERLINK,
        name: "Abrir".to_owned(),
        runtime_id: vec![42, 7],
        enabled: true,
        offscreen: false,
        password: false,
        focusable: false,
        patterns: vec![Pattern::Invoke],
        clickable_point: Some((110.0, 108.0)),
    };
    let first = element_from_cache(link.clone(), area, 1, &mut seen).unwrap();
    assert_eq!(first.clickable, Some((110, 108)));
    assert!(!first.password);
    assert!(element_from_cache(link, area, 2, &mut seen).is_none());
}

#[test]
fn varrer_subarvore_poda_senha_sem_ler_nome() {
    let area = rect(0, 0, 1000, 800);
    let mut pw = NoFalso::new(EDIT, "SenhaSecreta", rect(10, 10, 200, 50));
    pw.password = true;
    pw.children
        .push(NoFalso::new(BUTTON, "dentro", rect(20, 20, 60, 40)));

    let mut btn = NoFalso::new(BUTTON, "Entrar", rect(10, 100, 100, 140));
    btn.patterns = vec![Pattern::Invoke];

    let mut root = NoFalso::new(PANE, "", area);
    root.children = vec![pw, btn];

    let mut estado = EstadoVarredura::new(120);
    varrer_subarvore(&ArvoreFalsa, root, area, &mut estado);

    assert!(estado.password_seen);
    assert_eq!(estado.elements.len(), 1);
    assert_eq!(estado.elements[0].name, "Entrar");
}

#[test]
fn varrer_subarvore_respeita_node_cap_e_document_children() {
    let area = rect(0, 0, 1000, 800);
    let mut doc = NoFalso::new(DOCUMENT, "Página", rect(0, 50, 1000, 800));
    for i in 0..9 {
        let mut b = NoFalso::new(BUTTON, &format!("b{i}"), rect(i * 10, 60, i * 10 + 8, 80));
        b.patterns = vec![Pattern::Invoke];
        doc.children.push(b);
    }
    let mut root = NoFalso::new(PANE, "", area);
    root.children.push(doc);

    let mut estado = EstadoVarredura::new(4);
    // Usa uma árvore que preserva filhos aninhados para testar profundidade 2.
    struct ArvoreAninhada;
    impl ArvoreControle for ArvoreAninhada {
        type No = NoFalso;
        fn is_password(&self, no: &Self::No) -> bool {
            no.password
        }
        fn bounding_rect(&self, no: &Self::No) -> Option<Rect> {
            no.rect
        }
        fn children(&self, no: &Self::No) -> Vec<Self::No> {
            no.children
                .iter()
                .map(|c| {
                    let mut n = NoFalso::new(c.control_type, &c.name, c.rect.unwrap());
                    n.patterns = c.patterns.clone();
                    n.children = c
                        .children
                        .iter()
                        .map(|g| {
                            let mut gn = NoFalso::new(g.control_type, &g.name, g.rect.unwrap());
                            gn.patterns = g.patterns.clone();
                            gn
                        })
                        .collect();
                    n
                })
                .collect()
        }
        fn read_control(&self, no: &Self::No, r: Rect) -> Option<CachedControl> {
            ArvoreFalsa.read_control(no, r)
        }
    }

    varrer_subarvore(&ArvoreAninhada, root, area, &mut estado);
    assert_eq!(estado.elements.len(), 4);
    assert!(!estado.password_seen);
}
