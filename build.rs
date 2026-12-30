// Roda antes de compilar o app: transforma a tela (.slint) em código e põe o ícone no .exe.
fn main() {
    slint_build::compile("ui/window.slint").expect("erro no ui/window.slint");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo::rerun-if-changed=assets/icon.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .compile()
            .expect("não consegui colocar o ícone no .exe");
    }
}
