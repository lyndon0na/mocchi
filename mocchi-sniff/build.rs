use cxx_qt_build::CxxQtBuilder;

fn main() {
    println!("cargo:rerun-if-changed=cpp/stream_webview.cpp");
    println!("cargo:rerun-if-changed=cpp/stream_webview.h");

    CxxQtBuilder::new()
        .cpp_file("cpp/stream_webview.cpp")
        .qt_module("Gui")
        .qt_module("Quick")
        .qt_module("WebEngineQuick")
        .qt_module("WebEngineCore")
        .build();
}
