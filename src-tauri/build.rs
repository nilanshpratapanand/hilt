use std::{
    path::{Path, PathBuf},
    process::Command,
};
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let compiler = windows.join(r"Microsoft.NET\Framework64\v4.0.30319\csc.exe");
        let sdk = PathBuf::from(std::env::var_os("ProgramFiles(x86)").unwrap())
            .join(r"Windows Kits\10\UnionMetadata");
        let mut versions: Vec<_> = std::fs::read_dir(&sdk)
            .expect("Windows 10/11 SDK is required to build the native overlay")
            .flatten()
            .map(|v| v.path())
            .filter(|p| {
                p.file_name().unwrap().to_string_lossy().starts_with("10.")
                    && p.join("Windows.winmd").is_file()
            })
            .collect();
        versions.sort();
        let metadata = versions
            .last()
            .expect("Windows SDK metadata")
            .join("Windows.winmd");
        let output = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("HiltDesktop.exe");
        let target = std::env::var("TARGET").unwrap();
        let native = cc::windows_registry::find_tool(&target, "cl.exe")
            .expect("MSVC C++ tools for Hilt's game HUD");
        let dir = output.parent().unwrap();
        let source = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("overlay/GameHud.cpp");
        let result = native
            .to_command()
            .current_dir(dir)
            .args([
                "/nologo",
                "/O1",
                "/MT",
                "/EHsc",
                "/std:c++17",
                "/utf-8",
                "/Fe:HiltOverlay.exe",
            ])
            .arg(source)
            .args([
                "/link",
                "/SUBSYSTEM:WINDOWS",
                "user32.lib",
                "gdi32.lib",
                "shell32.lib",
                "pdh.lib",
                "gdiplus.lib",
                "ole32.lib",
            ])
            .status()
            .expect("compile game HUD");
        assert!(result.success(), "native HUD compilation failed");
        let mut cmd = Command::new(compiler);
        cmd.current_dir("overlay").args([
            "/nologo",
            "/optimize+",
            "/target:winexe",
            "/platform:anycpu",
            "/utf8output",
            "/codepage:65001",
            "/reference:System.Drawing.dll",
            "/reference:System.Windows.Forms.dll",
            "/reference:System.Web.Extensions.dll",
            "/reference:System.Net.Http.dll",
        ]);
        cmd.arg(format!("/reference:{}", metadata.display()));
        // Without an icon the desktop bar showed the generic application icon in the tray fallback.
        let icon = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("icons").join("icon.ico");
        if icon.is_file() {
            cmd.arg(format!("/win32icon:{}", icon.display()));
        }
        let gac = windows.join(r"Microsoft.NET\assembly\GAC_MSIL");
        for name in [
            "System.Runtime",
            "System.Runtime.WindowsRuntime",
            "System.Runtime.InteropServices.WindowsRuntime",
            "System.Threading.Tasks",
            "System.ObjectModel",
            "UIAutomationClient",
            "UIAutomationTypes",
            "WindowsBase",
        ] {
            let base = gac.join(name);
            let dll = std::fs::read_dir(base)
                .expect("Windows .NET Framework assemblies")
                .flatten()
                .map(|d| d.path().join(format!("{name}.dll")))
                .find(|p| p.is_file())
                .unwrap();
            cmd.arg(format!("/reference:{}", dll.display()));
        }
        cmd.arg(format!("/out:{}", output.display()));
        for entry in std::fs::read_dir("overlay").unwrap().flatten() {
            if entry.path().extension() == Some(Path::new("cs").as_os_str()) {
                cmd.arg(entry.file_name());
            }
        }
        assert!(
            cmd.status().expect("compile native Hilt overlay").success(),
            "Windows overlay compilation failed"
        );
        // Test binaries get no app manifest from tauri-build. Without the v6 dependency,
        // comctl32 v5 loads and tauri-runtime-wry's TaskDialogIndirect import fails at startup.
        // `link-arg` also reaches the library's unit-test harness (unlike `-tests`, which only
        // applies to tests/ targets and is rejected when the package has none).
        let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
            .join("hilt-test.manifest");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
        // Tauri's own resource.lib already carries the same v6 manifest for the app binary.
        // Embedding ours there too is a duplicate MANIFEST resource (CVT1100), so the binary
        // opts out of the linker-generated manifest and keeps the resource one.
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
    }
    println!("cargo:rerun-if-changed=overlay");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    tauri_build::build()
}
