//! Mostrar só desenha o destaque na tela atual.
use super::*;
use crate::{memoria::Memoria, prompt, voz::Wav};

fn center(r: Rect) -> XY {
    (
        elementos::floor_div2(i64::from(r.left) + i64::from(r.right)),
        elementos::floor_div2(i64::from(r.top) + i64::from(r.bottom)),
    )
}

fn target(o: &Observation, a: &Do) -> (Option<Rect>, Option<XY>) {
    let r = match *a {
        Do::HighlightPlace(Place::Element(id)) => o
            .elements
            .iter()
            .find(|e| e.element_id == id)
            .map(|e| e.rect)
            .filter(valid),
        Do::HighlightArea(b) | Do::Zoom(b) => {
            let x = |v: u16| {
                o.region.left
                    + (f64::from(v) * f64::from(o.img.width) / 1000.).round_ties_even() as i32
            };
            let y = |v: u16| {
                o.region.top
                    + (f64::from(v) * f64::from(o.img.height) / 1000.).round_ties_even() as i32
            };
            Some(Rect {
                left: x(b.x1),
                top: y(b.y1),
                right: x(b.x2),
                bottom: y(b.y2),
            })
        }
        Do::HighlightPlace(Place::Point(p)) => {
            let (x, y) = coords(o, p, None);
            let r = elementos::node_at(&o.elements, x, y)
                .map(|e| e.rect)
                .filter(valid)
                .unwrap_or(Rect {
                    left: x - 28,
                    top: y - 20,
                    right: x + 28,
                    bottom: y + 20,
                });
            return (Some(r), Some((x, y)));
        }
        _ => None,
    };
    (r, r.map(center))
}

impl Motor<'_> {
    /// A vigia ouve só Esc. O desenho continua depois do fim da tarefa.
    pub fn run_mostrar(
        &mut self,
        model: &mut dyn Model,
        mem: &mut Memoria,
        task: &str,
        audio: Option<&Wav>,
    ) -> Res<(DoneKind, String)> {
        self.task = Tarefa {
            id: self.task.id,
            started: self.clock.now(),
            ..Default::default()
        };
        self.controle.arm(false);
        self.hands.watch(true);
        self.hands.arm(false);
        let result = self.mostrar(model, task, audio);
        self.hands.watch(false);
        self.controle.arm(true);
        self.finish(mem, task, audio.is_some(), result)
    }
    fn mostrar(
        &mut self,
        model: &mut dyn Model,
        task: &str,
        audio: Option<&Wav>,
    ) -> Res<(DoneKind, String)> {
        self.activity("Observando a tela…", Icon::Olho, Phase::Pensando);
        let start = self.clock.now();
        let o = self.observe(false, true)?;
        if audio.is_none()
            && let Some(a) = self.show_target(task, &o)?
        {
            self.record("vision", start);
            let (r, at) = target(&o, &a.what);
            self.hands.point_out(o.region, r, at, &a.reason);
            return Ok((DoneKind::Done, a.reason));
        }
        let mut note = String::new();
        if let Some(limit) = self.ensure_session(model, &mut note)? {
            return Ok((DoneKind::Limit, limit));
        }
        let size = (o.img.width as i32, o.img.height as i32);
        let controls = elementos::compact_list(&o.elements, Some(size));
        let encode = self.clock.now();
        let image = self.screen.picture(&o.img, &[], o.region)?;
        self.record("encode", encode);
        self.record("vision", start);
        self.metrics.inc("gemini_tasks", 1);
        self.metrics.motivo_ia("show");
        let mut first = true;
        let a = loop {
            let uid = laco::uid();
            let prompt = prompt::build_mostrar(task, &uid, &controls, &note);
            let unheard = std::mem::take(&mut first) || model.turns() == 0;
            let answer = self.ask(
                model,
                Turn {
                    prompt: &prompt,
                    image: Some(&image),
                    audio: audio.filter(|_| unheard),
                },
                &uid,
                plano::PlanOptions {
                    mode: Mode::Mostrar,
                    ..Default::default()
                },
            );
            self.controle.check()?;
            let e = match answer {
                Ok(Plan::One(a)) => break a,
                Ok(Plan::Steps { .. }) => "um passo por vez".into(),
                Err(ModelError::Retry(e)) => e,
                Err(e) => return Err(self.model_error(e)),
            };
            if let Some(limit) = self.plan_retry(&e, &mut note) {
                return Ok((DoneKind::Limit, limit));
            }
        };
        if a.what == Do::Ask {
            return Ok((DoneKind::Ask, a.reason));
        }
        let (r, at) = target(&o, &a.what);
        self.hands.point_out(o.region, r, at, &a.reason);
        Ok((DoneKind::Done, a.reason))
    }
}
