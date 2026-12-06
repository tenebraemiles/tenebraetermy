use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CppFile, CxxQtBuilder, MocArguments, QmlModule};

const QML_URI: &str = "com.tenebrae.term";

fn qmake_query(var: &str) -> String {
    let qmake = std::env::var("QMAKE").unwrap_or_else(|_| "qmake6".to_owned());
    let out = Command::new(&qmake)
        .args(["-query", var])
        .output()
        .unwrap_or_else(|e| panic!("failed to run {qmake}: {e}"));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Compile GLSL shaders into Qt's portable .qsb format (SPIR-V, GLSL, HLSL and MSL variants).
fn compile_shaders(out_dir: &Path) {
    let qsb = PathBuf::from(qmake_query("QT_HOST_LIBEXECS")).join("qsb");
    let qsb = if qsb.exists() { qsb } else { PathBuf::from(qmake_query("QT_HOST_BINS")).join("qsb") };

    for shader in ["terminal.vert", "terminal.frag"] {
        let input = PathBuf::from("shaders").join(shader);
        println!("cargo::rerun-if-changed={}", input.display());
        let output = out_dir.join(format!("{shader}.qsb"));
        let status = Command::new(&qsb)
            .args(["--glsl", "100 es,120,150", "--hlsl", "50", "--msl", "12", "-o"])
            .arg(&output)
            .arg(&input)
            .status()
            .unwrap_or_else(|e| panic!("failed to run qsb ({}): {e}", qsb.display()));
        assert!(status.success(), "qsb failed for {shader}");
    }
}

/// Editors (qmlls) and qmllint read this QML module from target/cxxqt/qml_modules (exported by
/// cxx-qt-build). TerminalView's base, Qt's QQuickRhiItem, has no QML type information there, so
/// tools couldn't tell TerminalView is an Item (warnings about `width`, `Layout`, children...).
/// Describe it in the exported type file. Only tools read that copy; the build doesn't.
fn describe_rhi_item_for_tools() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = std::env::var("CARGO_TARGET_DIR").map(PathBuf::from).ok().or_else(|| {
        out_dir.ancestors().find(|dir| dir.join("CACHEDIR.TAG").exists() || dir.join(".rustc_info.json").exists())
            .map(Path::to_path_buf)
    });
    let Some(target) = target else { return };
    let types = target.join("cxxqt/qml_modules").join(QML_URI.replace('.', "/")).join("plugin.qmltypes");
    let Ok(text) = std::fs::read_to_string(&types) else { return };
    if text.contains("name: \"QQuickRhiItem\"") {
        return;
    }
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
    if let Err(e) = std::fs::write(&types, format!("{}{}{}", &text[..end], rhi_item, &text[end..])) {
        println!("cargo::warning=couldn't update {} for QML tools: {e}", types.display());
    }

    // QQuickItem comes from QtQuick: tools look for C++ base types in the module's dependencies.
    let qmldir = types.with_file_name("qmldir");
    if let Ok(text) = std::fs::read_to_string(&qmldir)
        && !text.contains("depends QtQuick")
        && let Err(e) = std::fs::write(&qmldir, format!("{text}depends QtQuick\n"))
    {
        println!("cargo::warning=couldn't update {} for QML tools: {e}", qmldir.display());
    }
}

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    compile_shaders(&out_dir);

    // QRhi is a "semi-public" Qt API whose headers live in the versioned include directory.
    let headers = PathBuf::from(qmake_query("QT_INSTALL_HEADERS"));
    let rhi_include = headers.join("QtGui").join(qmake_query("QT_VERSION")).join("QtGui");

    let builder = CxxQtBuilder::new_qml_module(QmlModule::new(QML_URI).qml_file("qml/app.qml").qml_file("qml/main.qml"))
        .qt_module("Gui")
        .qt_module("Quick")
        .qt_module("QuickControls2")
        .qt_module("Widgets")
        .qt_module("DBus")
        .file("src/session.rs")
        .qrc("assets/resources.qrc")
        .cpp_file(CppFile::from("cpp/terminalview.h").moc_arguments(MocArguments::default().uri(QML_URI)))
        .cpp_file("cpp/terminalview.cpp")
        .cpp_file(CppFile::from("cpp/notifications.h").moc_arguments(MocArguments::default().uri(QML_URI)))
        .cpp_file("cpp/notifications.cpp")
        .cpp_file(CppFile::from("cpp/dropdown.h").moc_arguments(MocArguments::default().uri(QML_URI)))
        .cpp_file("cpp/dropdown.cpp")
        .cpp_file(CppFile::from("cpp/windowhub.h").moc_arguments(MocArguments::default().uri(QML_URI)))
        .cpp_file("cpp/windowhub.cpp");
    // Drop-down mode needs KDE's layer-shell-qt and KGlobalAccel; without them it's left out
    // (TENEBRAETERMY_NO_KDE=1 leaves it out too).
    let kglobalaccel = headers.parent().unwrap_or(&headers).join("KF6").join("KGlobalAccel");
    let layer_shell = headers.parent().unwrap_or(&headers).join("LayerShellQt").join("window.h");
    println!("cargo::rerun-if-env-changed=TENEBRAETERMY_NO_KDE");
    let kde = std::env::var_os("TENEBRAETERMY_NO_KDE").is_none()
        && kglobalaccel.join("KGlobalAccel").exists()
        && layer_shell.exists();
    if kde {
        println!("cargo::rustc-link-lib=LayerShellQtInterface");
        println!("cargo::rustc-link-lib=KF6GlobalAccel");
    } else {
        println!("cargo::warning=layer-shell-qt or KGlobalAccel not found: building without drop-down mode");
    }

    // SAFETY: only adds include paths and a define.
    let builder = unsafe {
        builder.cc_builder(|cc| {
            cc.include("cpp");
            cc.include(&rhi_include);
            if kde {
                cc.define("TENEBRAETERMY_KDE", "1");
                cc.include(&kglobalaccel);
            }
        })
    };
    builder.build();
    describe_rhi_item_for_tools();

    println!("cargo::rerun-if-changed=cpp");
    println!("cargo::rerun-if-changed=assets");
}
