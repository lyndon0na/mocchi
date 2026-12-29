# mocchi-pikpak

PikPak 的窄 Rust 封装，只服务番剧播放需要的步骤：

```text
磁力链接
  → POST /drive/v1/resource/list  拿文件清单与 GCID
  → GET  /drive/v1/files          找到或新建 tmp 目录
  → GET  /drive/v1/files          查 tmp 内同名文件，命中则复用
  → POST /drive/v1/files          未命中才秒传到 tmp
  → GET  /drive/v1/files/{id}     文件详情与 medias
  → playable_url()                交给播放器的临时直链
```

不做网盘浏览、离线任务、下载管理、分享、上传或配额页。

## 用法

```rust
use mocchi_pikpak::{
    generate_device_id, Config, InstantSave, PikPakClient, TokenPair,
};

# fn example() -> mocchi_pikpak::Result<()> {
let config = Config::from_env();

// 设备 id 应生成一次并持久化；每次启动都换会重新触发人机验证。
let device_id = generate_device_id();
let client = PikPakClient::sign_in(
    config,
    &device_id,
    "user@example.com",
    "password",
    None, // 需要验证时把浏览器拿到的 token 传进来
)?;

let listing = client.list_magnet_resources(
    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
)?;
// 根目录下的 tmp 已存在就复用，不存在就新建；后续秒传都放进去。
let tmp_folder = client.ensure_folder("", "tmp")?;
for file in listing.files.iter().filter(|file| file.available()) {
    if let InstantSave::Saved { file_id: Some(id) } =
        client.instant_save_file(&tmp_folder, file)?
    {
        let detail = client.file_detail(&id)?;
        if let Some(url) = detail.playable_url() {
            // 立即交给播放器；不要写日志、不要持久化。
            let _ = url;
        }
    }
}
# Ok(())
# }
```

已有令牌时用 `PikPakClient::from_tokens`，不会发任何网络请求：

```rust
# use mocchi_pikpak::{Config, PikPakClient, TokenPair};
# fn example(tokens: TokenPair) -> mocchi_pikpak::Result<()> {
let client = PikPakClient::from_tokens(
    Config::default(),
    "0123456789abcdef0123456789abcdef",
    "user-id",
    tokens,
)?;
# let _ = client;
# Ok(())
# }
```

## 认证

- 登录需要 captcha：crate 会自动申请；如果官方要求用户先在浏览器完成验证，
  会返回 `Error::Captcha { url: Some(...), .. }`。
- 完成后重新调用 `sign_in`，把拿到的 captcha token 作为 `manual_captcha` 传入。
- access token 过期前 5 分钟会自动刷新；业务请求被 401 拒绝时也会刷新并重试一次。
- 令牌不落盘、不打印；`TokenPair` 的 `Debug` 已隐去两个 token。
- 设备 id 由调用方持久化；crate 只提供 `generate_device_id()`。

## 取链规则

- `ensure_folder("", "tmp")` 只认 `drive#folder`：同名目录复用一个；新建时
  对比创建前后的列表，只认这次新出现的目录；拿不到 id 就报错，不猜。
- 秒传统一写入根目录 `tmp`，不污染根目录；crate 不负责清理这个目录。
- `find_file_id` 可在秒传前检查同名文件；调用方复用它即可避免重复秒传。
- `medias[]` 里隐藏或需要额外配额的档位标记为不可用；
- medias 存在但没有可用档位时**不会**回退到下载直链，避免绕过官方播放权限；
- 只有 medias 缺失或为空时，才用 `web_content_link` /
  `links["application/octet-stream"]` 作为「原画」兜底；
- 直链是带签名的临时 URL，`Debug` 只显示 `<redacted>`。

## 端点覆盖

| 环境变量 | 默认值 |
| --- | --- |
| `MOCHI_PIKPAK_AUTH_BASE` | `https://user.mypikpak.com` |
| `MOCHI_PIKPAK_DRIVE_BASE` | `https://api-drive.mypikpak.com` |
| `MOCHI_PIKPAK_CLIENT_ID` | 内置 Web 客户端 id |
| `MOCHI_PIKPAK_CLIENT_VERSION` | `2.0.0` |
| `MOCHI_PIKPAK_PACKAGE_NAME` | `mypikpak.com` |
| `MOCHI_PIKPAK_USER_AGENT` | 内置 Firefox UA |

## 验证

```sh
cargo test -p mocchi-pikpak
cargo clippy -p mocchi-pikpak --all-targets -- -D warnings
```

单测全部使用 `httpmock`，不访问真实 PikPak 账号。真实登录、秒传、取链和播放
仍需本人账号手动验证。

### 真实账号冒烟测试

`examples/smoke.rs` 会真实登录并调用 PikPak，适合本人账号手动验收：

```sh
export PIKPAK_USERNAME='你的账号'
printf 'PikPak 密码: '; read -rs PIKPAK_PASSWORD; printf '\n'; export PIKPAK_PASSWORD
export PIKPAK_MAGNET='magnet:?xt=urn:btih:...'

# 1. 只解析磁力，列出文件与 GCID 可用性
cargo run -p mocchi-pikpak --example smoke

# 2. 解析 + 秒传第一个可秒传文件 + 取播放档位
PIKPAK_SAVE=1 cargo run -p mocchi-pikpak --example smoke

# 3. 直接看一个已存在的文件 id
PIKPAK_DETAIL_ID='文件 id' cargo run -p mocchi-pikpak --example smoke
```

可选环境变量：

- `PIKPAK_DEVICE_ID`：固定设备 id；不设置时缓存到
  `$XDG_STATE_HOME/mocchi-pikpak/device-id`（默认 `~/.local/state`，文件权限 0600）。
- `PIKPAK_CAPTCHA_TOKEN`：浏览器完成验证后拿到的 captcha token。
- `PIKPAK_PARENT_ID`：秒传目标目录 id，默认为根目录。
- `PIKPAK_PRINT_URL=1`：打印完整播放直链；默认只显示 host，避免把签名链接贴进日志。
- `PIKPAK_ACCESS_TOKEN` / `PIKPAK_REFRESH_TOKEN` / `PIKPAK_EXPIRES_AT` /
  `PIKPAK_USER_ID`：复用已有会话，跳过登录。

如果第一次运行提示需要人机验证，打开输出里的 URL 完成验证，再运行一次；官方
给出 captcha token 时也可以放进 `PIKPAK_CAPTCHA_TOKEN`。示例本身不把 token
写进磁盘；账号持久化由 Mocchi 的 M5-1 会话层负责。
