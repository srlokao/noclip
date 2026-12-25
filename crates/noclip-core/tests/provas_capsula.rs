#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use noclip_core::capsula::{Area, Controller, Field, Out};
use noclip_core::config::Config;
use noclip_core::contrato::{
    Command, Connection, Decision, DoneKind, Effect, Event, Icon, Level, Mode, Phase,
};
use noclip_core::estado::Estado;
use noclip_core::voz::Wav;

fn parse_area(nome: &str) -> Area {
    match nome {
        "login" => Area::Login,
        "bar" => Area::Bar,
        "send" => Area::Send,
        "cancel" => Area::Cancel,
        "confirm" => Area::Confirm,
        "continue" => Area::Continue,
        "stop" => Area::Stop,
        "pause" => Area::Pause,
        "more" => Area::More,
        "close" => Area::Close,
        "mode:fazer" => Area::Mode(Mode::Fazer),
        "mode:mostrar" => Area::Mode(Mode::Mostrar),
        "mode:manual" => Area::Mode(Mode::Manual),
        "motion" => Area::Motion,
        "capture" => Area::Capture,
        "diag" => Area::Diag,
        "disconnect" => Area::Disconnect,
        "quit" => Area::Quit,
        "entry" => Area::Entry,
        "mic" => Area::Mic,
        outro => panic!("área desconhecida nas provas: {outro}"),
    }
}

fn coletar_efeitos(
    efeitos: Vec<Out>,
    worker: &mut Vec<Value>,
    focus: &mut Vec<String>,
    need_recorded: &mut bool,
    need_start_rec: &mut bool,
) {
    for ef in efeitos {
        match ef {
            Out::Send(Command::Run {
                text, mode, audio, ..
            }) => {
                worker.push(json!(["run", text, mode.nome(), audio.is_some()]));
            }
            Out::Send(Command::Steer { text, audio }) => {
                worker.push(json!(["steer", text, audio.is_some()]));
            }
            Out::Send(Command::Pause) => worker.push(json!(["pause"])),
            Out::Send(Command::Resume) => worker.push(json!(["resume"])),
            Out::Send(Command::Cancel) => worker.push(json!(["cancel"])),
            Out::Send(Command::Answer { id, ok }) => worker.push(json!(["answer", id, ok])),
            Out::WantFocus => focus.push("want".to_owned()),
            Out::ReleaseFocus => focus.push("release".to_owned()),
            Out::StopRecording => *need_recorded = true,
            Out::StartRecording => *need_start_rec = true,
            _ => {}
        }
    }
}

/// Passos conferidos. O menu do Noclip já não é o do Python: o roteiro vale até ele abrir.
fn executar_roteiro(roteiro: &Value, origem: &str) -> usize {
    let seed = roteiro["seed"].as_u64().unwrap();
    let index = roteiro["index"].as_u64().unwrap();

    let cfg_obj = &roteiro["config"];
    let mut cfg = Config::default();
    cfg.mode_default = cfg_obj["mode_default"].as_str().unwrap().to_owned();
    cfg.reduced_motion = cfg_obj["reduced_motion"].as_bool().unwrap();
    cfg.enable_audio = cfg_obj["enable_audio"].as_bool().unwrap();
    cfg.enable_overlay = true;
    cfg.agent_provider = cfg_obj["agent_provider"].as_str().unwrap().to_owned();

    let st_obj = &roteiro["initial_state"];
    let mut estado = Estado::default();
    estado.mode = st_obj["mode"].as_str().map(str::to_owned);
    estado.reduced_motion = st_obj["reduced_motion"].as_bool();
    estado.visible_in_capture = st_obj["visible_in_capture"].as_bool().unwrap();

    let system_reduced = roteiro["system_reduced"].as_bool().unwrap();
    let has_mic = roteiro["has_mic"].as_bool().unwrap();

    let mut ctrl = Controller::new(&cfg, &estado, system_reduced, false, has_mic);
    let mut now_ms: u64 = 0;

    let steps = roteiro["steps"].as_array().unwrap();
    for (step_idx, step) in steps.iter().enumerate() {
        let inp = &step["in"];
        let expected = &step["out"];
        if expected["v"] == "menu" {
            return step_idx;
        }
        let op = inp["op"].as_str().unwrap();

        let mut worker: Vec<Value> = Vec::new();
        let mut focus: Vec<String> = Vec::new();
        let mut need_recorded = false;
        let mut need_start_rec = false;

        let now = Duration::from_millis(now_ms);
        match op {
            "noop" => {}
            "tick" => {
                let dt_ms = inp["dt_ms"].as_u64().unwrap();
                now_ms += dt_ms;
                let now2 = Duration::from_millis(now_ms);
                ctrl.tick(now2);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
                if need_recorded {
                    let wav = if inp["wav_ok"].as_bool().unwrap_or(true) {
                        Some(Wav::de_bytes(b"RIFFwav".to_vec()))
                    } else {
                        None
                    };
                    ctrl.recorded(wav, Field::default(), now2);
                    coletar_efeitos(
                        ctrl.take_effects(),
                        &mut worker,
                        &mut focus,
                        &mut need_recorded,
                        &mut need_start_rec,
                    );
                }
            }
            "click" => {
                let area = parse_area(inp["area"].as_str().unwrap());
                let text = inp["text"].as_str().unwrap();
                let focused = inp["focused"].as_bool().unwrap();
                let field = Field { text, focused };
                ctrl.click(area, field, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
                if need_recorded {
                    let wav = if inp["wav_ok"].as_bool().unwrap_or(true) {
                        Some(Wav::de_bytes(b"RIFFwav".to_vec()))
                    } else {
                        None
                    };
                    ctrl.recorded(wav, field, now);
                    coletar_efeitos(
                        ctrl.take_effects(),
                        &mut worker,
                        &mut focus,
                        &mut need_recorded,
                        &mut need_start_rec,
                    );
                }
            }
            "right_click" => {
                ctrl.right_click();
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "hotkey" => {
                let field = Field {
                    text: "",
                    focused: inp["focused"].as_bool().unwrap(),
                };
                ctrl.hotkey(field, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "escape" => {
                let field = Field {
                    text: "",
                    focused: inp["focused"].as_bool().unwrap(),
                };
                ctrl.escape(field, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "hover" => {
                let area = inp["area"].as_str().map(parse_area);
                ctrl.hover(area, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "send" => {
                let text = inp["text"].as_str().unwrap();
                ctrl.send(text, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "mic_down" => {
                let mic_ok = inp["mic_ok"].as_bool().unwrap();
                ctrl.mic_down(now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
                if need_start_rec && !mic_ok {
                    ctrl.recording_failed(now);
                    coletar_efeitos(
                        ctrl.take_effects(),
                        &mut worker,
                        &mut focus,
                        &mut need_recorded,
                        &mut need_start_rec,
                    );
                }
            }
            "mic_up" => {
                let wav_ok = inp["wav_ok"].as_bool().unwrap();
                let text = inp["text"].as_str().unwrap();
                ctrl.mic_up(now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
                if need_recorded {
                    let wav = if wav_ok {
                        Some(Wav::de_bytes(b"RIFFwav".to_vec()))
                    } else {
                        None
                    };
                    ctrl.recorded(
                        wav,
                        Field {
                            text,
                            focused: false,
                        },
                        now,
                    );
                    coletar_efeitos(
                        ctrl.take_effects(),
                        &mut worker,
                        &mut focus,
                        &mut need_recorded,
                        &mut need_start_rec,
                    );
                }
            }
            "ev_conn" => {
                let stale = inp["stale"].as_bool().unwrap();
                let attempt = if stale {
                    ctrl.current_attempt() + 7
                } else {
                    ctrl.current_attempt()
                };
                let state = match inp["kind"].as_str().unwrap() {
                    "progress" => Connection::Progress {
                        text: inp["text"].as_str().unwrap().to_owned(),
                    },
                    "missing_dl" => Connection::Missing {
                        text: String::new(),
                        can_download: true,
                    },
                    "missing_err" => Connection::Missing {
                        text: inp["text"].as_str().unwrap().to_owned(),
                        can_download: false,
                    },
                    "connected" => Connection::Connected {
                        model: inp["model"].as_str().unwrap().to_owned(),
                        audio: inp["audio"].as_bool().unwrap(),
                    },
                    "failed" => Connection::Failed {
                        text: inp["text"].as_str().unwrap().to_owned(),
                    },
                    outro => panic!("ev_conn kind desconhecido: {outro}"),
                };
                ctrl.on_event(Event::Connection { attempt, state }, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "ev_activity" => {
                let stale = inp["stale"].as_bool().unwrap();
                let task = if stale {
                    ctrl.current_task() + 7
                } else {
                    ctrl.current_task()
                };
                let text = inp["text"].as_str().unwrap().to_owned();
                let icon = inp["icon"].as_str().map(|s| Icon::de_nome(s).unwrap());
                let phase = Phase::de_nome(inp["phase"].as_str().unwrap()).unwrap();
                ctrl.on_event(
                    Event::Activity {
                        task,
                        text,
                        icon,
                        phase,
                    },
                    now,
                );
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "ev_confirm" => {
                let stale = inp["stale"].as_bool().unwrap();
                let task = if stale {
                    ctrl.current_task() + 7
                } else {
                    ctrl.current_task()
                };
                let id = inp["id"].as_u64().unwrap();
                let decision = Decision {
                    level: Level::Confirm,
                    question: inp["question"].as_str().unwrap().to_owned(),
                    detail: inp["detail"].as_str().unwrap().to_owned(),
                    ok_label: inp["ok_label"].as_str().unwrap().to_owned(),
                    icon: Icon::de_nome(inp["icon"].as_str().unwrap()).unwrap(),
                    effect: Effect::None,
                };
                ctrl.on_event(Event::Confirm { task, id, decision }, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "ev_handoff" => {
                let stale = inp["stale"].as_bool().unwrap();
                let task = if stale {
                    ctrl.current_task() + 7
                } else {
                    ctrl.current_task()
                };
                let id = inp["id"].as_u64().unwrap();
                let text = inp["text"].as_str().unwrap().to_owned();
                ctrl.on_event(Event::Handoff { task, id, text }, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "ev_dismiss" => {
                let id = inp["id"].as_u64().unwrap();
                ctrl.on_event(Event::Dismiss { id }, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            "ev_done" => {
                let stale = inp["stale"].as_bool().unwrap();
                let task = if stale {
                    ctrl.current_task() + 7
                } else {
                    ctrl.current_task()
                };
                let kind = DoneKind::de_nome(inp["kind"].as_str().unwrap()).unwrap();
                let text = inp["text"].as_str().unwrap().to_owned();
                ctrl.on_event(Event::Done { task, kind, text }, now);
                coletar_efeitos(
                    ctrl.take_effects(),
                    &mut worker,
                    &mut focus,
                    &mut need_recorded,
                    &mut need_start_rec,
                );
            }
            outro => panic!("op desconhecida: {outro}"),
        }

        let now_after = Duration::from_millis(now_ms);
        let collapse_ms: Option<u64> = ctrl
            .collapse_due()
            .map(|due| due.saturating_sub(now_after).as_millis() as u64);

        let actual = json!({
            "v": ctrl.machine.view.nome(),
            "b": ctrl.machine.busy,
            "p": ctrl.machine.paused,
            "c": ctrl.machine.connected,
            "t": ctrl.machine.text,
            "r": ctrl.machine.result,
            "q": ctrl.machine.question,
            "d": ctrl.machine.detail,
            "ok": ctrl.machine.ok_label,
            "m": ctrl.machine.mode.nome(),
            "rd": ctrl.machine.reduced,
            "vis": ctrl.machine.visible,
            "rec": ctrl.recording(),
            "card": ctrl.has_card(),
            "col": collapse_ms,
            "w": worker,
            "f": focus,
            "x": [
                ctrl.machine.view_serial,
                ctrl.machine.text_serial,
                ctrl.machine.phase.nome(),
                ctrl.machine.icon.map_or("", Icon::nome),
                ctrl.machine.card_icon.nome(),
                ctrl.machine.audio,
                ctrl.machine.model,
                ctrl.machine.prev_text,
                ctrl.machine.card_text,
            ],
        });

        assert_eq!(
            actual, *expected,
            "divergência em {origem} (semente={seed}, roteiro={index}, passo={step_idx}, entrada={inp})"
        );
    }
    steps.len()
}

fn rodar_arquivo(caminho: &Path) -> usize {
    let arquivo =
        File::open(caminho).unwrap_or_else(|e| panic!("falha ao abrir {}: {e}", caminho.display()));
    let leitor = BufReader::new(arquivo);
    let origem = caminho.display().to_string();
    let mut total = 0usize;
    for (idx, linha) in leitor.lines().enumerate() {
        let linha =
            linha.unwrap_or_else(|e| panic!("erro de leitura em {origem}:{}: {e}", idx + 1));
        if linha.trim().is_empty() {
            continue;
        }
        let val: Value = serde_json::from_str(&linha)
            .unwrap_or_else(|e| panic!("JSON inválido em {origem}:{}: {e}", idx + 1));
        total += executar_roteiro(&val, &origem);
    }
    total
}

const PASSOS: usize = 4_500;

#[test]
fn provas_capsula_conferem_com_python() {
    let padrao = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("provas")
        .join("capsula.jsonl");
    assert!(
        padrao.is_file(),
        "arquivo de provas não encontrado: {}",
        padrao.display()
    );
    let mut total = rodar_arquivo(&padrao);
    assert!(
        total >= PASSOS,
        "esperava pelo menos {PASSOS} passos em provas/capsula.jsonl, havia {total}"
    );

    if let Ok(extra_dir) = std::env::var("NOCLIP_PROVAS_EXTRA")
        && !extra_dir.is_empty()
    {
        let extra = PathBuf::from(extra_dir).join("capsula.jsonl");
        if extra.is_file() {
            total += rodar_arquivo(&extra);
        }
    }
    assert!(total >= PASSOS);
}
