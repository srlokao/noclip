use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=noclip.rc");
    println!("cargo:rerun-if-changed=noclip.manifest");
    println!("cargo:rerun-if-changed=../../ferramentas/noclip.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);

    let version = env::var("CARGO_PKG_VERSION")?;
    let major: u16 = env::var("CARGO_PKG_VERSION_MAJOR")?.parse()?;
    let minor: u16 = env::var("CARGO_PKG_VERSION_MINOR")?.parse()?;
    let patch: u16 = env::var("CARGO_PKG_VERSION_PATCH")?.parse()?;

    let version_header = format!(
        "#define NOCLIP_VER_MAJOR {major}\n\
         #define NOCLIP_VER_MINOR {minor}\n\
         #define NOCLIP_VER_PATCH {patch}\n\
         #define NOCLIP_VER_STR \"{version}\"\n"
    );
    fs::write(out_dir.join("version.h"), version_header)?;

    let rc_exe = encontrar_rc_exe()?;
    let res_path = out_dir.join("noclip.res");

    let output = Command::new(&rc_exe)
        .current_dir(&manifest_dir)
        .arg("/nologo")
        .arg("/c")
        .arg("65001")
        .arg("/I")
        .arg(&out_dir)
        .arg("/fo")
        .arg(&res_path)
        .arg("noclip.rc")
        .output()
        .map_err(|erro| format!("Não foi possível executar {}: {erro}", rc_exe.display()))?;

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Falha ao compilar noclip.rc com {} (código {:?}):\n{stdout}{stderr}",
            rc_exe.display(),
            output.status.code()
        )
        .into());
    }

    println!("cargo:rustc-link-arg-bins={}", res_path.display());
    println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");

    Ok(())
}

fn encontrar_rc_exe() -> Result<PathBuf, String> {
    let program_files_x86 =
        env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let kits_bin = Path::new(&program_files_x86)
        .join("Windows Kits")
        .join("10")
        .join("bin");

    let entradas = fs::read_dir(&kits_bin).map_err(|erro| {
        format!(
            "Não foi possível encontrar o Windows SDK em '{}': {erro}. Instale o Windows 10/11 SDK com o compilador de recursos (rc.exe).",
            kits_bin.display()
        )
    })?;

    let mut candidatos: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for entrada in entradas {
        let Ok(entrada) = entrada else {
            continue;
        };
        let nome = entrada.file_name();
        let Some(nome_str) = nome.to_str() else {
            continue;
        };
        let Some(versao) = parsear_versao_sdk(nome_str) else {
            continue;
        };
        let rc_path = entrada.path().join("x64").join("rc.exe");
        if rc_path.is_file() {
            candidatos.push((versao, rc_path));
        }
    }

    candidatos.sort_by(|a, b| a.0.cmp(&b.0));
    candidatos.pop().map(|(_, caminho)| caminho).ok_or_else(|| {
        format!(
            "rc.exe não encontrado em '{}\\*\\x64\\rc.exe'. Instale o Windows 10/11 SDK.",
            kits_bin.display()
        )
    })
}

fn parsear_versao_sdk(nome: &str) -> Option<Vec<u32>> {
    let mut partes = Vec::new();
    for parte in nome.split('.') {
        let numero: u32 = parte.parse().ok()?;
        partes.push(numero);
    }
    if partes.is_empty() {
        None
    } else {
        Some(partes)
    }
}
