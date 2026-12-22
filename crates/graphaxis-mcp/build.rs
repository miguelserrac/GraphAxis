//! Metadatos e icono del ejecutable en Windows.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    #[cfg(windows)]
    {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("../../assets/icon.ico")
            .set("ProductName", "GraphAxis")
            .set("FileDescription", "GraphAxis — MCP stdio bridge")
            .set("CompanyName", "Miguel Serra Cortés")
            .set("LegalCopyright", "Copyright (c) 2026 Miguel Serra Cortés");
        // Solo en el ejecutable: los recursos de una biblioteca se duplicarían al enlazar.
        r.compile_for("graphaxis-mcp")
            .expect("no se pudieron incrustar los recursos");
    }
}
