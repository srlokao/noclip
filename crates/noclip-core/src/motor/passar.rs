//! Passa um trabalho de programação a um agente, com a licença da pessoa para a pasta.
use super::*;
use crate::agente::{self, Agente, Pasta, PedidoAgente};

/// O pedido da pessoa quando ela só falou: a gravação não vira texto aqui.
const FALADOS: [&str; 2] = [crate::capsula::AUDIO_TASK, crate::capsula::AUDIO_STEER];

impl Motor<'_> {
    /// O que os agentes têm a dizer à IA neste turno.
    pub(super) fn agentes_texto(&mut self) -> String {
        self.agentes
            .as_mut()
            .map(|a| a.resumo())
            .unwrap_or_default()
    }

    pub(super) fn parar_agente(&mut self) -> StepResult {
        let parou = self.agentes.as_mut().is_some_and(|a| a.parar());
        self.task.outcome = "moved";
        self.task.history.push(
            if parou {
                "mandou o agente parar"
            } else {
                "nenhum agente estava trabalhando"
            }
            .into(),
        );
        StepResult::Ok(String::new())
    }

    pub(super) fn passar_agente(
        &mut self,
        quem: Option<Agente>,
        folder: &str,
        text: &str,
        resume: bool,
    ) -> Res<StepResult> {
        let fim = |s: &str| Ok(StepResult::Done(DoneKind::Error, s.into()));
        let Some(agentes) = self.agentes.as_mut() else {
            return Ok(again(
                "Agentes não estão disponíveis. Avise a pessoa com done.",
            ));
        };
        if agentes.trabalhando() {
            self.task.consecutive_failures += 1;
            return Ok(again(
                "Já há um agente trabalhando; só cabe um por vez. Conte isso à pessoa com done.",
            ));
        }
        let Some(quem) = quem.or_else(|| agentes.padrao()) else {
            return fim("Instale o Claude Code ou o Codex para eu passar esse trabalho.");
        };
        if !agentes.instalado(quem) {
            return fim(&format!("O {} não está neste PC.", quem.titulo()));
        }
        let start = self.clock.now();
        let achado = agentes.achar_pasta(folder);
        let pasta = match achado {
            Pasta::Achada(p) => p,
            Pasta::Varias(v) => {
                self.task.consecutive_failures += 1;
                let lista: Vec<_> = v.iter().map(|p| p.display().to_string()).collect();
                return Ok(again(format!(
                    "Há mais de uma pasta com esse nome: {}. Se o pedido não diz qual, pergunte com ask.",
                    lista.join("; ")
                )));
            }
            Pasta::Nenhuma => {
                self.task.consecutive_failures += 1;
                return Ok(again(format!(
                    "Não achei a pasta {folder}. Pergunte o caminho dela com ask."
                )));
            }
            Pasta::Proibida => {
                return fim(
                    "Essa pasta é grande demais ou é do Windows. Peça de novo com a pasta do projeto.",
                );
            }
        };
        let liberada = agentes.liberada(&pasta);
        self.record("agent_folder", start);
        self.controle.check()?;

        let falado = FALADOS.iter().any(|f| self.task.pedido.contains(f));
        let palavras = if falado { "" } else { &self.task.pedido };
        let publicar = agente::pede_publicar(palavras);
        let pediu = agente::menciona(palavras);
        let texto = agente::montar_texto(text, palavras, publicar);
        if !liberada || !pediu || self.task.confirm_all {
            let nome = pasta.file_name().map_or_else(
                || pasta.display().to_string(),
                |n| n.to_string_lossy().into(),
            );
            let mut d = Decision::new(Level::Confirm);
            d.question = format!("Deixo o {} trabalhar em “{nome}”?", quem.titulo());
            d.detail = if liberada {
                text.chars().take(180).collect()
            } else {
                format!(
                    "{}\nEle vai ler e mudar arquivos e rodar comandos aí. Só pergunto uma vez.",
                    pasta.display()
                )
            };
            d.ok_label = if liberada {
                "Começar"
            } else {
                "Liberar pasta"
            }
            .into();
            d.icon = if liberada { Icon::App } else { Icon::Cadeado };
            if !self.dialog(d)? {
                self.task.history.push("o usuário recusou o agente".into());
                return Ok(StepResult::Done(
                    DoneKind::Done,
                    "Tudo bem, não comecei.".into(),
                ));
            }
        }
        let Some(agentes) = self.agentes.as_mut() else {
            return Ok(again(""));
        };
        if !liberada {
            agentes.liberar(&pasta)
        }
        let feito = format!(
            "passou o trabalho ao {} em {}; ele segue em segundo plano",
            quem.titulo(),
            pasta.display()
        );
        if let Err(e) = agentes.iniciar(PedidoAgente {
            quem,
            pasta,
            texto,
            publicar,
            continuar: resume,
        }) {
            return fim(&e);
        }
        self.metrics.inc("agents_started", 1);
        self.mark_first_action();
        self.task.actions_used += 1;
        self.task.consecutive_failures = 0;
        self.task.outcome = "moved";
        self.task.history.push(feito);
        Ok(StepResult::Ok(
            "O agente começou e avisa sozinho quando terminar. Não espere por ele.".into(),
        ))
    }
}
