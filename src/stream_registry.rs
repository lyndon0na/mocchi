//! 流媒体源注册表与播放前解析。
//!
//! Kazumi 规则插件和 Animeko 订阅源都按稳定的 `source_ref` 注册在这里；
//! 播放器解析候选项时统一从本表取回配置，先走静态 HTTP 解析，失败后再按
//! 工厂回退到按需启动的 `mocchi-sniff` 无头 QtWebEngine 嗅探。

use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use mocchi_source::{
    merge_headers, parse_subscription, playback_page_request, resolve_stream, SourceError,
    StreamRelease, StreamTarget,
};

use crate::kazumi_plugins::load_kazumi_state;
use crate::source_prefs::SourcePrefsStore;
use crate::source_subscriptions::load_records as load_subscription_records;

#[derive(Debug, Clone)]
pub struct RegisteredSource {
    pub source_ref: String,
    pub factory_id: String,
    pub arguments: serde_json::Value,
}

#[derive(Default)]
struct RegistryState {
    sources: HashMap<String, RegisteredSource>,
    loaded: bool,
}

fn registry() -> &'static RwLock<RegistryState> {
    static REGISTRY: OnceLock<RwLock<RegistryState>> = OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(RegistryState::default()))
}

pub fn publish_registry<I>(sources: I)
where
    I: IntoIterator<Item = RegisteredSource>,
{
    let mut next = HashMap::new();
    for source in sources {
        next.insert(source.source_ref.clone(), source);
    }
    let mut state = registry()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.sources = next;
    state.loaded = true;
}

fn disk_registered_sources() -> Vec<RegisteredSource> {
    let mut sources = Vec::new();
    let prefs = SourcePrefsStore::new();
    if prefs.prefs().kazumi {
        for record in load_kazumi_state().plugins {
            let Ok(arguments) = serde_json::from_str::<serde_json::Value>(&record.rule_json) else {
                continue;
            };
            if !arguments.is_object() {
                continue;
            }
            sources.push(RegisteredSource {
                source_ref: format!("kz:{}", record.id),
                factory_id: "kazumi".to_owned(),
                arguments,
            });
        }
    }
    if prefs.prefs().animeko {
        for record in load_subscription_records() {
            let Some(snapshot) = record
                .snapshot_json
                .as_deref()
                .and_then(|json| parse_subscription(json).ok())
            else {
                continue;
            };
            for source in snapshot.media_sources {
                sources.push(RegisteredSource {
                    source_ref: format!("sub:{}:{}", record.id, source.id),
                    factory_id: source.factory_id,
                    arguments: source.arguments,
                });
            }
        }
    }
    sources
}

pub fn lookup_registered(source_ref: &str) -> Option<RegisteredSource> {
    if let Some(registered) = registry()
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .sources
        .get(source_ref)
        .cloned()
    {
        return Some(registered);
    }

    let mut state = registry()
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !state.loaded {
        state.sources = disk_registered_sources()
            .into_iter()
            .map(|source| (source.source_ref.clone(), source))
            .collect();
        state.loaded = true;
    }
    state.sources.get(source_ref).cloned()
}

/// 解析流媒体候选：候选已带直链时直接用，否则按注册表里的源配置分发。
pub fn resolve_registered_stream(stream: &StreamRelease) -> Result<StreamTarget, SourceError> {
    if !stream.url.trim().is_empty() {
        return Ok(StreamTarget {
            url: stream.url.trim().to_owned(),
            headers: stream.headers.clone(),
        });
    }
    let registered = lookup_registered(&stream.source_ref).ok_or_else(|| {
        SourceError::Parse("资源源不存在或已删除，请在设置中刷新后重新搜索资源".to_owned())
    })?;
    let factory_id = if registered.factory_id.trim().is_empty() {
        stream.factory_id.as_str()
    } else {
        registered.factory_id.as_str()
    };
    match factory_id {
        "kazumi" | "web-selector" => {
            resolve_with_webview_fallback(factory_id, &registered.arguments, stream)
        }
        _ => resolve_stream(factory_id, &registered.arguments, stream),
    }
}

/// 先走静态解析；失败时经 `mocchi-sniff` helper 加载播放页做通用嗅探。
fn resolve_with_webview_fallback(
    factory_id: &str,
    arguments: &serde_json::Value,
    stream: &StreamRelease,
) -> Result<StreamTarget, SourceError> {
    match resolve_stream(factory_id, arguments, stream) {
        Ok(target) => Ok(target),
        Err(static_error) => {
            let request = match playback_page_request(factory_id, arguments, stream) {
                Ok(request) => request,
                Err(_) => return Err(static_error),
            };
            match crate::stream_webview::sniff(&request.page_url, &request.headers) {
                Ok(target) => {
                    let mut headers = request.headers;
                    merge_headers(&mut headers, &target.headers);
                    Ok(StreamTarget {
                        url: target.url,
                        headers,
                    })
                }
                Err(crate::stream_webview::SniffError::Unavailable) => Err(static_error),
                Err(crate::stream_webview::SniffError::Failed(reason)) => {
                    Err(SourceError::Parse(reason))
                }
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn registry_test_guard() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<std::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_stream_targets_bypass_registry_and_missing_sources_error() {
        let _guard = registry_test_guard();
        publish_registry([RegisteredSource {
            source_ref: "test:direct".to_owned(),
            factory_id: "json-api".to_owned(),
            arguments: serde_json::json!({}),
        }]);
        let stream = StreamRelease {
            source_ref: "test:direct".to_owned(),
            url: "https://cdn.example.test/video.m3u8".to_owned(),
            headers: vec![("Referer".to_owned(), "https://example.test/".to_owned())],
            ..StreamRelease::default()
        };
        let target = resolve_registered_stream(&stream).expect("direct target");
        assert_eq!(target.url, "https://cdn.example.test/video.m3u8");
        assert_eq!(target.headers.len(), 1);

        let missing = StreamRelease {
            source_ref: "missing:source".to_owned(),
            ..StreamRelease::default()
        };
        assert!(resolve_registered_stream(&missing).is_err());
    }

    #[test]
    fn unknown_factory_reports_unsupported_error() {
        let _guard = registry_test_guard();
        publish_registry([RegisteredSource {
            source_ref: "test:future".to_owned(),
            factory_id: "future".to_owned(),
            arguments: serde_json::json!({}),
        }]);
        let stream = StreamRelease {
            source_ref: "test:future".to_owned(),
            factory_id: "future".to_owned(),
            ..StreamRelease::default()
        };
        let error = resolve_registered_stream(&stream).expect_err("unsupported factory");
        assert!(error.message().contains("不支持"));
    }
}
