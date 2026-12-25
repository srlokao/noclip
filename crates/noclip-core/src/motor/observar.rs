//! A foto, os controles e a espera da tela.

use super::*;
impl Motor<'_> {
    pub fn compute_region(&mut self, fg: Option<&WindowInfo>) -> Res<(Rect, Vec<isize>)> {
        let h = hwnd(fg);
        let mon = self
            .screen
            .monitor_rect(h)
            .or_else(|_| self.screen.monitor_rect(None))?;
        let mut extra = h.map(|h| self.screen.popups(h)).unwrap_or_default();
        extra.retain(|x| *x != 0);
        let Some(mut r) = fg
            .and_then(|w| w.rect)
            .filter(valid)
            .filter(|_| self.config.capture_scope != "monitor")
        else {
            return Ok((mon, extra));
        };
        if let Some(owner) = h.and_then(|h| self.screen.owner(h))
            && owner != 0
            && Some(owner) != h
            && !extra.contains(&owner)
        {
            extra.push(owner)
        }
        for &p in &extra {
            if let Some(b) = self.screen.frame_rect(p).filter(valid) {
                r.left = r.left.min(b.left);
                r.top = r.top.min(b.top);
                r.right = r.right.max(b.right);
                r.bottom = r.bottom.max(b.bottom)
            }
        }
        r = elementos::rect_intersection(r, mon);
        if r.right.saturating_sub(r.left) < 4 || r.bottom.saturating_sub(r.top) < 4 {
            r = mon
        }
        Ok((r, extra))
    }
    pub(super) fn grab(&mut self, r: Rect) -> Res<Frame> {
        self.controle.check()?;
        let start = self.clock.now();
        self.screen.mark();
        let img = self.screen.grab(r);
        self.record("capture", start);
        self.controle.check()?;
        img
    }

    pub fn observe(&mut self, need_model_payload: bool, need_controls: bool) -> Res<Observation> {
        self.observe_zoom(need_model_payload, need_controls, None)
            .map(|(o, _)| o)
    }

    pub(super) fn observe_zoom(
        &mut self,
        need_model_payload: bool,
        need_controls: bool,
        zoom: Option<super::laco::Zoom>,
    ) -> Res<(Observation, Option<Rect>)> {
        self.controle.check()?;
        let mut subbox = None;
        let revision = self.controle.revision();
        let fg = self.screen.foreground();
        let (region, popups) = self.compute_region(fg.as_ref())?;
        let img = self.grab(region)?;
        let recent = self.task.recent_controls.take();
        let mut elements = vec![];
        if need_controls
            && self.config.enable_uia
            && let Some(w) = &fg
        {
            let start = self.clock.now();
            if let Some(r) = recent
                && start.saturating_sub(r.at) < ms(300)
                && r.obs
                    .fg
                    .as_ref()
                    .is_some_and(|p| p.hwnd == w.hwnd && p.title == w.title)
                && r.obs.region == region
                && r.obs.popups == popups
                && r.revision == revision
                && r.obs.img == img
            {
                elements = r.obs.elements;
            } else {
                elements = self.screen.elements(w.hwnd, region, &popups);
            }
            self.record("uia", start)
        }
        let (mut windows, mut tabs, mut elements_text, mut image_block) =
            (vec![], vec![], String::new(), None);
        if need_model_payload {
            if !elements.is_empty() {
                elements_text =
                    elementos::compact_list(&elements, Some((img.width as i32, img.height as i32)))
            }
            let start = self.clock.now();
            windows = self.screen.windows();
            tabs = self.screen.tabs(false);
            self.record("tabs", start);
            let start = self.clock.now();
            image_block = Some(
                if let Some(z) = zoom.filter(|z| z.hwnd == hwnd(fg.as_ref()) && z.region == region)
                {
                    let (image, b) = self.screen.zoom(&img, z.area)?;
                    subbox = Some(b);
                    image
                } else {
                    self.screen.picture(
                        &img,
                        if self.config.som_enabled && elements.len() <= 60 {
                            &elements
                        } else {
                            &[]
                        },
                        region,
                    )?
                },
            );
            self.record("encode", start)
        }
        let (windows_text, tabs_text) = if need_model_payload {
            descrever::describe(&windows, &tabs)
        } else {
            Default::default()
        };
        let active_text = fg.as_ref().map_or_else(
            || "nenhuma".into(),
            |w| format!("[{}] {} — {}", w.id, w.app, w.title),
        );
        self.controle.check()?;
        Ok((
            Observation {
                fg,
                region,
                popups,
                img,
                elements,
                elements_text,
                windows,
                tabs,
                windows_text,
                tabs_text,
                active_text,
                image_block,
                revision,
            },
            subbox,
        ))
    }
    pub(super) fn resolve_point(
        &mut self,
        o: &Observation,
        p: Place,
        b: Option<Rect>,
    ) -> Option<(XY, Option<UIElement>)> {
        match p {
            Place::Point(p) => Some((coords(o, p, b), None)),
            Place::Element(id) => {
                let old = o.elements.iter().find(|e| e.element_id == id)?;
                // Sem resposta (campo de senha, janela lenta) vale a posição lida: a foto da
                // vizinhança e o que está embaixo do ponto ainda são conferidos.
                let e =
                    o.fg.as_ref()
                        .and_then(|w| self.screen.verify(id, w.hwnd, o.region))
                        .unwrap_or_else(|| old.clone());
                let r = e.rect;
                let at = e.clickable.or_else(|| {
                    valid(&r).then(|| {
                        (
                            elementos::floor_div2(r.left as i64 + r.right as i64),
                            elementos::floor_div2(r.top as i64 + r.bottom as i64),
                        )
                    })
                })?;
                Some((at, Some(e)))
            }
        }
    }

    /// A vizinhança muda sem parar: é vídeo, jogo ou animação, não um alvo que fugiu.
    pub(super) fn restless(&mut self, o: &Observation, px: XY) -> Res<bool> {
        let mut last = &o.img;
        let mut frame;
        for _ in 0..3 {
            self.sleep_checked(ms(120), o.revision)?;
            let next = self.grab(o.region)?;
            if same(last, &next, px) {
                return Ok(false);
            }
            frame = next;
            last = &frame
        }
        Ok(true)
    }

    /// Olha a tela por até 20 s, sem chamar a IA, e volta assim que algo muda. Um cursor piscando
    /// não conta.
    pub fn watch(&mut self, o: &Observation) -> Res<()> {
        let reference = quadro::thumbnail(&o.img);
        let end = self.clock.now() + ms(20000);
        while self.clock.now() < end && !self.controle.needs_reobserve() {
            let next = quadro::thumbnail(&self.grab(o.region)?);
            if quadro::changed_blocks(&reference, &next)
                .into_iter()
                .filter(|x| *x)
                .count()
                > 2
            {
                break;
            }
            self.sleep_checked(ms(250), o.revision)?
        }
        Ok(())
    }

    /// Espera a tela assentar depois do passo e diz se ela mudou.
    pub(super) fn settle_step(
        &mut self,
        a: &Action,
        o: &Observation,
        nav: bool,
    ) -> Res<(Frame, bool)> {
        let mut window_changed = false;
        let r = if nav {
            let fg = self.screen.foreground();
            window_changed = hwnd(fg.as_ref()) != hwnd(o.fg.as_ref())
                || fg.as_ref().map(|w| &w.title) != o.fg.as_ref().map(|w| &w.title);
            self.compute_region(fg.as_ref())?.0
        } else {
            o.region
        };
        let initial;
        let prev = if matches!(a.what, Do::OpenApp(_) | Do::OpenUrl(_)) {
            initial = self.grab(r)?;
            &initial
        } else {
            &o.img
        };
        let start = self.clock.now();
        let clock = self.clock;
        let metrics = self.metrics;
        let screen = RefCell::new(&mut *self.screen);
        let mark = Cell::new(None);
        let max = self.config.settle_max_ms as u64;
        let cfg = quadro::SettleConfig {
            max_ms: if nav { max.min(300) } else { max },
            poll_ms: self.config.settle_poll_ms as u64,
            ..Default::default()
        };
        let result = quadro::settle(
            prev,
            cfg,
            || {
                self.controle.guard(o.revision)?;
                let t = clock.now();
                let mut s = screen.borrow_mut();
                mark.set(Some(s.mark()));
                let img = s.grab(r);
                metrics.record("capture", (clock.now() - t).as_secs_f64() * 1000.);
                img
            },
            || clock.now(),
            |d| {
                self.controle.guard(o.revision).is_ok()
                    && clock.sleep(d, &self.cancel)
                    && self.controle.guard(o.revision).is_ok()
            },
            Some(|| {
                mark.get()
                    .and_then(|m| screen.borrow_mut().changed_since(m, r))
            }),
        );
        self.record("settle", start);
        self.controle.guard(o.revision)?;
        result
            .map(|(img, changed)| (img, changed || window_changed))
            .map_err(|e| match e {
                quadro::SettleError::Cancelled => self.cancel_error(),
                quadro::SettleError::Capture(e) => e,
            })
    }
}
