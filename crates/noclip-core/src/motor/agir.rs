//! A última conferência e o gesto.

use super::*;
use julgar::{Hit, browser};
fn field(screen: &mut dyn Screen, o: &Observation, expected: Option<&UIElement>) -> bool {
    let Some(e) = expected.filter(|e| !e.runtime_id.is_empty() && o.fg.is_some()) else {
        return false;
    };
    let f = screen.focused(hwnd(o.fg.as_ref()));
    f.available
        && f.focused
        && f.is_editable
        && f.is_enabled
        && !f.is_password
        && f.role == "Edit"
        && f.name == e.name
        && f.runtime_id == e.runtime_id
}

/// `strict` é o atalho: precisa ser o mesmo botão. Sem ele, só uma troca clara conta, porque há
/// programa que responde pela metade.
fn point_still_matches(screen: &mut dyn Screen, p: &Hit, strict: bool) -> bool {
    let (x, y) = p.at;
    let after = screen.window_at(x, y);
    if (strict || after.is_some())
        && p.win.is_some()
        && hwnd(after.as_ref()) != hwnd(p.win.as_ref())
    {
        return false;
    }
    if screen.over_own_ui(x, y) {
        return !strict;
    }
    let n = screen.at_point(x, y);
    if !n.available {
        return !strict;
    }
    if n.is_password != p.password {
        return false;
    }
    if strict {
        return n.is_enabled && n.name == p.live.name && n.role == p.live.role;
    }
    let trocou =
        |antes: &str, agora: &str| !antes.is_empty() && !agora.is_empty() && antes != agora;
    !trocou(&p.live.name, &n.name) && !trocou(&p.live.role, &n.role)
}

fn failed(msg: &str) -> DiagError {
    DiagError::new("NOCLIP-E07", "target", msg)
}

impl Motor<'_> {
    pub fn field_focused(&mut self, o: &Observation) -> bool {
        field(self.screen, o, self.task.search_field.as_ref())
    }
    pub(super) fn verify_unchanged_after_confirm(
        &mut self,
        a: &Action,
        o: &Observation,
        c: &Context,
    ) -> Res<bool> {
        match a.what {
            Do::OpenApp(_) | Do::OpenUrl(_) | Do::Wait(_) | Do::SwitchTab(_) => return Ok(true),
            Do::FocusWindow(id) => {
                return Ok(
                    hwnd(self.screen.window(id).as_ref()) == hwnd(c.win.as_ref())
                        && c.win.is_some(),
                );
            }
            _ => {}
        }
        if let Some(h) = hwnd(o.fg.as_ref()) {
            self.controle.guard(o.revision)?;
            self.screen.focus(h);
        }
        let img = self.grab(o.region)?;
        for p in &c.points {
            if !same(
                &o.img,
                &img,
                (p.at.0 - o.region.left, p.at.1 - o.region.top),
            ) || !point_still_matches(self.screen, p, false)
            {
                return Ok(false);
            }
        }
        if let Some(f) = &c.focus {
            let h = hwnd(self.screen.foreground().as_ref());
            if h != hwnd(c.win.as_ref()) {
                return Ok(false);
            }
            let n = self.screen.focused(h);
            if n.available
                && (n.is_password != f.is_password
                    || !f.name.is_empty() && !n.name.is_empty() && f.name != n.name)
            {
                return Ok(false);
            }
            return Ok(quadro::frames_similar(&o.img, &img));
        }
        Ok(true)
    }
    pub(super) fn mark_first_action(&mut self) {
        if !self.task.first {
            self.task.first = true;
            self.record("first_action", self.task.started)
        }
    }

    /// Espera a janela aberta aparecer e a traz para a frente.
    fn wait_window(
        &mut self,
        before: &[WindowInfo],
        prev: Option<isize>,
        url: bool,
        short: bool,
        rev: u64,
    ) -> Res<()> {
        let start = self.clock.now();
        let end = start
            + ms(if short && !self.task.continuing_search {
                500
            } else {
                5000
            });
        let mut tried = false;
        while self.clock.now() < end {
            self.controle.guard(rev)?;
            let fg = if !url {
                self.screen.foreground().filter(|w| Some(w.hwnd) != prev)
            } else {
                None
            };
            let windows = self.screen.windows();
            let old = |w: &WindowInfo| before.iter().find(|b| b.hwnd == w.hwnd);
            let w = fg
                .as_ref()
                .or_else(|| windows.iter().find(|w| old(w).is_none()))
                .or_else(|| {
                    windows.iter().find(|w| {
                        url && browser(&w.app)
                            && old(w)
                                .is_some_and(|b| b.title != w.title || b.minimized && !w.minimized)
                    })
                });
            let h = hwnd(w).or_else(|| {
                if url {
                    hwnd(
                        self.screen
                            .foreground()
                            .filter(|w| Some(w.hwnd) != prev && browser(&w.app))
                            .as_ref(),
                    )
                } else {
                    None
                }
            });
            if let Some(h) = h {
                self.controle.guard(rev)?;
                self.screen.focus(h);
                break;
            }
            if url
                && !tried
                && self.clock.now() - start >= ms(600)
                && let Some(w) = windows.iter().find(|w| browser(&w.app))
            {
                self.controle.guard(rev)?;
                self.screen.focus(w.hwnd);
                tried = true
            }
            self.sleep_checked(ms(40), rev)?
        }
        Ok(())
    }
    pub(super) fn execute_physical(
        &mut self,
        a: &Action,
        o: &Observation,
        c: &Context,
        short: bool,
    ) -> Res<()> {
        let rev = o.revision;
        let control = &self.controle;
        let mut check = || control.guard(rev);
        check()?;
        let glide = self.config.glide_ms as u32;
        let glide = if short { glide.min(45) } else { glide };
        match &a.what {
            Do::Wait(n) => self.sleep_checked(ms(*n as u64), rev),
            Do::FocusWindow(_) => {
                if c.win.as_ref().is_some_and(|w| self.screen.focus(w.hwnd)) {
                    Ok(())
                } else {
                    Err(failed("Não consegui trazer a janela para a frente"))
                }
            }
            Do::SwitchTab(id) => {
                if self.screen.select_tab(*id) {
                    return Ok(());
                }
                check()?;
                if !short && let Some(at) = self.screen.tab_point(*id) {
                    check()?;
                    return self.hands.click(at, Click::Left, glide, &mut check, None);
                }
                Err(failed("Não consegui verificar a aba"))
            }
            Do::OpenApp(n) | Do::OpenUrl(n) => {
                let before = self.screen.windows();
                let prev = hwnd(self.screen.foreground().as_ref());
                check()?;
                let url = matches!(a.what, Do::OpenUrl(_));
                if url {
                    if !self.screen.open_url(n) {
                        return Err(failed("Não consegui abrir o endereço"));
                    }
                } else if self
                    .screen
                    .open_app(c.canonical.as_ref().unwrap_or(n))
                    .is_none()
                {
                    return Err(failed("Aplicativo não encontrado"));
                }
                self.mark_first_action();
                // Já abriu. Se a pessoa assumiu ou cancelou na espera, quem chamou confere em seguida.
                let _ = self.wait_window(&before, prev, url, short, rev);
                Ok(())
            }
            Do::Click(place)
            | Do::DoubleClick(place)
            | Do::RightClick(place)
            | Do::Hover(place) => {
                let p = &c.points[0];
                let kind = match a.what {
                    Do::DoubleClick(_) => Click::Double,
                    Do::RightClick(_) => Click::Right,
                    Do::Hover(_) => Click::Hover,
                    _ => Click::Left,
                };
                let strict = short && matches!(place, Place::Element(_));
                let mut before = || {
                    control.guard(rev)?;
                    if !point_still_matches(self.screen, p, true)
                        || hwnd(self.screen.foreground().as_ref()) != hwnd(o.fg.as_ref())
                    {
                        return Err(failed("O botão mudou antes do clique"));
                    }
                    control.guard(rev)
                };
                // Fora do atalho não confere aqui: muito botão muda de nome só de receber o ponteiro.
                let before: Option<Check<'_>> = if strict { Some(&mut before) } else { None };
                self.hands.click(p.at, kind, glide, &mut check, before)
            }
            Do::Drag { .. } => self
                .hands
                .drag(c.points[0].at, c.points[1].at, glide, &mut check),
            Do::Scroll { amount, axis, .. } => {
                self.hands
                    .scroll(c.points[0].at, i32::from(*amount), *axis, glide, &mut check)
            }
            Do::Type {
                text,
                clear,
                submit,
            } => self.hands.type_text(text, *clear, *submit, &mut || {
                check()?;
                if short && !field(self.screen, o, self.task.search_field.as_ref()) {
                    return Err(DiagError::new(
                        "NOCLIP-E03",
                        "focus",
                        "O campo de busca mudou.",
                    ));
                }
                check()
            }),
            Do::Key(k) => self.hands.press_key(k, &mut check),
            Do::Hotkey(k) => self.hands.press_hotkey(k, &mut check),
            _ => Err(failed("Ação desconhecida")),
        }
    }
}
