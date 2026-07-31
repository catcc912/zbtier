fn main() {
    println!("cargo:rerun-if-changed=assets/zbtier.ico");
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "windows")]
    {
        let arch = std::env::consts::ARCH;
        let third_party =
            std::path::PathBuf::from(format!("vendor/EasyTier/easytier/third_party/{arch}"));
        println!("cargo:rustc-link-search=native={}", third_party.display());
        println!(
            "cargo:rerun-if-changed={}/Packet.lib",
            third_party.display()
        );

        let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let profile_dir = out_dir
            .parent()
            .and_then(|path| path.parent())
            .and_then(|path| path.parent())
            .expect("unable to locate Cargo profile directory");
        for file in ["Packet.dll", "wintun.dll"] {
            let source = third_party.join(file);
            if source.is_file() {
                std::fs::copy(&source, profile_dir.join(file))
                    .unwrap_or_else(|error| panic!("failed to copy {file}: {error}"));
            }
            println!("cargo:rerun-if-changed={}", source.display());
        }

        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("assets/zbtier.ico");
        if std::env::var("PROFILE").as_deref() == Ok("release") {
            resource.set_manifest(
                r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
<requestedExecutionLevel level="requireAdministrator" uiAccess="false" />
</requestedPrivileges></security></trustInfo>
</assembly>"#,
            );
        }
        resource
            .compile()
            .expect("failed to compile Windows resources");
    }
}
