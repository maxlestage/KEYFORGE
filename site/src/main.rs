//! `cargo run` : le site, sur http://localhost:3000 (`PORT` chez l'hébergeur). À lancer depuis
//! `site/`, après avoir construit le bundle du navigateur (voir `README.md`).
//!
//! `cargo run -- export dist` : tout le site en fichiers statiques dans `dist/`, pour
//! GitHub Pages. `BASE_PATH` (`/KEYFORGE`) préfixe chaque adresse, `SITE_URL`
//! (`https://maxlestage.github.io/KEYFORGE`) fait les URL absolues.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::io::Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("export") => {
            let dir = args.next().unwrap_or_else(|| "dist".into());
            let base = std::env::var("BASE_PATH").unwrap_or_default();
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?;
            let files = runtime.block_on(keyforge_site::server::export::export(
                std::path::Path::new(&dir),
                &base,
            ))?;
            println!("📦 {files} fichiers écrits dans {dir}");
            Ok(())
        }
        Some(other) => {
            eprintln!("commande inconnue {other:?} : lancez sans argument, ou `export <dossier>`");
            std::process::exit(2);
        }
        None => keyforge_site::server::run(),
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {}
