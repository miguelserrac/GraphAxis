//! Icono y metadatos del ejecutable en Windows.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/icon.ico")
            .set("ProductName", "GraphAxis")
            .set(
                "FileDescription",
                "GraphAxis — GPU Graph & Network Analyzer",
            )
            .set("CompanyName", "Miguel Serra Cortés")
            .set("LegalCopyright", "Copyright (c) 2026 Miguel Serra Cortés");
        r.compile_for("GraphAxis")
            .expect("no se pudieron incrustar los recursos");
    }
}
