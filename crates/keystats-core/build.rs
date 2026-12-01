fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        // Nom affiché par le Gestionnaire des tâches
        res.set("FileDescription", "KeyStats (enregistreur)");
        res.set("ProductName", "KeyStats");
        if let Err(e) = res.compile() { println!("cargo:warning=icône de l'exécutable non intégrée : {e}"); }
    }
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
}
