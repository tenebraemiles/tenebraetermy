use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CppFile, CxxQtBuilder, MocArguments, QmlModule};

const QML_URI: &str = "com.tenebrae.term";

fn env_flag(name: &str) -> bool {
    println!("cargo::rerun-if-env-changed={name}");
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"))
}

fn find_qmake() -> String {
    if let Ok(qmake) = std::env::var("QMAKE")
        && !qmake.is_empty()
    {
        return qmake;
    }
    for candidate in ["qmake6", "qmake-qt6", "qmake"] {
        if Command::new(candidate)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return candidate.to_owned();
        }
    }
    "qmake6".to_owned()
}

fn qmake_query(var: &str) -> String {
    let qmake = find_qmake();
    let out = Command::new(&qmake)
        .args(["-query", var])
        .output()
        .unwrap_or_else(|e| panic!("failed to run {qmake}: {e}"));
    assert!(
        out.status.success(),
        "{qmake} -query {var} failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr).trim()
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Compile GLSL shaders into Qt's portable .qsb format (SPIR-V, GLSL, HLSL and MSL variants).
fn compile_shaders(out_dir: &Path) {
    let qsb_name = format!("qsb{}", std::env::consts::EXE_SUFFIX);
    let qsb = PathBuf::from(qmake_query("QT_HOST_LIBEXECS")).join(&qsb_name);
    let qsb = if qsb.exists() {
        qsb
    } else {
        PathBuf::from(qmake_query("QT_HOST_BINS")).join(&qsb_name)
    };

    for shader in ["terminal.vert", "terminal.frag"] {
        let input = PathBuf::from("shaders").join(shader);
        println!("cargo::rerun-if-changed={}", input.display());
        let output = out_dir.join(format!("{shader}.qsb"));
        let status = Command::new(&qsb)
            .args([
                "--glsl",
                "100 es,120,150",
                "--hlsl",
                "50",
                "--msl",
                "12",
                "-o",
            ])
            .arg(&output)
            .arg(&input)
            .status()
            .unwrap_or_else(|e| panic!("failed to run qsb ({}): {e}", qsb.display()));
        assert!(status.success(), "qsb failed for {shader}");
    }
}

fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, content)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

/// Editors (qmlls) and qmllint read this QML module from target/cxxqt/qml_modules (exported by
/// cxx-qt-build). TerminalView's base, Qt's QQuickRhiItem, has no QML type information there, so
/// tools couldn't tell TerminalView is an Item (warnings about `width`, `Layout`, children...).
/// Describe it in the exported type file. Only tools read that copy; the build doesn't.
fn describe_rhi_item_for_tools() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = std::env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .ok()
        .or_else(|| {
            out_dir
                .ancestors()
                .find(|dir| {
                    dir.join("CACHEDIR.TAG").exists() || dir.join(".rustc_info.json").exists()
                })
                .map(Path::to_path_buf)
        });
    let Some(target) = target else { return };
    let types = target
        .join("cxxqt/qml_modules")
        .join(QML_URI.replace('.', "/"))
        .join("plugin.qmltypes");
    let Ok(text) = std::fs::read_to_string(&types) else {
        return;
    };
    if !text.contains("name: \"QQuickRhiItem\"") {
        let Some(end) = text.rfind('}') else { return };
        let rhi_item = r#"    Component {
        file: "qquickrhiitem.h"
        name: "QQuickRhiItem"
        accessSemantics: "reference"
        prototype: "QQuickItem"
        Property { name: "sampleCount"; type: "int"; read: "sampleCount"; write: "setSampleCount"; index: 0 }
        Property { name: "alphaBlending"; type: "bool"; read: "alphaBlending"; write: "setAlphaBlending"; index: 1 }
        Property { name: "mirrorVertically"; type: "bool"; read: "isMirrorVerticallyEnabled"; write: "setMirrorVertically"; index: 2 }
        Property { name: "fixedColorBufferWidth"; type: "int"; read: "fixedColorBufferWidth"; write: "setFixedColorBufferWidth"; index: 3 }
        Property { name: "fixedColorBufferHeight"; type: "int"; read: "fixedColorBufferHeight"; write: "setFixedColorBufferHeight"; index: 4 }
    }
"#;
        if let Err(e) = write_atomic(
            &types,
            &format!("{}{}{}", &text[..end], rhi_item, &text[end..]),
        ) {
            println!(
                "cargo::warning=couldn't update {} for QML tools: {e}",
                types.display()
            );
        }
    }

    // QQuickItem comes from QtQuick: tools look for C++ base types in the module's dependencies.
    let qmldir = types.with_file_name("qmldir");
    if let Ok(text) = std::fs::read_to_string(&qmldir)
        && !text.contains("depends QtQuick")
        && let Err(e) = write_atomic(&qmldir, &format!("{text}depends QtQuick\n"))
    {
        println!(
            "cargo::warning=couldn't update {} for QML tools: {e}",
            qmldir.display()
        );
    }
}

fn version_key(path: &Path) -> Vec<u32> {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.split('.').map(|p| p.parse().unwrap_or(0)).collect())
        .unwrap_or_default()
}

/// The Windows resource compiler: on PATH in a Visual Studio developer shell, otherwise the newest
/// one in the Windows SDK.
fn find_rc() -> Option<PathBuf> {
    let in_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("rc.exe"))
            .find(|rc| rc.is_file())
    });
    in_path.or_else(|| {
        let bin = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?)
            .join("Windows Kits")
            .join("10")
            .join("bin");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(bin)
            .ok()?
            .filter_map(|e| Some(e.ok()?.path()))
            .collect();
        versions.sort_by_key(|p| version_key(p));
        let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("aarch64") => "arm64",
            Ok("x86") => "x86",
            _ => "x64",
        };
        versions
            .into_iter()
            .rev()
            .flat_map(|dir| {
                [
                    dir.join(arch).join("rc.exe"),
                    dir.join("x64").join("rc.exe"),
                ]
            })
            .find(|rc| rc.is_file())
    })
}

/// Windows: give the executable its icon (assets/tenebraetermy.ico, made by
/// scripts/make-windows-icon.ps1) and version information (the name Task Manager shows).
fn embed_windows_resources(out_dir: &Path) {
    println!("cargo::rerun-if-changed=assets/tenebraetermy.ico");
    let icon = std::env::current_dir()
        .unwrap()
        .join("assets")
        .join("tenebraetermy.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let numbers: Vec<u16> = version
        .split(['.', '-'])
        .take(3)
        .map(|n| n.parse().unwrap_or(0))
        .collect();
    let (major, minor, patch) = (
        numbers[0],
        numbers.get(1).copied().unwrap_or(0),
        numbers.get(2).copied().unwrap_or(0),
    );
    let rc_file = out_dir.join("tenebraetermy.rc");
    let script = format!(
        r#"#pragma code_page(65001)
1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Tenebraetermy"
      VALUE "FileDescription", "Tenebraetermy"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "tenebraetermy"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
      VALUE "OriginalFilename", "tenebraetermy.exe"
      VALUE "ProductName", "Tenebraetermy"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon = icon.display().to_string().replace('\\', "\\\\"),
    );
    std::fs::write(&rc_file, script).unwrap();
    let Some(rc) = find_rc() else {
        println!("cargo::warning=rc.exe (Windows SDK) not found: the executable gets no icon");
        return;
    };
    let res = out_dir.join("tenebraetermy.res");
    let status = Command::new(&rc)
        .args(["/nologo", "/fo"])
        .arg(&res)
        .arg(&rc_file)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", rc.display()));
    assert!(status.success(), "rc.exe failed");
    println!("cargo::rustc-link-arg-bins={}", res.display());
}

fn main() {
    println!("cargo::rerun-if-env-changed=QMAKE");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    compile_shaders(&out_dir);
    let windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    if windows {
        embed_windows_resources(&out_dir);
    }

    // QRhi is a "semi-public" Qt API whose headers live in the versioned include directory.
    let headers = PathBuf::from(qmake_query("QT_INSTALL_HEADERS"));
    let rhi_include = headers
        .join("QtGui")
        .join(qmake_query("QT_VERSION"))
        .join("QtGui");

    let builder = CxxQtBuilder::new_qml_module(
        QmlModule::new(QML_URI)
            .qml_file("qml/app.qml")
            .qml_file("qml/main.qml"),
    )
    .qt_module("Gui")
    .qt_module("Quick")
    .qt_module("QuickControls2")
    .qt_module("Widgets");
    // Desktop notifications go through D-Bus, except on Windows (cpp/notifications.cpp). Windows
    // has no icon theme: the icons used are built in (assets/icon-themes/README.md). Linux builds
    // that bring their own Qt (the AppImage) set TENEBRAETERMY_BUNDLE_ICONS=1 to build them in too,
    // as a fallback for icon themes that lack some (cpp/app.h).
    let bundle_icons = !windows && env_flag("TENEBRAETERMY_BUNDLE_ICONS");
    let builder = if windows {
        builder.qrc("assets/windows_icons.qrc")
    } else {
        builder.qt_module("DBus")
    };
    let builder = if bundle_icons {
        builder.qrc("assets/windows_icons.qrc")
    } else {
        builder
    };
    if windows {
        // RegisterHotKey (drop-down mode's shortcut, cpp/dropdown.cpp), the app id (cpp/app.h),
        // ShellExecuteExW / OpenProcessToken (run as administrator, cpp/windowhub.cpp), and
        // DwmSetWindowAttribute (blur/acrylic backdrop, cpp/windowhub.cpp).
        println!("cargo::rustc-link-lib=user32");
        println!("cargo::rustc-link-lib=shell32");
        println!("cargo::rustc-link-lib=advapi32");
        println!("cargo::rustc-link-lib=dwmapi");
    }
    let builder = builder
        .file("src/session.rs")
        .qrc("assets/resources.qrc")
        .cpp_file(
            CppFile::from("cpp/terminalview.h").moc_arguments(MocArguments::default().uri(QML_URI)),
        )
        .cpp_file("cpp/terminalview.cpp")
        .cpp_file(
            CppFile::from("cpp/notifications.h")
                .moc_arguments(MocArguments::default().uri(QML_URI)),
        )
        .cpp_file("cpp/notifications.cpp")
        .cpp_file(
            CppFile::from("cpp/dropdown.h").moc_arguments(MocArguments::default().uri(QML_URI)),
        )
        .cpp_file("cpp/dropdown.cpp")
        .cpp_file(
            CppFile::from("cpp/windowhub.h").moc_arguments(MocArguments::default().uri(QML_URI)),
        )
        .cpp_file("cpp/windowhub.cpp");
    // KDE Frameworks 6 (KF6) desktop integration on Linux: detected automatically when installed
    // (Arch, Fedora, KDE distros) and left out on Windows or when TENEBRAETERMY_NO_KDE=1 is set
    // (e.g. portable AppImage builds).
    let no_kde = env_flag("TENEBRAETERMY_NO_KDE");
    let sys_include = headers.parent().unwrap_or(&headers);
    let kf6_root = [sys_include.join("KF6"), PathBuf::from("/usr/include/KF6")]
        .into_iter()
        .find(|p| p.is_dir());
    let find_kf6 = |module: &str, header: &str| -> Option<PathBuf> {
        if windows || no_kde {
            return None;
        }
        let dir = kf6_root.as_ref()?.join(module);
        dir.join(header).exists().then_some(dir)
    };

    let kf6_coreaddons = find_kf6("KCoreAddons", "KAboutData");
    let kf6_windowsystem = find_kf6("KWindowSystem", "KWindowEffects");
    let kf6_notifications = find_kf6("KNotifications", "KNotification");
    let kf6_crash = find_kf6("KCrash", "KCrash");
    let kf6_iconthemes = find_kf6("KIconThemes", "KIconTheme");
    let kf6_globalaccel = find_kf6("KGlobalAccel", "KGlobalAccel");
    let layer_shell = [
        sys_include.join("LayerShellQt").join("window.h"),
        PathBuf::from("/usr/include/LayerShellQt/window.h"),
    ]
    .into_iter()
    .any(|p| p.exists());

    // Drop-down mode on Linux/Wayland needs layer-shell-qt + KGlobalAccel.
    let kde_dropdown = kf6_globalaccel.is_some() && layer_shell;
    let mut kf6_includes: Vec<PathBuf> = Vec::new();
    let mut kf6_defines: Vec<&'static str> = Vec::new();

    if let Some(dir) = kf6_coreaddons {
        println!("cargo::rustc-link-lib=KF6CoreAddons");
        kf6_includes.push(dir);
        kf6_defines.push("TENEBRAETERMY_KF6_COREADDONS");
    }
    if let Some(dir) = kf6_windowsystem {
        println!("cargo::rustc-link-lib=KF6WindowSystem");
        kf6_includes.push(dir);
        kf6_defines.push("TENEBRAETERMY_KF6_WINDOWSYSTEM");
    }
    if let Some(dir) = kf6_notifications {
        println!("cargo::rustc-link-lib=KF6Notifications");
        kf6_includes.push(dir);
        kf6_defines.push("TENEBRAETERMY_KF6_NOTIFICATIONS");
    }
    if let Some(dir) = kf6_crash {
        println!("cargo::rustc-link-lib=KF6Crash");
        kf6_includes.push(dir);
        kf6_defines.push("TENEBRAETERMY_KF6_CRASH");
    }
    if let Some(dir) = kf6_iconthemes {
        println!("cargo::rustc-link-lib=KF6IconThemes");
        kf6_includes.push(dir);
        kf6_defines.push("TENEBRAETERMY_KF6_ICONTHEMES");
    }
    if kde_dropdown {
        println!("cargo::rustc-link-lib=LayerShellQtInterface");
        println!("cargo::rustc-link-lib=KF6GlobalAccel");
        if let Some(dir) = kf6_globalaccel {
            kf6_includes.push(dir);
        }
        kf6_defines.push("TENEBRAETERMY_KDE");
    } else if !windows && !no_kde {
        println!(
            "cargo::warning=layer-shell-qt or KGlobalAccel not found: building without drop-down mode"
        );
    }

    // SAFETY: only adds include paths, defines and a compiler flag.
    let builder = unsafe {
        builder.cc_builder(|cc| {
            cc.include("cpp");
            cc.include(&rhi_include);
            // MSVC reads sources in the system's code page unless told otherwise; the C++ that
            // qmlcachegen makes from main.qml holds UTF-8 strings (e.g. the font preview's ┌─┐).
            if cc.get_compiler().is_like_msvc() {
                cc.flag("/utf-8");
            }
            for inc in &kf6_includes {
                cc.include(inc);
            }
            for def in &kf6_defines {
                cc.define(def, "1");
            }
            if bundle_icons {
                cc.define("TENEBRAETERMY_BUNDLED_ICONS", "1");
            }
        })
    };
    builder.build();
    describe_rhi_item_for_tools();

    println!("cargo::rerun-if-changed=cpp");
    println!("cargo::rerun-if-changed=assets");
}
