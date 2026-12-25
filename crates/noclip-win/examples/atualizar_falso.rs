use std::{env, fs, thread, time::Duration};
fn main() {
    let Ok(exe) = env::current_exe() else { return };
    let modo = fs::read_to_string(exe.with_extension("modo")).unwrap_or_default();
    if modo == "erro" {
        std::process::exit(1)
    }
    if modo == "sair" {
        return;
    }
    if let Some(evento) = env::args_os().nth(2) {
        let _ = fs::write(exe.with_extension("pid"), std::process::id().to_string());
        if modo != "travar" {
            noclip_win::atualizar::avisar_aberto(&evento);
        }
    } else if modo != "travar" {
        return;
    }
    for _ in 0..400 {
        if exe.with_extension("fim").exists() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
}
