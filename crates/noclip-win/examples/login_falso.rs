fn main() -> std::io::Result<()> {
    let arquivo = std::env::temp_dir().join(format!("noclip-login-{}.txt", std::process::id()));
    std::fs::write(
        arquivo,
        std::env::args().skip(1).collect::<Vec<_>>().join(" "),
    )
}
