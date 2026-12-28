#pragma once

// Rust 侧通过 C ABI 调用通用无头 WebView 嗅探器，供 Kazumi 插件与
// Animeko web-selector 等流媒体源共用。
// ani_stream_webview_initialize 必须在创建 QGuiApplication 之前调用一次。
// ani_stream_webview_sniff 返回 malloc 分配的 JSON 字符串，调用方用
// ani_stream_webview_free 释放；该函数会阻塞等待嗅探结果，只能在工作线程调用。
extern "C" {
void ani_stream_webview_initialize();
char *ani_stream_webview_sniff(const char *page_url, const char *headers_json, int timeout_ms);
void ani_stream_webview_free(char *text);
}
