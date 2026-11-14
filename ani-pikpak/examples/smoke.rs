//! 真实账号冒烟测试：登录 → 磁力解析 → 可选秒传 → 文件详情 / 播放直链。
//!
//! 所有输入走环境变量，避免把密码写进 shell 历史。用法见 crate README。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use ani_pikpak::{
    generate_device_id, Config, Error, InstantSave, NoLinkReason, PikPakClient, TokenPair,
};

fn main() {
    if let Err(error) = run() {
        match error {
            Error::Captcha { url: Some(url), .. } => {
                eprintln!("需要先完成人机验证：\n  {url}");
                eprintln!(
                    "完成后再运行一次；如果官方给了 captcha token，设置 PIKPAK_CAPTCHA_TOKEN 后重试。"
                );
            }
            other => eprintln!("失败：{other}"),
        }
        std::process::exit(1);
    }
}

fn run() -> Result<(), Error> {
    let config = Config::from_env();
    let device_id = device_id()?;
    let client = login(config, &device_id)?;
    let user = if client.user_id().trim().is_empty() {
        "<未知>"
    } else {
        client.user_id()
    };
    println!("登录成功，user_id={user}");

    if let Some(id) = env_nonempty("PIKPAK_DETAIL_ID") {
        show_detail(&client, &id)?;
        return Ok(());
    }

    let magnet = env_nonempty("PIKPAK_MAGNET").ok_or_else(|| {
        Error::InvalidInput(
            "请设置 PIKPAK_MAGNET（磁力链接或 40 位 BTIH），或设置 PIKPAK_DETAIL_ID 直接看文件"
                .to_owned(),
        )
    })?;
    println!("正在解析磁力…");
    let listing = client.list_magnet_resources(&magnet)?;
    println!("根目录：{}", listing.root_name);
    println!(
        "文件：{} 个，总计 {}，可秒传 {} 个",
        listing.files.len(),
        human_size(listing.total_size),
        listing.available_count()
    );
    for (index, file) in listing.files.iter().take(20).enumerate() {
        let mark = if file.available() {
            "可秒传"
        } else {
            "无 GCID"
        };
        println!(
            "  {:>2}. [{}] {}  {}",
            index + 1,
            mark,
            human_size(file.size),
            file.name
        );
    }
    if listing.files.len() > 20 {
        println!("  … 其余 {} 个未显示", listing.files.len() - 20);
    }

    if !env_flag("PIKPAK_SAVE") {
        println!("未设置 PIKPAK_SAVE=1，只做了磁力解析。");
        return Ok(());
    }

    let Some(file) = listing.files.iter().find(|file| file.available()) else {
        println!("没有可秒传的文件。");
        return Ok(());
    };
    let parent = env_nonempty("PIKPAK_PARENT_ID").unwrap_or_default();
    println!("秒传：{}", file.name);
    match client.instant_save_file(&parent, file)? {
        InstantSave::Saved {
            file_id: Some(file_id),
        } => {
            println!("秒传成功，file_id={file_id}");
            show_detail(&client, &file_id)?;
        }
        InstantSave::Saved { file_id: None } => {
            println!("秒传成功，但响应没给 file_id，无法继续取链。");
        }
        InstantSave::Unavailable => {
            println!("秒传不可用：云端没有这份缓存。");
        }
    }
    Ok(())
}

fn show_detail(client: &PikPakClient, id: &str) -> Result<(), Error> {
    let info = client.file_detail(id)?;
    let size = info
        .size
        .map(human_size)
        .unwrap_or_else(|| "大小未知".to_owned());
    println!("详情：{} ({})", info.name, size);
    match info.no_link_reason() {
        Some(NoLinkReason::ZeroByte) => println!("没有可用链接：0 字节文件"),
        Some(NoLinkReason::Restricted) => println!("没有可用链接：官方审核限制"),
        None => {}
    }

    let options = info.play_options();
    if options.is_empty() {
        println!("没有播放档位。");
    }
    for option in &options {
        let height = option
            .height
            .map(|height| format!("{height}p"))
            .unwrap_or_else(|| "-".to_owned());
        let state = if option.playable() {
            "可播放".to_owned()
        } else {
            option
                .reason
                .map(|reason| reason.as_str().to_owned())
                .unwrap_or_else(|| "不可用".to_owned())
        };
        let host = if option.playable() {
            format!(" host={}", host_of(&option.url))
        } else {
            String::new()
        };
        println!("  - {} {} [{}]{}", option.label, height, state, host);
    }

    if let Some(url) = info.playable_url() {
        if env_flag("PIKPAK_PRINT_URL") {
            println!("播放直链：{url}");
        } else {
            println!(
                "已拿到播放直链（host={}）；设置 PIKPAK_PRINT_URL=1 可显示完整地址。",
                host_of(&url)
            );
        }
    }
    Ok(())
}

fn login(config: Config, device_id: &str) -> Result<PikPakClient, Error> {
    if let Some(access_token) = env_nonempty("PIKPAK_ACCESS_TOKEN") {
        let refresh_token = env_nonempty("PIKPAK_REFRESH_TOKEN").unwrap_or_default();
        let expires_at = env_nonempty("PIKPAK_EXPIRES_AT")
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or_else(|| now_secs() + 3600);
        let user_id = env_nonempty("PIKPAK_USER_ID").unwrap_or_default();
        return PikPakClient::from_tokens(
            config,
            device_id,
            &user_id,
            TokenPair {
                access_token,
                refresh_token,
                expires_at,
            },
        );
    }

    let username = env_nonempty("PIKPAK_USERNAME")
        .ok_or_else(|| Error::InvalidInput("请设置 PIKPAK_USERNAME".to_owned()))?;
    let password = env::var("PIKPAK_PASSWORD")
        .map_err(|_| Error::InvalidInput("请设置 PIKPAK_PASSWORD".to_owned()))?;
    if password.is_empty() {
        return Err(Error::InvalidInput("PIKPAK_PASSWORD 为空".to_owned()));
    }
    let captcha = env_nonempty("PIKPAK_CAPTCHA_TOKEN");
    PikPakClient::sign_in(config, device_id, &username, &password, captcha.as_deref())
}

fn device_id() -> Result<String, Error> {
    if let Some(id) = env_nonempty("PIKPAK_DEVICE_ID") {
        return Ok(id);
    }

    let path = cache_dir().join("device-id");
    if let Ok(id) = fs::read_to_string(&path) {
        let id = id.trim().to_owned();
        if !id.is_empty() {
            return Ok(id);
        }
    }

    let id = generate_device_id();
    let directory = path
        .parent()
        .ok_or_else(|| Error::Other("设备 id 缓存路径无效".to_owned()))?;
    fs::create_dir_all(directory)
        .map_err(|error| Error::Other(format!("无法创建设备 id 目录：{error}")))?;
    let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .map_err(|error| Error::Other(format!("无法写设备 id：{error}")))?;
    let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    writeln!(file, "{id}").map_err(|error| Error::Other(format!("无法写设备 id：{error}")))?;
    println!("已生成并缓存设备 id：{}", path.display());
    Ok(id)
}

fn cache_dir() -> PathBuf {
    env_nonempty("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env_nonempty("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("ani-pikpak")
}

fn env_nonempty(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn env_flag(name: &str) -> bool {
    matches!(
        env_nonempty(name).as_deref(),
        Some("1" | "true" | "TRUE" | "yes" | "YES")
    )
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

fn host_of(url: &str) -> &str {
    url.split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .unwrap_or("?")
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
