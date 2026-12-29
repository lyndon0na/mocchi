//! 秒传前的目录准备：只做「按名字找到目录 / 没有就新建」。
//!
//! 官方新建目录有时返回条目、有时只回成功状态，因此这里不依赖创建响应，
//! 而是在创建前后对比父目录列表，只认这次新出现的文件夹。父目录列表失败
//! 时不发创建请求，避免出现「目录已建好但拿不到 id」的悬挂状态。

use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};

use crate::http::{percent_encode, HttpMethod};
use crate::{Error, PikPakClient, Result};

const LIST_LIMIT: u32 = 500;
const KIND_FOLDER: &str = "drive#folder";
const KIND_FILE: &str = "drive#file";
const MAX_LIST_PAGES: usize = 100;
const CREATE_RETRIES: usize = 5;
const CREATE_RETRY_DELAY: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, PartialEq, Eq)]
struct DriveEntry {
    id: String,
    name: String,
    kind: String,
}

impl DriveEntry {
    fn is_folder(&self) -> bool {
        self.kind == "drive#folder"
    }

    fn is_file(&self) -> bool {
        self.kind == "drive#file"
    }
}

#[derive(Deserialize)]
struct FileListDto {
    #[serde(default)]
    files: Vec<FileDto>,
    #[serde(default)]
    next_page_token: String,
}

#[derive(Deserialize)]
struct FileDto {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
}

impl FileDto {
    fn into_entry(self) -> Option<DriveEntry> {
        let id = self.id.trim();
        let name = self.name.trim();
        let kind = self.kind.trim();
        (!id.is_empty() && !name.is_empty() && !kind.is_empty()).then(|| DriveEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
        })
    }
}

impl PikPakClient {
    /// 在 `parent_id`（空串 = 根目录）下按名字找目录；找不到就新建并返回 id。
    ///
    /// 同名目录已存在时直接复用，不会重复创建。创建后最多回查 5 次，
    /// 兼容官方目录列表最终一致、以及服务端自动追加 `(1)` 的情况。
    pub fn ensure_folder(&self, parent_id: &str, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::InvalidInput("目录名不能为空".to_owned()));
        }
        if let Some(id) = self.cached_folder(parent_id, name) {
            eprintln!(
                "[mocchi-pikpak] 复用已缓存的目录 {name}（{}）",
                parent_label(parent_id)
            );
            return Ok(id);
        }

        eprintln!(
            "[mocchi-pikpak] 检查目录 {name}（{}）",
            parent_label(parent_id)
        );
        let (found, entries) = self.find_folder(parent_id, name)?;
        if let Some(id) = found {
            eprintln!(
                "[mocchi-pikpak] 复用目录 {name}（{}）",
                parent_label(parent_id)
            );
            self.remember_folder(parent_id, name, &id);
            return Ok(id);
        }
        let before: HashSet<String> = entries.into_iter().map(|folder| folder.id).collect();

        eprintln!(
            "[mocchi-pikpak] 创建目录 {name}（{}）",
            parent_label(parent_id)
        );
        let body = folder_body(parent_id, name);
        match self.request_no_response(HttpMethod::Post, &self.config().files_url(), Some(&body)) {
            Ok(()) => {}
            Err(Error::DuplicateName) => {
                // 列表和创建之间可能刚被人建好；再查一次即可。
                if let (Some(id), _) = self.find_folder(parent_id, name)? {
                    self.remember_folder(parent_id, name, &id);
                    return Ok(id);
                }
                return Err(Error::DuplicateName);
            }
            Err(error) => return Err(error),
        }

        for attempt in 0..CREATE_RETRIES {
            if attempt > 0 {
                thread::sleep(CREATE_RETRY_DELAY);
            }
            if let Some(id) = self.find_new_folder(parent_id, &before, name)? {
                eprintln!(
                    "[mocchi-pikpak] 目录 {name} 已就绪（第 {} 次回查）",
                    attempt + 1
                );
                self.remember_folder(parent_id, name, &id);
                return Ok(id);
            }
        }
        Err(Error::ApiChanged(
            "临时目录已创建，但服务端没有返回可用的目录 id".to_owned(),
        ))
    }

    /// 逐页查找目录，找到就停；返回已看到的条目供创建后对比。
    fn find_folder(
        &self,
        parent_id: &str,
        name: &str,
    ) -> Result<(Option<String>, Vec<DriveEntry>)> {
        let mut entries = Vec::new();
        let mut token: Option<String> = None;
        for page_index in 0..MAX_LIST_PAGES {
            let (mut page, next) =
                self.list_entry_page(parent_id, KIND_FOLDER, token.as_deref())?;
            eprintln!(
                "[mocchi-pikpak] 查找目录（{}）第 {} 页：{} 项",
                parent_label(parent_id),
                page_index + 1,
                page.len()
            );
            if let Some(folder) = page.iter().find(|entry| entry.name == name) {
                return Ok((Some(folder.id.clone()), entries));
            }
            if page.is_empty() {
                return Ok((None, entries));
            }
            entries.append(&mut page);
            match next {
                Some(next) => token = Some(next),
                None => return Ok((None, entries)),
            }
        }
        Err(Error::ApiChanged("目录条目过多，无法完成查询".to_owned()))
    }

    /// 创建后找回新目录；出现同名或同前缀的新目录就立即采用。
    fn find_new_folder(
        &self,
        parent_id: &str,
        before: &HashSet<String>,
        name: &str,
    ) -> Result<Option<String>> {
        let mut candidates: Vec<DriveEntry> = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let (mut page, next) =
                self.list_entry_page(parent_id, KIND_FOLDER, token.as_deref())?;
            if page.is_empty() {
                return Ok(pick_new_folder(&candidates, &HashSet::new(), name));
            }
            for entry in page.drain(..) {
                if before.contains(&entry.id) {
                    continue;
                }
                if entry.name == name || entry.name.starts_with(name) {
                    return Ok(Some(entry.id));
                }
                candidates.push(entry);
            }
            match next {
                Some(next) => token = Some(next),
                None => return Ok(pick_new_folder(&candidates, &HashSet::new(), name)),
            }
        }
        Err(Error::ApiChanged(
            "目录已创建，但列表条目过多无法确认".to_owned(),
        ))
    }

    fn list_entry_page(
        &self,
        parent_id: &str,
        kind: &str,
        page_token: Option<&str>,
    ) -> Result<(Vec<DriveEntry>, Option<String>)> {
        let mut url = format!(
            "{}?limit={}&filters={}",
            self.config().files_url(),
            LIST_LIMIT,
            percent_encode(&list_filters(kind)),
        );
        let parent = parent_id.trim();
        if !parent.is_empty() {
            url.push_str("&parent_id=");
            url.push_str(&percent_encode(parent));
        }
        if let Some(token) = page_token.map(str::trim).filter(|token| !token.is_empty()) {
            url.push_str("&page_token=");
            url.push_str(&percent_encode(token));
        }
        let payload: FileListDto = self.request_json(HttpMethod::Get, &url, None)?;
        let entries = payload
            .files
            .into_iter()
            .filter_map(FileDto::into_entry)
            .collect();
        let token = payload.next_page_token.trim();
        let next = (!token.is_empty()).then(|| token.to_owned());
        Ok((entries, next))
    }

    /// 在 `parent_id` 下按名字找文件；秒传撞名时用来复用已有条目。
    ///
    /// 名字需与应用秒传时使用的名字一致（即 [`crate::sanitize_drive_name`] 的结果）。
    pub fn find_file_id(&self, parent_id: &str, name: &str) -> Result<Option<String>> {
        let mut token: Option<String> = None;
        for page_index in 0..MAX_LIST_PAGES {
            let (page, next) = self.list_entry_page(parent_id, KIND_FILE, token.as_deref())?;
            eprintln!(
                "[mocchi-pikpak] 查找文件（{}）第 {} 页：{} 项",
                parent_label(parent_id),
                page_index + 1,
                page.len()
            );
            if page.is_empty() {
                return Ok(None);
            }
            if let Some(entry) = page
                .into_iter()
                .find(|entry| entry.is_file() && entry.name == name)
            {
                return Ok(Some(entry.id));
            }
            match next {
                Some(next) => token = Some(next),
                None => return Ok(None),
            }
        }
        Err(Error::ApiChanged("目录条目过多，无法完成查询".to_owned()))
    }
}

fn parent_label(parent_id: &str) -> &'static str {
    if parent_id.trim().is_empty() {
        "根目录"
    } else {
        "子目录"
    }
}

fn list_filters(kind: &str) -> String {
    format!(
        r#"{{"phase":{{"eq":"PHASE_TYPE_COMPLETE"}},"trashed":{{"eq":false}},"kind":{{"eq":"{kind}"}}}}"#
    )
}

fn folder_body(parent_id: &str, name: &str) -> Value {
    json!({
        "kind": "drive#folder",
        "name": name,
        "parent_id": parent_id.trim(),
    })
}

/// 从创建后的列表里挑出这次新建的目录。
///
/// 先认原名，再认同前缀（官方可能追加 `(1)`），最后只有恰好一个新目录时才
/// 使用它；出现多个无法区分的新目录就返回 `None`，宁可报错也不猜。
fn pick_new_folder(entries: &[DriveEntry], before: &HashSet<String>, name: &str) -> Option<String> {
    let candidates: Vec<&DriveEntry> = entries
        .iter()
        .filter(|entry| entry.is_folder() && !before.contains(&entry.id))
        .collect();
    if let Some(folder) = candidates.iter().find(|entry| entry.name == name) {
        return Some(folder.id.clone());
    }
    if let Some(folder) = candidates.iter().find(|entry| entry.name.starts_with(name)) {
        return Some(folder.id.clone());
    }
    (candidates.len() == 1).then(|| candidates[0].id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Config, TokenPair};
    use httpmock::prelude::*;
    use serde_json::json;

    fn config(server: &MockServer) -> Config {
        Config {
            auth_base: server.base_url(),
            drive_base: server.base_url(),
            client_id: "client".to_owned(),
            client_version: "2.0.0".to_owned(),
            package_name: "mypikpak.com".to_owned(),
            user_agent: "mocchi-pikpak-test".to_owned(),
        }
    }

    fn client(server: &MockServer) -> PikPakClient {
        PikPakClient::from_tokens(
            config(server),
            "device",
            "user-1",
            TokenPair {
                access_token: "access".to_owned(),
                refresh_token: "refresh".to_owned(),
                expires_at: crate::now_secs() + 3600,
            },
        )
        .expect("测试客户端")
    }

    fn folder(id: &str, name: &str) -> DriveEntry {
        DriveEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "drive#folder".to_owned(),
        }
    }

    fn saved_file(id: &str, name: &str) -> DriveEntry {
        DriveEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "drive#file".to_owned(),
        }
    }

    #[test]
    fn existing_folder_is_reused_without_creating_another() {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path("/v1/shield/captcha/init");
            then.status(200)
                .json_body(json!({"captcha_token": "cap", "expires_in": 3600}));
        });
        let list = server.mock(|when, then| {
            when.method(GET)
                .path("/drive/v1/files")
                .query_param("limit", "500");
            then.status(200).json_body(json!({
                "kind": "drive#fileList",
                "files": [
                    { "id": "folder-1", "name": "tmp", "kind": "drive#folder" },
                    { "id": "file-1", "name": "other.mkv", "kind": "drive#file" }
                ],
                "next_page_token": ""
            }));
        });
        let create = server.mock(|when, then| {
            when.method(POST).path("/drive/v1/files");
            then.status(200);
        });

        let id = client(&server).ensure_folder("", "tmp").expect("复用目录");
        assert_eq!(id, "folder-1");
        assert_eq!(list.calls(), 1);
        assert_eq!(create.calls(), 0);
    }

    #[test]
    fn new_folder_id_prefers_exact_name_then_prefix() {
        let before = HashSet::new();
        let entries = vec![folder("a", "tmp (1)"), folder("b", "tmp")];
        assert_eq!(
            pick_new_folder(&entries, &before, "tmp").as_deref(),
            Some("b")
        );

        let entries = vec![folder("a", "tmp (1)")];
        assert_eq!(
            pick_new_folder(&entries, &before, "tmp").as_deref(),
            Some("a")
        );
    }

    #[test]
    fn multiple_unknown_new_folders_are_not_guessed() {
        let entries = vec![folder("a", "甲"), folder("b", "乙")];
        assert_eq!(pick_new_folder(&entries, &HashSet::new(), "tmp"), None);
    }

    #[test]
    fn newly_saved_files_are_not_mistaken_for_new_folders() {
        let entries = vec![saved_file("f", "tmp")];
        assert_eq!(pick_new_folder(&entries, &HashSet::new(), "tmp"), None);
    }

    #[test]
    fn listing_filters_ask_for_one_kind_only() {
        let folder: serde_json::Value =
            serde_json::from_str(&list_filters(KIND_FOLDER)).expect("filter json");
        assert_eq!(folder["kind"]["eq"], "drive#folder");
        assert_eq!(folder["trashed"]["eq"], false);

        let file: serde_json::Value =
            serde_json::from_str(&list_filters(KIND_FILE)).expect("filter json");
        assert_eq!(file["kind"]["eq"], "drive#file");
    }

    #[test]
    fn old_same_name_folder_is_not_treated_as_new() {
        let before = HashSet::from(["old".to_owned()]);
        let entries = vec![folder("old", "tmp"), folder("new", "tmp (1)")];
        assert_eq!(
            pick_new_folder(&entries, &before, "tmp").as_deref(),
            Some("new")
        );
    }

    #[test]
    fn folder_body_uses_an_empty_parent_for_the_root() {
        assert_eq!(
            folder_body("", "tmp"),
            json!({ "kind": "drive#folder", "name": "tmp", "parent_id": "" })
        );
        assert_eq!(folder_body(" parent ", "tmp")["parent_id"], json!("parent"));
    }
}
