//! O que está embaixo do alvo e o que a política acha disso.

use super::*;
pub(super) fn browser(app: &str) -> bool {
    matches!(
        app,
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "opera.exe"
            | "opera_gx.exe"
            | "brave.exe"
            | "vivaldi.exe"
            | "chromium.exe"
            | "iexplore.exe"
            | "arc.exe"
            | "librewolf.exe"
            | "waterfox.exe"
            | "applicationframehost.exe"
    )
}

fn is_address_bar(app: &str, title: &str, name: &str, role: &str) -> bool {
    let app = app.to_lowercase();
    let n = name.to_lowercase();
    let named = n.contains("endereço")
        || n.contains("endereco")
        || n.contains("address")
        || n.contains("omnibox")
        || n.split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|s| s == "url");
    match app.as_str() {
        "searchhost.exe" | "searchapp.exe" | "searchui.exe" | "startmenuexperiencehost.exe" => true,
        "explorer.exe" => {
            named || matches!(title.trim().to_lowercase().as_str(), "run" | "executar")
        }
        _ => {
            browser(&app)
                && (named
                    || name.is_empty()
                        && matches!(role.to_lowercase().as_str(), "" | "edit" | "combobox"))
        }
    }
}

fn stricter(a: Decision, b: Decision) -> Decision {
    let rank = |level| match level {
        Level::Allow => 0,
        Level::Confirm => 1,
        Level::User => 2,
        Level::Block => 3,
    };
    if rank(b.level) > rank(a.level) { b } else { a }
}

/// O que já foi digitado ou colado na barra de endereço, para um endereço em pedaços ser julgado
/// inteiro.
#[derive(Default)]
pub struct Endereco {
    h: isize,
    buf: String,
    pasted: bool,
}

impl Endereco {
    pub fn judge_address_bar_extra(
        &mut self,
        h: isize,
        q: &Pergunta<'_>,
        mut d: Decision,
    ) -> Decision {
        if !is_address_bar(q.app, q.title, q.focused_name, q.focused_role) {
            *self = Self::default();
            return d;
        }
        if self.h != h {
            *self = Self {
                h,
                ..Default::default()
            }
        }
        let mut candidate = None;
        let paste = match &q.action.what {
            Do::Type {
                text,
                submit,
                clear,
            } => {
                if !clear && !self.buf.is_empty() {
                    let mut a = q.action.clone();
                    a.what = Do::Type {
                        text: self.buf.clone() + text,
                        submit: *submit,
                        clear: false,
                    };
                    candidate = Some(a)
                }
                *submit && !*clear && self.pasted
            }
            Do::Key(k) if k == "enter" => {
                if !self.pasted && !self.buf.is_empty() {
                    candidate = Some(Action::new(
                        Do::Type {
                            text: self.buf.clone(),
                            submit: true,
                            clear: false,
                        },
                        &q.action.reason,
                    ))
                }
                self.pasted
            }
            _ => false,
        };
        if let Some(a) = candidate {
            d = stricter(
                d,
                politica::decide(&Pergunta {
                    action: &a,
                    typed: "",
                    ..*q
                }),
            )
        }
        if paste {
            d = stricter(
                d,
                Decision {
                    question: "Abrir o endereço colado na barra?".into(),
                    ok_label: "Abrir".into(),
                    icon: Icon::Link,
                    ..Decision::new(Level::Confirm)
                },
            )
        }
        d
    }

    pub fn update_addr_after_step(&mut self, a: &Action, w: Option<&WindowInfo>, f: &FocusInfo) {
        let Some(w) = w.filter(|w| is_address_bar(&w.app, &w.title, &f.name, &f.role)) else {
            *self = Self::default();
            return;
        };
        self.h = w.hwnd;
        match &a.what {
            Do::Type {
                text,
                submit,
                clear,
            } => {
                if *clear {
                    self.buf.clear();
                    self.pasted = false
                }
                self.buf.push_str(text);
                if *submit {
                    *self = Self::default()
                }
            }
            Do::Hotkey(k) if k == "ctrl+v" => self.pasted = true,
            Do::Key(k) if k == "enter" => *self = Self::default(),
            _ => {}
        }
    }
}

/// O que se sabe do alvo na hora de julgar o passo.
#[derive(Default)]
pub(super) struct Context {
    pub points: Vec<Hit>,
    pub win: Option<WindowInfo>,
    pub focus: Option<FocusInfo>,
    pub canonical: Option<String>,
}

/// Um ponto da tela e quem está embaixo dele. Cada fonte é julgada sozinha, sem misturar o nome de
/// uma com o papel da outra.
pub(super) struct Hit {
    pub at: XY,
    pub win: Option<WindowInfo>,
    pub live: PointInfo,
    own: bool,
    focus: FocusInfo,
    sources: Vec<PointInfo>,
    pub password: bool,
}

impl Hit {
    /// Num atalho ninguém olhou a imagem: o botão precisa ser exatamente o que foi lido.
    pub fn matches(&self, o: &Observation, id: u32, el: Option<&UIElement>) -> bool {
        !self.own
            && !self.password
            && self.live.available
            && self.live.is_enabled
            && o.fg.is_some()
            && hwnd(self.win.as_ref()) == hwnd(o.fg.as_ref())
            && o.elements
                .iter()
                .find(|e| e.element_id == id)
                .is_some_and(|e| {
                    self.live.name == e.name
                        && self.live.role == e.role
                        && el.is_some_and(|v| {
                            v.name == e.name && v.role == e.role && v.rect == e.rect
                        })
                })
    }
}

impl Context {
    /// O passo já dado, do jeito que entra no histórico da IA. Nunca leva o texto digitado.
    pub fn feito(&self, a: &Action) -> String {
        let em = |nome: Option<&str>| match nome {
            Some(n) if !n.is_empty() => format!(" em '{n}'"),
            _ => String::new(),
        };
        let alvo = || {
            em(self.points.first().and_then(|p| {
                p.sources
                    .iter()
                    .map(|s| s.name.as_str())
                    .find(|n| !n.is_empty())
            }))
        };
        match &a.what {
            Do::Click(_) => format!("clicou{}", alvo()),
            Do::DoubleClick(_) => format!("deu duplo clique{}", alvo()),
            Do::RightClick(_) => format!("clicou com botão direito{}", alvo()),
            Do::Hover(_) => format!("passou o mouse{}", alvo()),
            Do::Drag { .. } => "arrastou na tela".into(),
            Do::Scroll { .. } => "rolou a tela".into(),
            Do::Type { .. } => format!(
                "digitou{}",
                em(self.focus.as_ref().map(|f| f.name.as_str()))
            ),
            Do::Key(k) => format!("apertou {k}"),
            Do::Hotkey(k) => format!("usou {k}"),
            Do::Wait(n) => format!("aguardou {n} ms"),
            Do::FocusWindow(_) => format!(
                "trouxe '{}' para a frente",
                self.win.as_ref().map_or("", |w| &w.title)
            ),
            Do::SwitchTab(id) => format!("trocou para a aba #{id}"),
            Do::OpenApp(n) => format!("abriu {}", self.canonical.as_ref().unwrap_or(n)),
            Do::OpenUrl(u) => format!("abriu {}", u.chars().take(80).collect::<String>()),
            _ => plano::describe(a),
        }
    }

    pub fn key(&self, a: &Action, o: &Observation) -> Key {
        let sig = match &a.what {
            Do::Type {
                text,
                submit,
                clear,
            } => format!(
                "{submit}{clear}{}",
                text.chars().take(40).collect::<String>()
            ),
            Do::OpenApp(n) => self.canonical.as_ref().unwrap_or(n).to_lowercase(),
            Do::Key(k) | Do::Hotkey(k) | Do::OpenUrl(k) => k.clone(),
            Do::FocusWindow(i) | Do::SwitchTab(i) => i.to_string(),
            _ => self
                .points
                .first()
                .map(|p| {
                    format!(
                        "{},{},{}",
                        p.at.0.div_euclid(12),
                        p.at.1.div_euclid(12),
                        self.points.get(1).map_or(0, |d| d.at.0.div_euclid(12))
                    )
                })
                .unwrap_or_default(),
        };
        let w = o.fg.as_ref();
        (
            w.map(|w| w.app.clone()).unwrap_or_default(),
            w.map(|w| w.title.chars().take(48).collect())
                .unwrap_or_default(),
            quadro::state_fingerprint(&o.img),
            std::mem::discriminant(&a.what),
            sig,
        )
    }
}

impl Motor<'_> {
    pub(super) fn inspect_point_context(
        &mut self,
        o: &Observation,
        at: XY,
        el: Option<&UIElement>,
    ) -> Hit {
        let (x, y) = at;
        let win = self.screen.window_at(x, y).or_else(|| o.fg.clone());
        let own = self.screen.over_own_ui(x, y);
        let live = if own {
            PointInfo::default()
        } else {
            self.screen.at_point(x, y)
        };
        let mut sources = vec![];
        if live.available {
            sources.push(live.clone())
        }
        for e in [elementos::node_at(&o.elements, x, y), el]
            .into_iter()
            .flatten()
        {
            let s = PointInfo {
                name: e.name.clone(),
                role: e.role.clone(),
                is_password: e.password,
                available: true,
                ..Default::default()
            };
            if !sources.contains(&s) {
                sources.push(s)
            }
        }
        if sources.is_empty() {
            sources.push(PointInfo::default())
        }
        let password = sources.iter().any(|s| s.is_password);
        let focus = self.screen.focused(hwnd(win.as_ref()));
        Hit {
            at,
            win,
            own,
            live,
            sources,
            focus,
            password,
        }
    }
    pub(super) fn judge_step(&mut self, a: &Action, o: &Observation, c: &Context) -> Decision {
        let base = Pergunta {
            task: &self.task.pedido,
            confirm_all: self.task.confirm_all,
            ..Pergunta::nova(a)
        };
        if !c.points.is_empty() {
            let mut d = Decision::new(Level::Allow);
            for p in &c.points {
                let w = p.win.as_ref();
                for s in &p.sources {
                    d = stricter(
                        d,
                        politica::decide(&Pergunta {
                            app: w.map_or("", |w| &w.app),
                            title: w.map_or("", |w| &w.title),
                            control_name: &s.name,
                            control_role: &s.role,
                            is_password: p.password,
                            focused_name: &p.focus.name,
                            focused_role: &p.focus.role,
                            focused_is_password: p.focus.is_password,
                            typed: &self.task.typed,
                            ..base
                        }),
                    )
                }
                if p.own
                    && p.sources.iter().all(|s| s.name.is_empty())
                    && matches!(a.what, Do::Click(_) | Do::DoubleClick(_))
                {
                    d = stricter(
                        d,
                        Decision {
                            question: "O alvo está atrás da cápsula do Noclip. Posso clicar?"
                                .into(),
                            detail: plano::describe(a),
                            ok_label: "Clicar".into(),
                            ..Decision::new(Level::Confirm)
                        },
                    )
                }
            }
            return d;
        }
        let w = c.win.as_ref().or(o.fg.as_ref());
        let mut q = Pergunta {
            app: w.map_or("", |w| &w.app),
            title: w.map_or("", |w| &w.title),
            ..base
        };
        if let Some(f) = &c.focus {
            q.focused_name = &f.name;
            q.focused_role = &f.role;
            q.focused_is_password = f.is_password;
            q.typed = &self.task.typed;
            return self.task.addr.judge_address_bar_extra(
                hwnd(w).unwrap_or_default(),
                &q,
                politica::decide(&q),
            );
        }
        let d = politica::decide(&q);
        if let Some(n) = &c.canonical
            && matches!(&a.what,Do::OpenApp(old) if old!=n)
        {
            let mut other = a.clone();
            other.what = Do::OpenApp(n.clone());
            return stricter(
                d,
                politica::decide(&Pergunta {
                    action: &other,
                    ..q
                }),
            );
        }
        d
    }
}
