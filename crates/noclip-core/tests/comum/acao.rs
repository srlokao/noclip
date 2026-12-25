//! Converte as ações gravadas nas provas (dicionários do Python) para os tipos do contrato.

use noclip_core::contrato::{
    Action, Area, Axis, Do, Effect, Expect, Place, Plan, Point, TabInfo, Target, UIElement,
};
use noclip_core::contrato::{Pattern, Rect};

use super::Valor;

fn campo<'a>(v: &'a Valor, nome: &str) -> Option<&'a Valor> {
    match v {
        Valor::Mapa(pares) => pares
            .iter()
            .find(|(k, _)| k.as_str() == Some(nome))
            .map(|(_, v)| v),
        Valor::Dataclass { campos, .. } => campos.get(nome),
        _ => None,
    }
}

fn texto(v: &Valor, nome: &str) -> String {
    campo(v, nome)
        .and_then(Valor::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Campo que falta vira 0: alguns testes do Python julgam um clique sem dizer onde.
fn numero<T: TryFrom<i64>>(v: &Valor, nome: &str) -> T
where
    T::Error: std::fmt::Debug,
{
    let n = campo(v, nome).and_then(Valor::as_i64).unwrap_or(0);
    T::try_from(n).unwrap_or_else(|e| panic!("{nome}={n} não cabe no contrato: {e:?}"))
}

fn ligado(v: &Valor, nome: &str) -> bool {
    campo(v, nome).and_then(Valor::as_bool).unwrap_or(false)
}

fn ponto(v: &Valor, x: &str, y: &str) -> Point {
    Point {
        x: numero(v, x),
        y: numero(v, y),
    }
}

fn area(v: &Valor) -> Area {
    Area {
        x1: numero(v, "x1"),
        y1: numero(v, "y1"),
        x2: numero(v, "x2"),
        y2: numero(v, "y2"),
    }
}

fn lugar(v: &Valor) -> Place {
    if campo(v, "element_id").is_some() {
        Place::Element(numero(v, "element_id"))
    } else {
        Place::Point(ponto(v, "x", "y"))
    }
}

pub fn acao(v: &Valor) -> Action {
    let kind = texto(v, "action");
    let what = match kind.as_str() {
        "click" => Do::Click(lugar(v)),
        "double_click" => Do::DoubleClick(lugar(v)),
        "right_click" => Do::RightClick(lugar(v)),
        "hover" => Do::Hover(lugar(v)),
        "drag" => Do::Drag {
            from: ponto(v, "x", "y"),
            to: ponto(v, "to_x", "to_y"),
        },
        "scroll" => Do::Scroll {
            at: ponto(v, "x", "y"),
            amount: numero(v, "amount"),
            axis: Axis::de_nome(&texto(v, "axis")).unwrap_or_default(),
        },
        "key" => Do::Key(texto(v, "key")),
        "hotkey" => Do::Hotkey(texto(v, "keys")),
        "type" => Do::Type {
            text: texto(v, "text"),
            submit: ligado(v, "submit"),
            clear: ligado(v, "clear"),
        },
        "zoom" => Do::Zoom(area(v)),
        "highlight" if campo(v, "x1").is_some() => Do::HighlightArea(area(v)),
        "highlight" => Do::HighlightPlace(lugar(v)),
        "done" => Do::Done,
        "ask" => Do::Ask,
        "focus_window" => Do::FocusWindow(numero(v, "window_id")),
        "switch_tab" => Do::SwitchTab(numero(v, "tab_id")),
        "open_app" => Do::OpenApp(texto(v, "name")),
        "open_url" => Do::OpenUrl(texto(v, "url")),
        "wait" => Do::Wait(numero(v, "ms")),
        outra => panic!("ação desconhecida nas provas: {outra:?}"),
    };
    let nomeado = |nome: &str| campo(v, nome).and_then(Valor::as_str);
    Action {
        what,
        reason: texto(v, "reason"),
        effect: nomeado("effect").map_or(Effect::None, |n| {
            Effect::de_nome(n).unwrap_or_else(|| panic!("efeito desconhecido: {n}"))
        }),
        expect: nomeado("expect")
            .map(|n| Expect::de_nome(n).unwrap_or_else(|| panic!("expect desconhecido: {n}"))),
        target: nomeado("target")
            .map(|n| Target::de_nome(n).unwrap_or_else(|| panic!("target desconhecido: {n}"))),
    }
}

pub fn acoes(v: &Valor) -> Vec<Action> {
    v.as_lista()
        .expect("lista de ações")
        .iter()
        .map(acao)
        .collect()
}

pub fn plano(v: &Valor) -> Plan {
    match campo(v, "steps") {
        Some(steps) => Plan::Steps {
            steps: acoes(steps),
            reason: texto(v, "reason"),
        },
        None => Plan::One(acao(v)),
    }
}

pub fn aba(v: &Valor) -> TabInfo {
    TabInfo {
        id: numero(v, "id"),
        window_id: numero(v, "window_id"),
        title: texto(v, "title"),
        active: ligado(v, "active"),
    }
}

fn itens(v: Option<&Valor>) -> &[Valor] {
    match v {
        Some(Valor::Tupla(itens) | Valor::Lista(itens)) => itens,
        _ => &[],
    }
}

fn retangulo(v: Option<&Valor>) -> Rect {
    let n = |i: usize| {
        let n = itens(v).get(i).and_then(Valor::as_i64).unwrap_or(0);
        i32::try_from(n).expect("retângulo fora do i32")
    };
    Rect {
        left: n(0),
        top: n(1),
        right: n(2),
        bottom: n(3),
    }
}

pub fn elemento(v: &Valor) -> UIElement {
    let states = campo(v, "states");
    let estado = |nome: &str| states.is_some_and(|s| ligado(s, nome));
    let patterns = if estado("readonly") {
        vec![Pattern::Value { readonly: true }]
    } else {
        Vec::new()
    };
    UIElement {
        element_id: numero(v, "element_id"),
        role: texto(v, "role"),
        name: texto(v, "name"),
        rect: retangulo(campo(v, "rect")),
        rel_rect: retangulo(campo(v, "rel_rect")),
        clickable: None,
        patterns,
        password: estado("password"),
        runtime_id: itens(campo(v, "runtime_id"))
            .iter()
            .map(|n| i32::try_from(n.as_i64().expect("runtime_id")).expect("runtime_id"))
            .collect(),
    }
}
